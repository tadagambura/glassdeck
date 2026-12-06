//! GlassDeck `power` module: lock, suspend, reboot and shut down the host
//! through systemd-logind on the system bus.
//!
//! - `power.lock` (Benign): locks the desktop session.
//! - `power.suspend`, `power.reboot`, `power.shutdown` (Destructive, so the
//!   router asks the deck to confirm first). Reboot and shutdown take a
//!   `delay_s`; a delay schedules it with logind, and `power.cancel` stops it.
//! - `power.session` (Read): whether the user is logged in at the PC, whether
//!   the screen is locked, and the port GNOME shares that desktop on, so a deck
//!   can choose between the running desktop and the login screen.
//!
//! logind and polkit decide what the user may do; their refusal comes back as
//! a `backend` error with logind's reason. Schemas: `protocol/v1/power.schema.json`.

use std::sync::{Arc, Mutex};

use gd_core::{CallCtx, CapStatus, Capability, Host, MethodSpec, Module, Risk, RpcError, async_trait};
use serde_json::{Value, json};

/// This module's schema bundle, for `SchemaStore::add_bundle`.
pub const SCHEMAS: &str = include_str!("../../../../protocol/v1/power.schema.json");

/// Schema `$id` for one of this module's types, e.g. `schema_id("ScheduledResult")`.
pub fn schema_id(name: &str) -> String {
    format!("urn:glassdeck:v1:power:{name}")
}

/// The module as glassdeckd registers it. It uses the Host's system bus, which
/// it picks up at the first probe.
pub fn module() -> Arc<dyn Module> {
    Arc::new(PowerModule::new(None))
}

const fn spec(
    name: &'static str,
    scope: &'static str,
    risk: Risk,
    params: &'static str,
    result: &'static str,
) -> MethodSpec {
    MethodSpec { name, scope, risk, params_schema: params, result_schema: result }
}

static METHODS: &[MethodSpec] = &[
    spec(
        "lock",
        "power.lock",
        Risk::Benign,
        "urn:glassdeck:v1:power:LockParams",
        "urn:glassdeck:v1:power:ScheduledResult",
    ),
    spec(
        "suspend",
        "power.shutdown",
        Risk::Destructive,
        "urn:glassdeck:v1:power:SuspendParams",
        "urn:glassdeck:v1:power:ScheduledResult",
    ),
    spec(
        "reboot",
        "power.shutdown",
        Risk::Destructive,
        "urn:glassdeck:v1:power:RebootParams",
        "urn:glassdeck:v1:power:ScheduledResult",
    ),
    spec(
        "shutdown",
        "power.shutdown",
        Risk::Destructive,
        "urn:glassdeck:v1:power:ShutdownParams",
        "urn:glassdeck:v1:power:ScheduledResult",
    ),
    spec(
        "cancel",
        "power.shutdown",
        Risk::Benign,
        "urn:glassdeck:v1:power:CancelParams",
        "urn:glassdeck:v1:power:CancelResult",
    ),
    spec(
        "session",
        "monitor.read",
        Risk::Read,
        "urn:glassdeck:v1:power:SessionParams",
        "urn:glassdeck:v1:power:SessionResult",
    ),
];

/// reboot or power off
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Reboot,
    PowerOff,
}

/// The user's desktop session at the PC itself.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Session {
    /// Logged in at the PC. A session opened over remote login doesn't count:
    /// the login screen's port leads back to that one.
    pub local: bool,
    pub locked: bool,
    /// Where GNOME's desktop sharing listens, if it's on.
    pub share_port: Option<u16>,
}

/// What the module needs from logind. The real one talks D-Bus; tests use a fake.
#[async_trait]
pub trait Backend: Send + Sync {
    /// logind's answer to CanSuspend / CanReboot / CanPowerOff: "yes", "challenge", "no", "na".
    async fn can(&self, what: &str) -> Result<String, String>;
    async fn lock(&self) -> Result<(), String>;
    async fn suspend(&self) -> Result<(), String>;
    async fn now(&self, kind: Kind) -> Result<(), String>;
    /// Schedule at a CLOCK_REALTIME time in microseconds.
    async fn schedule(&self, kind: Kind, at_usec: u64) -> Result<(), String>;
    async fn cancel(&self) -> Result<bool, String>;
    async fn session(&self) -> Result<Session, String>;
}

/// logind over the system bus, and GNOME's desktop sharing over the session bus.
pub struct Logind(pub zbus::Connection, pub Option<zbus::Connection>);

const DEST: &str = "org.freedesktop.login1";
const MANAGER: &str = "org.freedesktop.login1.Manager";

impl Logind {
    async fn manager<B, R>(&self, method: &str, body: &B) -> Result<R, String>
    where
        B: serde::Serialize + zbus::zvariant::DynamicType,
        R: for<'d> serde::Deserialize<'d> + zbus::zvariant::Type,
    {
        let reply = self
            .0
            .call_method(Some(DEST), "/org/freedesktop/login1", Some(MANAGER), method, body)
            .await
            .map_err(|e| why(&e))?;
        reply.body().deserialize::<R>().map_err(|e| e.to_string())
    }
}

/// Whether a logind session is a desktop at the PC itself: not a text console
/// or SSH, and not a desktop opened over remote login, which has no seat.
pub fn at_the_pc(kind: &str, remote: bool, seat: &str) -> bool {
    matches!(kind, "wayland" | "x11") && !remote && !seat.is_empty()
}

/// One D-Bus property.
async fn prop<T>(bus: &zbus::Connection, dest: &str, path: &str, iface: &str, name: &str) -> Result<T, String>
where
    T: TryFrom<zbus::OwnedVariant>,
    T::Error: std::fmt::Display,
{
    let reply = bus
        .call_method(Some(dest), path, Some("org.freedesktop.DBus.Properties"), "Get", &(iface, name))
        .await
        .map_err(|e| why(&e))?;
    let v: zbus::OwnedVariant = reply.body().deserialize().map_err(|e| e.to_string())?;
    T::try_from(v).map_err(|e| format!("{name}: {e}"))
}

/// The port GNOME's desktop sharing really listens on. It isn't fixed: the
/// service takes the next free one when remote login already has 3389.
async fn share_port(bus: &zbus::Connection) -> Option<u16> {
    const GRD: &str = "org.gnome.RemoteDesktop.User";
    const PATH: &str = "/org/gnome/RemoteDesktop/Rdp/Server";
    const IFACE: &str = "org.gnome.RemoteDesktop.Rdp.Server";
    // asked first, so that looking never starts the service
    let reply = bus
        .call_method(
            Some("org.freedesktop.DBus"),
            "/org/freedesktop/DBus",
            Some("org.freedesktop.DBus"),
            "NameHasOwner",
            &GRD,
        )
        .await
        .ok()?;
    if !reply.body().deserialize::<bool>().ok()? || !prop::<bool>(bus, GRD, PATH, IFACE, "Enabled").await.ok()? {
        return None;
    }
    let port = prop::<i32>(bus, GRD, PATH, IFACE, "Port").await.ok()?;
    u16::try_from(port).ok().filter(|p| *p > 0)
}

/// logind's own wording, without zbus's wrapper text.
fn why(e: &zbus::Error) -> String {
    match e {
        zbus::Error::MethodError(name, Some(msg), _) => format!("{msg} ({})", name.as_str()),
        other => other.to_string(),
    }
}

#[async_trait]
impl Backend for Logind {
    async fn can(&self, what: &str) -> Result<String, String> {
        self.manager(what, &()).await
    }
    async fn lock(&self) -> Result<(), String> {
        self.0
            .call_method(
                Some(DEST),
                "/org/freedesktop/login1/session/auto",
                Some("org.freedesktop.login1.Session"),
                "Lock",
                &(),
            )
            .await
            .map(|_| ())
            .map_err(|e| why(&e))
    }
    async fn suspend(&self) -> Result<(), String> {
        self.manager::<_, ()>("Suspend", &(false,)).await
    }
    async fn now(&self, kind: Kind) -> Result<(), String> {
        let m = if kind == Kind::Reboot { "Reboot" } else { "PowerOff" };
        self.manager::<_, ()>(m, &(false,)).await
    }
    async fn schedule(&self, kind: Kind, at_usec: u64) -> Result<(), String> {
        let t = if kind == Kind::Reboot { "reboot" } else { "poweroff" };
        self.manager::<_, ()>("ScheduleShutdown", &(t, at_usec)).await
    }
    async fn cancel(&self) -> Result<bool, String> {
        self.manager("CancelScheduledShutdown", &()).await
    }
    async fn session(&self) -> Result<Session, String> {
        // the user's graphical session; without one, their oldest session of any
        // kind; ("", "/") when there's none
        let display: zbus::OwnedVariant =
            prop(&self.0, DEST, "/org/freedesktop/login1/user/self", "org.freedesktop.login1.User", "Display").await?;
        let (id, path): (String, zbus::OwnedObjectPath) = display.try_into().map_err(|e: zbus::Error| e.to_string())?;
        if id.is_empty() {
            return Ok(Session::default());
        }
        let (path, iface) = (path.as_str(), "org.freedesktop.login1.Session");
        let kind: String = prop(&self.0, DEST, path, iface, "Type").await?;
        let remote: bool = prop(&self.0, DEST, path, iface, "Remote").await?;
        let seat: zbus::OwnedVariant = prop(&self.0, DEST, path, iface, "Seat").await?;
        let (seat, _): (String, zbus::OwnedObjectPath) = seat.try_into().map_err(|e: zbus::Error| e.to_string())?;
        if !at_the_pc(&kind, remote, &seat) {
            return Ok(Session::default());
        }
        let locked: bool = prop(&self.0, DEST, path, iface, "LockedHint").await?;
        let share_port = match &self.1 {
            Some(bus) => share_port(bus).await,
            None => None,
        };
        Ok(Session { local: true, locked, share_port })
    }
}

pub struct PowerModule {
    backend: Mutex<Option<Arc<dyn Backend>>>,
}

impl PowerModule {
    /// With `None`, the backend is the Host's system bus, taken at the first probe.
    pub fn new(backend: Option<Arc<dyn Backend>>) -> Self {
        Self { backend: Mutex::new(backend) }
    }

    fn backend(&self) -> Result<Arc<dyn Backend>, RpcError> {
        self.backend
            .lock()
            .ok()
            .and_then(|b| b.clone())
            .ok_or_else(|| RpcError::unsupported("power", "The system bus isn't reachable, so logind can't be asked."))
    }

    async fn run(&self, method: &str, params: &Value) -> Result<Value, RpcError> {
        let b = self.backend()?;
        fn fail(what: &'static str) -> impl Fn(String) -> RpcError {
            move |e| RpcError::backend(format!("The PC refused to {what}: {e}"))
        }
        match method {
            "lock" => {
                b.lock().await.map_err(fail("lock"))?;
                Ok(json!({ "action": "lock", "at": null }))
            }
            "suspend" => {
                b.suspend().await.map_err(fail("sleep"))?;
                Ok(json!({ "action": "suspend", "at": null }))
            }
            "reboot" | "shutdown" => {
                let (kind, action, verb) = if method == "reboot" {
                    (Kind::Reboot, "reboot", "restart")
                } else {
                    (Kind::PowerOff, "shutdown", "shut down")
                };
                let delay = params.get("delay_s").and_then(Value::as_u64).unwrap_or(0).min(3600);
                if delay == 0 {
                    b.now(kind).await.map_err(fail(verb))?;
                    return Ok(json!({ "action": action, "at": null }));
                }
                let at = time::OffsetDateTime::now_utc() + time::Duration::seconds(delay as i64);
                let usec = (at.unix_timestamp_nanos() / 1000) as u64;
                b.schedule(kind, usec).await.map_err(fail(verb))?;
                let at = at
                    .replace_nanosecond(0)
                    .unwrap_or(at)
                    .format(&time::format_description::well_known::Rfc3339)
                    .map_err(|e| RpcError::backend(e.to_string()))?;
                Ok(json!({ "action": action, "at": at }))
            }
            "cancel" => {
                let cancelled = b.cancel().await.map_err(fail("cancel"))?;
                Ok(json!({ "cancelled": cancelled }))
            }
            "session" => {
                let s = b
                    .session()
                    .await
                    .map_err(|e| RpcError::backend(format!("The PC couldn't say who is logged in: {e}")))?;
                Ok(json!({ "logged_in": s.local, "locked": s.local && s.locked, "share_port": s.share_port }))
            }
            _ => Err(RpcError::method_not_found()),
        }
    }
}

/// One capability from logind's Can* answer.
fn cap(id: &str, op: &str, answer: Result<String, String>) -> Capability {
    let c = Capability::available(id, 1, &[op]);
    match answer.as_deref() {
        Ok("yes") => c,
        Ok("challenge") => c.with_status(CapStatus::Degraded, "logind will ask for a password on the PC first."),
        Ok(other) => {
            Capability::available(id, 1, &[]).with_status(CapStatus::Unsupported, format!("logind says {other}."))
        }
        Err(e) => {
            Capability::available(id, 1, &[]).with_status(CapStatus::Unsupported, format!("logind didn't answer: {e}"))
        }
    }
}

#[async_trait]
impl Module for PowerModule {
    fn id(&self) -> &'static str {
        "power"
    }

    #[cfg_attr(not(unix), allow(unused_variables))]
    async fn probe(&self, host: &Host) -> Vec<Capability> {
        #[cfg(unix)]
        if let (Ok(mut b), Some(bus)) = (self.backend.lock(), host.system_bus.clone())
            && b.is_none()
        {
            *b = Some(Arc::new(Logind(bus, host.session_bus.clone())));
        }
        let Ok(b) = self.backend() else {
            let note = "The system bus isn't reachable.";
            return ["power.lock", "power.suspend", "power.reboot", "power.shutdown"]
                .iter()
                .map(|id| Capability::available(*id, 1, &[]).with_status(CapStatus::Unsupported, note))
                .collect();
        };
        vec![
            Capability::available("power.lock", 1, &["lock"]),
            cap("power.suspend", "suspend", b.can("CanSuspend").await),
            {
                let mut c = cap("power.reboot", "reboot", b.can("CanReboot").await);
                if !c.operations.is_empty() {
                    c.operations.push("cancel".into());
                }
                c
            },
            {
                let mut c = cap("power.shutdown", "shutdown", b.can("CanPowerOff").await);
                if !c.operations.is_empty() {
                    c.operations.push("cancel".into());
                }
                c
            },
        ]
    }

    fn methods(&self) -> &'static [MethodSpec] {
        METHODS
    }

    async fn call(&self, _ctx: &CallCtx, method: &str, params: Value) -> Result<Value, RpcError> {
        self.run(method, &params).await
    }
}
