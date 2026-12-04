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
    Arc::new(AppsModule::new(Sources::from_env(), Arc::new(Gio::default())))
}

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
}

impl AppsModule {
    pub fn new(src: Sources, launcher: Arc<dyn Launcher>) -> Self {
        Self { src, launcher }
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
        vec![launch, Capability::available("apps.icons", 1, &["icon_token"])]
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
                self.launcher
                    .launch(&entry.path)
                    .await
                    .map_err(|e| RpcError::backend(format!("{} didn't start: {e}", entry.name)))?;
                Ok(json!({ "ok": true }))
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
