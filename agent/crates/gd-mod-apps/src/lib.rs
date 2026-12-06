//! GlassDeck `apps` module: the host's XDG applications.
//!
//! - `apps.list`: every launchable app the desktop would show in its app grid,
//!   by desktop file id, with whether it's running now (matched through the
//!   systemd scope GNOME launches apps in).
//! - `apps.launch {id}`: `gio launch` on a listed desktop file, so Exec field
//!   codes, DBusActivatable and snaps work as from the app grid.
//! - `apps.icon_token {id, size}`: a one-time download of the app's icon (PNG
//!   or SVG) from the desktop's icon theme, its parents, hicolor or pixmaps.
//!
//! Schemas: `protocol/v1/apps.schema.json`.

pub mod desktop;

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use gd_core::{CallCtx, CapStatus, Capability, Host, MethodSpec, Module, Risk, RpcError, async_trait};
use serde_json::{Value, json};

/// This module's schema bundle, for `SchemaStore::add_bundle`.
pub const SCHEMAS: &str = include_str!("../../../../protocol/v1/apps.schema.json");

/// Schema `$id` for one of this module's types, e.g. `schema_id("ListResult")`.
pub fn schema_id(name: &str) -> String {
    format!("urn:glassdeck:v1:apps:{name}")
}

/// The module as glassdeckd registers it: the user's XDG dirs, launched with gio.
pub fn module() -> Arc<dyn Module> {
    Arc::new(
        AppsModule::new(Sources::from_env(), Arc::new(Gio::default())).with_placer(Arc::new(ShellPlacer::default())),
    )
}

/// Puts the next window of an app on a chosen monitor. On GNOME (Wayland)
/// only the shell can do that: GlassDeck's own small shell extension
/// (gnome/glassdeck-windows@glassdeck) does it when asked.
#[async_trait]
pub trait Placer: Send + Sync {
    /// Whether placing works on this desktop right now.
    async fn ready(&self) -> bool;
    /// Arms a one-shot rule: the next window of `app_id` goes to the monitor
    /// on `connector`. `Ok(false)`: there is no such monitor.
    async fn place_next(&self, app_id: &str, connector: &str) -> Result<bool, String>;
    /// The owner's open windows, as the extension's JSON array.
    async fn list_windows(&self) -> Result<Value, String> {
        Err(PLACE_MISSING.into())
    }
    /// Moves a window to the monitor on `connector`, top-left at fraction
    /// fx, fy of its work area (negative: GNOME picks). `Ok(false)`: the
    /// window or monitor is gone.
    async fn move_window(&self, _id: u32, _connector: &str, _fx: f64, _fy: f64) -> Result<bool, String> {
        Err(PLACE_MISSING.into())
    }
    /// Snaps a window into `zone` (one of [`ZONES`]) of the monitor on
    /// `connector`; for "move", its centre goes to fraction fx, fy.
    /// `Ok(false)`: the window or monitor is gone.
    async fn arrange_window(
        &self,
        _id: u32,
        _connector: &str,
        _zone: &str,
        _fx: f64,
        _fy: f64,
    ) -> Result<bool, String> {
        Err(PLACE_MISSING.into())
    }
    /// One of [`WINDOW_ACTIONS`] on a window. `Ok(false)`: it's gone, or
    /// the window won't allow it.
    async fn window_action(&self, _id: u32, _action: &str) -> Result<bool, String> {
        Err(PLACE_MISSING.into())
    }
}

/// Where `arrange_window` can put a window: maximized, halves, quarters, or
/// moved with its own size.
pub const ZONES: &[&str] = &["full", "left", "right", "top", "bottom", "tl", "tr", "bl", "br", "move"];

const WINDOW_REFUSED: &str = "That window has closed, or it doesn't allow that.";

/// What `window_action` does ("close" goes through `close_window`).
pub const WINDOW_ACTIONS: &[&str] = &["focus", "minimize"];

/// No placing (other desktops, tests).
pub struct NoPlacer;

#[async_trait]
impl Placer for NoPlacer {
    async fn ready(&self) -> bool {
        false
    }
    async fn place_next(&self, _: &str, _: &str) -> Result<bool, String> {
        Err(PLACE_MISSING.into())
    }
}

pub const PLACE_MISSING: &str = "Opening apps on a chosen screen needs the GlassDeck window placement extension \
     turned on in GNOME (once; then log out and back in).";

/// The GNOME Shell extension, on the session bus.
#[derive(Default)]
pub struct ShellPlacer {
    #[cfg(unix)]
    bus: tokio::sync::OnceCell<Option<zbus::Connection>>,
}

#[cfg(unix)]
impl ShellPlacer {
    const NAME: &'static str = "org.glassdeck.Windows";

    async fn bus(&self) -> Option<&zbus::Connection> {
        self.bus.get_or_init(|| async { zbus::Connection::session().await.ok() }).await.as_ref()
    }
}

#[async_trait]
impl Placer for ShellPlacer {
    #[cfg(unix)]
    async fn ready(&self) -> bool {
        let Some(bus) = self.bus().await else { return false };
        let Ok(dbus) = zbus::fdo::DBusProxy::new(bus).await else { return false };
        let Ok(name) = zbus::names::BusName::try_from(Self::NAME) else { return false };
        dbus.name_has_owner(name).await.unwrap_or(false)
    }
    #[cfg(not(unix))]
    async fn ready(&self) -> bool {
        false
    }

    #[cfg(unix)]
    async fn place_next(&self, app_id: &str, connector: &str) -> Result<bool, String> {
        if !self.ready().await {
            return Err(PLACE_MISSING.into());
        }
        let bus = self.bus().await.ok_or(PLACE_MISSING)?;
        let reply = bus
            .call_method(
                Some(Self::NAME),
                "/org/glassdeck/Windows",
                Some("org.glassdeck.Windows"),
                "PlaceNext",
                &(app_id, connector, 20_000u32),
            )
            .await
            .map_err(|e| format!("The window placement extension didn't answer: {e}"))?;
        reply.body().deserialize::<bool>().map_err(|e| e.to_string())
    }
    #[cfg(not(unix))]
    async fn place_next(&self, _: &str, _: &str) -> Result<bool, String> {
        Err("Opening apps on a chosen screen isn't built for this PC yet.".into())
    }

    #[cfg(unix)]
    async fn list_windows(&self) -> Result<Value, String> {
        let reply = self.call("ListWindows", &()).await?;
        let text: String = reply.body().deserialize().map_err(|e| e.to_string())?;
        serde_json::from_str(&text).map_err(|e| format!("The window extension sent a bad list: {e}"))
    }

    #[cfg(unix)]
    async fn move_window(&self, id: u32, connector: &str, fx: f64, fy: f64) -> Result<bool, String> {
        let reply = self.call("MoveWindow", &(id, connector, fx, fy)).await?;
        reply.body().deserialize::<bool>().map_err(|e| e.to_string())
    }

    #[cfg(unix)]
    async fn arrange_window(&self, id: u32, connector: &str, zone: &str, fx: f64, fy: f64) -> Result<bool, String> {
        let reply = self.call("ArrangeWindow", &(id, connector, zone, fx, fy)).await?;
        reply.body().deserialize::<bool>().map_err(|e| e.to_string())
    }

    #[cfg(unix)]
    async fn window_action(&self, id: u32, action: &str) -> Result<bool, String> {
        let reply = self.call("WindowAction", &(id, action)).await?;
        reply.body().deserialize::<bool>().map_err(|e| e.to_string())
    }
}

#[cfg(unix)]
impl ShellPlacer {
    async fn call<B>(&self, method: &str, body: &B) -> Result<zbus::Message, String>
    where
        B: zbus::export::serde::Serialize + zbus::zvariant::DynamicType,
    {
        if !self.ready().await {
            return Err(PLACE_MISSING.into());
        }
        let bus = self.bus().await.ok_or(PLACE_MISSING)?;
        bus.call_method(Some(Self::NAME), "/org/glassdeck/Windows", Some("org.glassdeck.Windows"), method, body)
            .await
            .map_err(|e| {
                if e.to_string().contains("UnknownMethod") {
                    WINDOWS_OLD.to_string()
                } else {
                    format!("The window extension didn't answer: {e}")
                }
            })
    }
}

pub const WINDOWS_OLD: &str = "Seeing and moving open windows needs the newer GlassDeck windows extension: \
     log out of the PC and back in once to load it.";

static METHODS: &[MethodSpec] = &[
    MethodSpec {
        name: "list",
        scope: "apps.launch",
        risk: Risk::Read,
        params_schema: "urn:glassdeck:v1:apps:ListParams",
        result_schema: "urn:glassdeck:v1:apps:ListResult",
    },
    MethodSpec {
        name: "launch",
        scope: "apps.launch",
        risk: Risk::Benign,
        params_schema: "urn:glassdeck:v1:apps:LaunchParams",
        result_schema: "urn:glassdeck:v1:apps:Ok",
    },
    MethodSpec {
        name: "icon_token",
        scope: "apps.launch",
        risk: Risk::Read,
        params_schema: "urn:glassdeck:v1:apps:IconTokenParams",
        result_schema: "urn:glassdeck:v1:apps:IconTokenResult",
    },
    MethodSpec {
        name: "windows",
        scope: "apps.windows",
        risk: Risk::Read,
        params_schema: "urn:glassdeck:v1:apps:WindowsParams",
        result_schema: "urn:glassdeck:v1:apps:WindowsResult",
    },
    MethodSpec {
        name: "move_window",
        scope: "apps.windows",
        risk: Risk::Benign,
        params_schema: "urn:glassdeck:v1:apps:MoveWindowParams",
        result_schema: "urn:glassdeck:v1:apps:Ok",
    },
    MethodSpec {
        name: "arrange_window",
        scope: "apps.windows",
        risk: Risk::Benign,
        params_schema: "urn:glassdeck:v1:apps:ArrangeWindowParams",
        result_schema: "urn:glassdeck:v1:apps:Ok",
    },
    MethodSpec {
        name: "window_action",
        scope: "apps.windows",
        risk: Risk::Benign,
        params_schema: "urn:glassdeck:v1:apps:WindowActionParams",
        result_schema: "urn:glassdeck:v1:apps:Ok",
    },
    MethodSpec {
        name: "close_window",
        scope: "apps.windows",
        risk: Risk::Consequential,
        params_schema: "urn:glassdeck:v1:apps:CloseWindowParams",
        result_schema: "urn:glassdeck:v1:apps:Ok",
    },
];

#[derive(Debug, Clone)]
pub struct Sources {
    /// XDG data dirs in precedence order (data home first); `applications/` is under each.
    pub data_dirs: Vec<PathBuf>,
    /// The desktop names from XDG_CURRENT_DESKTOP, for OnlyShowIn / NotShowIn.
    pub desktops: Vec<String>,
    /// Where `/proc` is, for `running`.
    pub proc_dir: PathBuf,
    /// The desktop's icon theme (GNOME's icon-theme setting); None: hicolor only.
    pub icon_theme: Option<String>,
}

impl Sources {
    /// From the environment, with the XDG spec's defaults.
    pub fn from_env() -> Self {
        let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
        let data_home = std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .unwrap_or_else(|| home.join(".local/share"));
        let dirs = std::env::var("XDG_DATA_DIRS")
            .ok()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "/usr/local/share:/usr/share".into());
        let mut data_dirs = vec![data_home.clone(), data_home.join("flatpak/exports/share")];
        data_dirs.extend(dirs.split(':').filter(|d| !d.is_empty()).map(PathBuf::from));
        for extra in ["/var/lib/flatpak/exports/share", "/var/lib/snapd/desktop"] {
            if !data_dirs.iter().any(|d| d == Path::new(extra)) {
                data_dirs.push(extra.into());
            }
        }
        let desktops = std::env::var("XDG_CURRENT_DESKTOP")
            .unwrap_or_default()
            .split(':')
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect();
        // asked once, at start-up
        let icon_theme = std::process::Command::new("gsettings")
            .args(["get", "org.gnome.desktop.interface", "icon-theme"])
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().trim_matches('\'').to_string())
            .filter(|t| !t.is_empty());
        Self { data_dirs, desktops, proc_dir: "/proc".into(), icon_theme }
    }
}

/// Starts an app from its desktop file. The real one is `gio launch`; tests record.
#[async_trait]
pub trait Launcher: Send + Sync {
    async fn launch(&self, desktop_file: &Path) -> Result<(), String>;
}

/// True when `systemd-run` and a user service manager are reachable.
fn systemd_run_available() -> bool {
    std::env::var_os("XDG_RUNTIME_DIR").is_some_and(|d| Path::new(&d).join("systemd/private").exists())
        && std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| d.join("systemd-run").is_file()))
}

/// Launches through `gio launch`; `program` is replaceable for tests.
pub struct Gio {
    program: std::ffi::OsString,
}

impl Default for Gio {
    fn default() -> Self {
        Self { program: "gio".into() }
    }
}

#[async_trait]
impl Launcher for Gio {
    async fn launch(&self, desktop_file: &Path) -> Result<(), String> {
        // Wait for gio's exit status only. The app it starts inherits gio's
        // stdio, so waiting for output (EOF) would wait for the app to quit.
        //
        // glassdeckd runs hardened (NoNewPrivileges, MemoryDenyWriteExecute),
        // and a child inherits that: snaps (setuid snap-confine) and Electron
        // apps (JIT, chrome-sandbox) then fail to start. So when the user's
        // systemd is there, gio runs in its own transient unit, started by the
        // service manager and outside the agent's restrictions. KillMode=process
        // keeps the app alive after gio exits; --wait still gives gio's status.
        let mut cmd = if self.program == "gio" && systemd_run_available() {
            let mut c = tokio::process::Command::new("systemd-run");
            c.args(["--user", "--wait", "--collect", "--quiet", "-p", "KillMode=process", "--", "gio"]);
            c
        } else {
            tokio::process::Command::new(&self.program)
        };
        let mut child = cmd
            .arg("launch")
            .arg(desktop_file)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| format!("can't run gio: {e}"))?;
        let status = tokio::time::timeout(Duration::from_secs(10), child.wait())
            .await
            .map_err(|_| "gio didn't answer in time".to_string())?
            .map_err(|e| format!("gio failed: {e}"))?;
        if status.success() { Ok(()) } else { Err(format!("gio launch failed ({status})")) }
    }
}

pub struct AppsModule {
    src: Sources,
    launcher: Arc<dyn Launcher>,
    placer: Arc<dyn Placer>,
}

impl AppsModule {
    pub fn new(src: Sources, launcher: Arc<dyn Launcher>) -> Self {
        Self { src, launcher, placer: Arc::new(NoPlacer) }
    }

    #[must_use]
    pub fn with_placer(mut self, placer: Arc<dyn Placer>) -> Self {
        self.placer = placer;
        self
    }

    fn apps(&self) -> Vec<desktop::Entry> {
        desktop::scan(&self.src.data_dirs, &self.src.desktops)
    }

    fn list(&self) -> Value {
        let running = desktop::running_ids(&self.src.proc_dir);
        let apps: Vec<Value> = self
            .apps()
            .into_iter()
            .map(|e| {
                let stem = e.id.trim_end_matches(".desktop").to_string();
                json!({
                    "id": e.id,
                    "name": e.name,
                    "comment": e.comment,
                    "categories": e.categories,
                    "running": running.contains(&stem),
                })
            })
            .collect();
        json!({ "apps": apps })
    }

    fn window_id(params: &Value) -> Result<u32, RpcError> {
        params
            .get("id")
            .and_then(Value::as_u64)
            .and_then(|v| u32::try_from(v).ok())
            .ok_or_else(|| RpcError::invalid_params("/id", "Which window?"))
    }

    fn monitor_of(params: &Value) -> Result<&str, RpcError> {
        params
            .get("monitor")
            .and_then(Value::as_str)
            .ok_or_else(|| RpcError::invalid_params("/monitor", "Which screen?"))
    }

    fn window_done(r: Result<bool, String>) -> Result<Value, RpcError> {
        Self::window_done_or(r, "That window or screen isn't there any more.")
    }

    /// For arrange, focus, minimize and close, where `false` can also mean
    /// the window doesn't allow it.
    fn window_done_or(r: Result<bool, String>, gone: &str) -> Result<Value, RpcError> {
        match r {
            Ok(true) => Ok(json!({ "ok": true })),
            Ok(false) => Err(RpcError::not_found(gone)),
            Err(e) => Err(RpcError::unsupported("apps.windows", e)),
        }
    }

    fn id_of(params: &Value) -> Result<String, RpcError> {
        let id = params.get("id").and_then(Value::as_str).unwrap_or("");
        if desktop::valid_id(id) {
            Ok(id.to_string())
        } else {
            Err(RpcError::invalid_params("/id", "That isn't a desktop file id."))
        }
    }
}

#[async_trait]
impl Module for AppsModule {
    fn id(&self) -> &'static str {
        "apps"
    }

    async fn probe(&self, _host: &Host) -> Vec<Capability> {
        let launch = if self.apps().is_empty() {
            Capability::available("apps.launch", 1, &[]).with_status(CapStatus::Unsupported, "No desktop apps found.")
        } else {
            Capability::available("apps.launch", 1, &["list", "launch"])
        };
        let ready = self.placer.ready().await;
        let place = if ready {
            Capability::available("apps.place", 1, &["launch"])
        } else {
            Capability::available("apps.place", 1, &[]).with_status(CapStatus::Unsupported, PLACE_MISSING)
        };
        let windows = if ready {
            Capability::available(
                "apps.windows",
                1,
                &["windows", "move_window", "arrange_window", "window_action", "close_window"],
            )
        } else {
            Capability::available("apps.windows", 1, &[]).with_status(CapStatus::Unsupported, PLACE_MISSING)
        };
        vec![launch, Capability::available("apps.icons", 1, &["icon_token"]), place, windows]
    }

    fn methods(&self) -> &'static [MethodSpec] {
        METHODS
    }

    async fn call(&self, ctx: &CallCtx, method: &str, params: Value) -> Result<Value, RpcError> {
        match method {
            "list" => Ok(self.list()),
            "launch" => {
                let id = Self::id_of(&params)?;
                let entry = self
                    .apps()
                    .into_iter()
                    .find(|e| e.id == id)
                    .ok_or_else(|| RpcError::not_found("That app isn't installed any more."))?;
                if let Some(monitor) = params.get("monitor").and_then(Value::as_str) {
                    match self.placer.place_next(&entry.id, monitor).await {
                        Ok(true) => {}
                        Ok(false) => {
                            return Err(RpcError::invalid_params("/monitor", "That screen isn't connected right now."));
                        }
                        Err(e) => return Err(RpcError::unsupported("apps.place", e)),
                    }
                }
                self.launcher
                    .launch(&entry.path)
                    .await
                    .map_err(|e| RpcError::backend(format!("{} didn't start: {e}", entry.name)))?;
                Ok(json!({ "ok": true }))
            }
            "windows" => {
                let list = self.placer.list_windows().await.map_err(|e| RpcError::unsupported("apps.windows", e))?;
                Ok(json!({ "windows": list }))
            }
            "move_window" => {
                let id = Self::window_id(&params)?;
                let monitor = Self::monitor_of(&params)?;
                let f = |k: &str| params.get(k).and_then(Value::as_f64).unwrap_or(-1.0).clamp(-1.0, 1.0);
                Self::window_done(self.placer.move_window(id, monitor, f("fx"), f("fy")).await)
            }
            "arrange_window" => {
                let id = Self::window_id(&params)?;
                let monitor = Self::monitor_of(&params)?;
                let zone = params
                    .get("zone")
                    .and_then(Value::as_str)
                    .filter(|z| ZONES.contains(z))
                    .ok_or_else(|| RpcError::invalid_params("/zone", "Where on the screen?"))?;
                let f = |k: &str| params.get(k).and_then(Value::as_f64).unwrap_or(0.5).clamp(0.0, 1.0);
                Self::window_done_or(
                    self.placer.arrange_window(id, monitor, zone, f("fx"), f("fy")).await,
                    WINDOW_REFUSED,
                )
            }
            "window_action" => {
                let id = Self::window_id(&params)?;
                let action = params
                    .get("action")
                    .and_then(Value::as_str)
                    .filter(|a| WINDOW_ACTIONS.contains(a))
                    .ok_or_else(|| RpcError::invalid_params("/action", "Bring it to the front, or minimise it?"))?;
                Self::window_done_or(self.placer.window_action(id, action).await, WINDOW_REFUSED)
            }
            "close_window" => {
                let id = Self::window_id(&params)?;
                Self::window_done_or(self.placer.window_action(id, "close").await, WINDOW_REFUSED)
            }
            "icon_token" => {
                let id = Self::id_of(&params)?;
                let blobs = ctx
                    .blobs
                    .as_ref()
                    .ok_or_else(|| RpcError::unsupported("apps.icons", "This agent has no file transfer."))?;
                let size = params.get("size").and_then(Value::as_u64).unwrap_or(128).clamp(16, 512) as u32;
                let entry = self
                    .apps()
                    .into_iter()
                    .find(|e| e.id == id)
                    .ok_or_else(|| RpcError::not_found("That app isn't installed any more."))?;
                let themes = desktop::theme_chain(&self.src.data_dirs, self.src.icon_theme.as_deref());
                let (path, mime) = entry
                    .icon
                    .as_deref()
                    .and_then(|i| desktop::find_icon(&self.src.data_dirs, &themes, i, size))
                    .ok_or_else(|| RpcError::not_found(format!("{} has no icon file.", entry.name)))?;
                let data =
                    tokio::fs::read(&path).await.map_err(|e| RpcError::backend(format!("Can't read the icon: {e}")))?;
                let t = blobs.offer(&ctx.device, mime, data)?;
                Ok(json!({ "path": t.path, "expires_s": t.expires_s }))
            }
            _ => Err(RpcError::method_not_found()),
        }
    }
}

#[cfg(all(test, unix))]
mod launch_tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    /// A fake gio that leaves a long-lived child holding its stdout and stderr,
    /// like a real app does: launch must return as soon as gio itself exits.
    #[tokio::test]
    async fn does_not_wait_for_the_launched_app() {
        let dir = std::env::temp_dir().join(format!("gd-apps-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let fake = dir.join("gio");
        std::fs::write(&fake, "#!/bin/sh\nsleep 30 &\nexit 0\n").unwrap();
        std::fs::set_permissions(&fake, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        let t = std::time::Instant::now();
        let r = Gio { program: fake.clone().into() }.launch(Path::new("x.desktop")).await;
        assert_eq!(r, Ok(()));
        assert!(t.elapsed() < Duration::from_secs(5), "waited {:?}", t.elapsed());
        std::fs::write(&fake, "#!/bin/sh\nexit 3\n").unwrap();
        assert!(Gio { program: fake.into() }.launch(Path::new("x.desktop")).await.is_err());
        let _ = std::fs::remove_dir_all(dir);
    }
}
