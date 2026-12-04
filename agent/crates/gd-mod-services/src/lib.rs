//! GlassDeck `services` module: systemd service units over D-Bus (zbus).
//!
//! - `services.list` (Read, `monitor.read`): the system manager's services and
//!   the desktop user's own (`systemctl --user`), with their state.
//! - `services.start`, `stop`, `restart` (Consequential, `services.control`).
//! - `services.enable`, `disable` (Destructive, `services.manage`): the router
//!   asks the deck to confirm first.
//!
//! A unit must be one `list` reports (PROTOCOL.md §3 rule 2). Units that keep
//! the desktop, D-Bus, networking or GlassDeck itself running are `protected`:
//! they can be started but not stopped, restarted or disabled from a deck.
//!
//! systemd asks polkit whether the user may act on a system unit. This module
//! never asks for interactive authorization, so a refusal comes back at once
//! as a plain "not allowed" error rather than a password prompt on the PC.
//! A missing bus makes the capability unsupported. Schemas:
//! `protocol/v1/services.schema.json`.

use std::sync::{Arc, Mutex};

use gd_core::{CallCtx, CapStatus, Capability, Host, MethodSpec, Module, Risk, RpcError, async_trait};
use serde_json::{Value, json};

/// This module's schema bundle, for `SchemaStore::add_bundle`.
pub const SCHEMAS: &str = include_str!("../../../../protocol/v1/services.schema.json");

/// Schema `$id` for one of this module's types, e.g. `schema_id("ListResult")`.
pub fn schema_id(name: &str) -> String {
    format!("urn:glassdeck:v1:services:{name}")
}

/// The module as glassdeckd registers it. It takes the Host's buses at the first probe.
pub fn module() -> Arc<dyn Module> {
    Arc::new(ServicesModule::new(None, None))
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

const ACT: &str = "urn:glassdeck:v1:services:ActParams";
const OK: &str = "urn:glassdeck:v1:services:Ok";

static METHODS: &[MethodSpec] = &[
    spec(
        "list",
        "monitor.read",
        Risk::Read,
        "urn:glassdeck:v1:services:ListParams",
        "urn:glassdeck:v1:services:ListResult",
    ),
    spec("start", "services.control", Risk::Consequential, ACT, OK),
    spec("stop", "services.control", Risk::Consequential, ACT, OK),
    spec("restart", "services.control", Risk::Consequential, ACT, OK),
    spec("enable", "services.manage", Risk::Destructive, ACT, OK),
    spec("disable", "services.manage", Risk::Destructive, ACT, OK),
];

/// Which manager: the system's or the desktop user's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bus {
    System,
    User,
}

impl Bus {
    pub fn as_str(self) -> &'static str {
        match self {
            Bus::System => "system",
            Bus::User => "user",
        }
    }
}

/// One service as the backend reports it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct UnitRow {
    pub name: String,
    pub description: String,
    pub load: String,
    pub active: String,
    pub sub: String,
    /// The unit file state, or None when it has no unit file.
    pub enabled: Option<String>,
}

/// start / stop / restart / enable / disable
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verb {
    Start,
    Stop,
    Restart,
    Enable,
    Disable,
}

/// Why the backend failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fail {
    /// polkit (or D-Bus policy) said no.
    Denied(String),
    Other(String),
}

/// What the module needs from one systemd manager. The real one talks D-Bus; tests use a fake.
#[async_trait]
pub trait Backend: Send + Sync {
    async fn list(&self) -> Result<Vec<UnitRow>, Fail>;
    async fn act(&self, verb: Verb, unit: &str) -> Result<(), Fail>;
}

#[cfg(unix)]
/// A systemd manager on a D-Bus connection (the system bus, or the user's session bus).
pub struct Systemd(pub zbus::Connection);

#[cfg(unix)]
const DEST: &str = "org.freedesktop.systemd1";
#[cfg(unix)]
const PATH: &str = "/org/freedesktop/systemd1";
#[cfg(unix)]
const MANAGER: &str = "org.freedesktop.systemd1.Manager";

#[cfg(unix)]
/// systemd's own wording. Access errors become `Denied`.
fn fail(e: zbus::Error) -> Fail {
    match &e {
        zbus::Error::MethodError(name, msg, _) => {
            let n = name.as_str();
            let text = msg.clone().unwrap_or_else(|| n.to_string());
            if n.ends_with(".AccessDenied")
                || n.ends_with(".InteractiveAuthorizationRequired")
                || n.ends_with(".AuthFailed")
            {
                Fail::Denied(text)
            } else {
                Fail::Other(format!("{text} ({n})"))
            }
        }
        _ => Fail::Other(e.to_string()),
    }
}

#[cfg(unix)]
type ListUnitsRow =
    (String, String, String, String, String, String, zbus::OwnedObjectPath, u32, String, zbus::OwnedObjectPath);

#[cfg(unix)]
impl Systemd {
    async fn call<B, R>(&self, method: &str, body: &B) -> Result<R, Fail>
    where
        B: serde::Serialize + zbus::zvariant::DynamicType,
        R: for<'d> serde::Deserialize<'d> + zbus::zvariant::Type,
    {
        // no ALLOW_INTERACTIVE_AUTHORIZATION flag: polkit answers yes or no, it never prompts
        let reply = self.0.call_method(Some(DEST), PATH, Some(MANAGER), method, body).await.map_err(fail)?;
        reply.body().deserialize::<R>().map_err(|e| Fail::Other(e.to_string()))
    }
}

#[cfg(unix)]
#[async_trait]
impl Backend for Systemd {
    async fn list(&self) -> Result<Vec<UnitRow>, Fail> {
        let loaded: Vec<ListUnitsRow> = self.call("ListUnits", &()).await?;
        let files: Vec<(String, String)> = self.call("ListUnitFiles", &()).await?;
        Ok(merge(
            loaded.into_iter().map(|u| UnitRow {
                name: u.0,
                description: u.1,
                load: u.2,
                active: u.3,
                sub: u.4,
                enabled: None,
            }),
            files.into_iter().filter_map(|(path, state)| Some((path.rsplit('/').next()?.to_string(), state))),
        ))
    }

    async fn act(&self, verb: Verb, unit: &str) -> Result<(), Fail> {
        match verb {
            Verb::Start => self.call::<_, zbus::OwnedObjectPath>("StartUnit", &(unit, "replace")).await.map(|_| ()),
            Verb::Stop => self.call::<_, zbus::OwnedObjectPath>("StopUnit", &(unit, "replace")).await.map(|_| ()),
            Verb::Restart => self.call::<_, zbus::OwnedObjectPath>("RestartUnit", &(unit, "replace")).await.map(|_| ()),
            Verb::Enable => {
                self.call::<_, (bool, Vec<(String, String, String)>)>("EnableUnitFiles", &(vec![unit], false, false))
                    .await?;
                self.call::<_, ()>("Reload", &()).await
            }
            Verb::Disable => {
                self.call::<_, Vec<(String, String, String)>>("DisableUnitFiles", &(vec![unit], false)).await?;
                self.call::<_, ()>("Reload", &()).await
            }
        }
    }
}

/// Services from ListUnits joined with unit file states from ListUnitFiles.
/// Installed services that aren't loaded show as `inactive`. Templates
/// (`foo@.service`) are left out: they can't be started without an instance.
pub fn merge(
    loaded: impl IntoIterator<Item = UnitRow>,
    files: impl IntoIterator<Item = (String, String)>,
) -> Vec<UnitRow> {
    let mut by: std::collections::BTreeMap<String, UnitRow> = std::collections::BTreeMap::new();
    for u in loaded {
        if u.name.ends_with(".service") && !u.name.contains("@.") {
            by.insert(u.name.clone(), u);
        }
    }
    for (name, state) in files {
        if !name.ends_with(".service") || name.contains("@.") {
            continue;
        }
        let row = by.entry(name.clone()).or_insert_with(|| UnitRow {
            name,
            load: "not-loaded".into(),
            active: "inactive".into(),
            sub: "dead".into(),
            ..Default::default()
        });
        row.enabled = Some(state);
    }
    by.into_values().collect()
}

/// Units a deck may start but not stop, restart or disable: losing them takes
/// the desktop, the bus, the network or GlassDeck itself away.
pub fn protected(name: &str) -> bool {
    const EXACT: &[&str] = &[
        "dbus.service",
        "dbus-broker.service",
        "polkit.service",
        "display-manager.service",
        "gdm.service",
        "sddm.service",
        "lightdm.service",
        "NetworkManager.service",
        "systemd-networkd.service",
        "systemd-resolved.service",
        "wpa_supplicant.service",
        "pipewire.service",
        "wireplumber.service",
        "ssh.service",
        "sshd.service",
        "tailscaled.service",
    ];
    let base = name.strip_suffix(".service").unwrap_or(name);
    EXACT.contains(&name)
        || base.starts_with("glassdeck")
        || base.starts_with("gnome-shell")
        || base.starts_with("org.gnome.Shell")
        || base.starts_with("systemd-logind")
        || base.starts_with("user@")
        || base.starts_with("session-")
}

pub struct ServicesModule {
    system: Mutex<Option<Arc<dyn Backend>>>,
    user: Mutex<Option<Arc<dyn Backend>>>,
}

impl ServicesModule {
    /// With `None`, a manager is taken from the Host's buses at the first probe.
    pub fn new(system: Option<Arc<dyn Backend>>, user: Option<Arc<dyn Backend>>) -> Self {
        Self { system: Mutex::new(system), user: Mutex::new(user) }
    }

    fn backend(&self, bus: Bus) -> Option<Arc<dyn Backend>> {
        let slot = if bus == Bus::System { &self.system } else { &self.user };
        slot.lock().ok().and_then(|b| b.clone())
    }

    fn need(&self, bus: Bus) -> Result<Arc<dyn Backend>, RpcError> {
        self.backend(bus).ok_or_else(|| {
            RpcError::unsupported(
                "services",
                match bus {
                    Bus::System => "The system bus isn't reachable, so systemd can't be asked.",
                    Bus::User => "There's no desktop session bus, so the user's services can't be reached.",
                },
            )
        })
    }

    async fn list(&self, which: &str) -> Result<Value, RpcError> {
        let mut units = Vec::new();
        let mut buses = json!({ "system": false, "user": false });
        let mut last_err = None;
        for bus in [Bus::System, Bus::User] {
            if which != "all" && which != bus.as_str() {
                continue;
            }
            let Some(b) = self.backend(bus) else { continue };
            match b.list().await {
                Ok(rows) => {
                    buses[bus.as_str()] = json!(true);
                    units.extend(rows.into_iter().map(|u| {
                        json!({
                            "protected": protected(&u.name), "name": u.name, "bus": bus.as_str(),
                            "description": u.description, "load": u.load, "active": u.active,
                            "sub": u.sub, "enabled": u.enabled,
                        })
                    }));
                }
                Err(Fail::Denied(e) | Fail::Other(e)) => last_err = Some(e),
            }
        }
        if buses["system"] == json!(false) && buses["user"] == json!(false) {
            return Err(match last_err {
                Some(e) => RpcError::backend(format!("systemd didn't answer: {e}")),
                None => RpcError::unsupported("services", "Neither the system bus nor a session bus is reachable."),
            });
        }
        Ok(json!({ "units": units, "buses": buses }))
    }

    async fn act(&self, verb: Verb, params: &Value) -> Result<Value, RpcError> {
        let name = params.get("name").and_then(Value::as_str).unwrap_or_default();
        let bus = if params.get("bus").and_then(Value::as_str) == Some("user") { Bus::User } else { Bus::System };
        let b = self.need(bus)?;
        if matches!(verb, Verb::Stop | Verb::Restart | Verb::Disable) && protected(name) {
            return Err(RpcError::backend(format!(
                "{name} keeps the PC usable from here (the desktop, the network or GlassDeck), so the deck won't stop or disable it."
            )));
        }
        // only units systemd itself listed (PROTOCOL.md §3 rule 2)
        let rows = b.list().await.map_err(|(Fail::Denied(e) | Fail::Other(e))| RpcError::backend(e))?;
        if !rows.iter().any(|u| u.name == name) {
            return Err(RpcError::not_found(format!("There's no {} service called {name}.", bus.as_str())));
        }
        b.act(verb, name).await.map_err(|e| match e {
            Fail::Denied(why) => {
                let what = match verb {
                    Verb::Start => "start",
                    Verb::Stop => "stop",
                    Verb::Restart => "restart",
                    Verb::Enable => "enable",
                    Verb::Disable => "disable",
                };
                RpcError::backend(format!(
                    "The PC doesn't let GlassDeck {what} {name}: polkit needs an administrator's password for that, and the deck can't give one. ({why})"
                ))
                .with_data(json!({ "reason": "polkit" }))
            }
            Fail::Other(why) => RpcError::backend(format!("systemd couldn't do that: {why}")),
        })?;
        Ok(json!({ "ok": true }))
    }
}

#[async_trait]
impl Module for ServicesModule {
    fn id(&self) -> &'static str {
        "services"
    }

    async fn probe(&self, host: &Host) -> Vec<Capability> {
        #[cfg(unix)]
        {
            if let (Ok(mut b), Some(bus)) = (self.system.lock(), host.system_bus.clone())
                && b.is_none()
            {
                *b = Some(Arc::new(Systemd(bus)));
            }
            if let (Ok(mut b), Some(bus)) = (self.user.lock(), host.session_bus.clone())
                && b.is_none()
            {
                *b = Some(Arc::new(Systemd(bus)));
            }
        }
        #[cfg(not(unix))]
        let _ = host;
        let ops = &["list", "start", "stop", "restart", "enable", "disable"];
        let mut answered = Vec::new();
        let mut notes = Vec::new();
        for bus in [Bus::System, Bus::User] {
            match self.backend(bus) {
                None => notes.push(format!("The {} manager isn't reachable.", bus.as_str())),
                Some(b) => match b.list().await {
                    Ok(_) => answered.push(bus),
                    Err(Fail::Denied(e) | Fail::Other(e)) => {
                        notes.push(format!("The {} manager didn't answer: {e}", bus.as_str()))
                    }
                },
            }
        }
        let c = Capability::available("services", 1, ops);
        vec![match answered.len() {
            2 => c,
            1 => c.with_status(CapStatus::Degraded, notes.join(" ")),
            _ => Capability::available("services", 1, &[]).with_status(CapStatus::Unsupported, notes.join(" ")),
        }]
    }

    fn methods(&self) -> &'static [MethodSpec] {
        METHODS
    }

    async fn call(&self, _ctx: &CallCtx, method: &str, params: Value) -> Result<Value, RpcError> {
        match method {
            "list" => self.list(params.get("bus").and_then(Value::as_str).unwrap_or("all")).await,
            "start" => self.act(Verb::Start, &params).await,
            "stop" => self.act(Verb::Stop, &params).await,
            "restart" => self.act(Verb::Restart, &params).await,
            "enable" => self.act(Verb::Enable, &params).await,
            "disable" => self.act(Verb::Disable, &params).await,
            _ => Err(RpcError::method_not_found()),
        }
    }
}
