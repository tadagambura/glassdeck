//! GlassDeck `apps` module: the host's XDG applications.
//!
//! - `apps.list`: every launchable app the desktop would show in its app grid,
//!   by desktop file id, with whether it's running now (matched through the
//!   systemd scope GNOME launches apps in).
//! - `apps.launch {id}`: `gio launch` on a listed desktop file, so Exec field
//!   codes, DBusActivatable and snaps work as from the app grid.
//! - `apps.icon_token`: needs the agent's blob store; `unsupported` until then.
//!
//! Schemas: `protocol/v1/apps.schema.json`.

pub mod desktop;

use std::path::{Path, PathBuf};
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
    Arc::new(AppsModule::new(Sources::from_env(), Arc::new(Gio)))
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
        Self { data_dirs, desktops, proc_dir: "/proc".into() }
    }
}

/// Starts an app from its desktop file. The real one is `gio launch`; tests record.
#[async_trait]
pub trait Launcher: Send + Sync {
    async fn launch(&self, desktop_file: &Path) -> Result<(), String>;
}

pub struct Gio;

#[async_trait]
impl Launcher for Gio {
    async fn launch(&self, desktop_file: &Path) -> Result<(), String> {
        let out = tokio::time::timeout(
            Duration::from_secs(10),
            tokio::process::Command::new("gio").arg("launch").arg(desktop_file).kill_on_drop(true).output(),
        )
        .await
        .map_err(|_| "gio didn't answer in time".to_string())?
        .map_err(|e| format!("can't run gio: {e}"))?;
        if out.status.success() { Ok(()) } else { Err(String::from_utf8_lossy(&out.stderr).trim().to_string()) }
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
        vec![
            launch,
            Capability::available("apps.icons", 1, &[]).with_status(
                CapStatus::Unsupported,
                "App icons need the agent's file transfer, which isn't built yet.",
            ),
        ]
    }

    fn methods(&self) -> &'static [MethodSpec] {
        METHODS
    }

    async fn call(&self, _ctx: &CallCtx, method: &str, params: Value) -> Result<Value, RpcError> {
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
                Self::id_of(&params)?;
                Err(RpcError::unsupported(
                    "apps.icons",
                    "App icons need the agent's file transfer, which isn't built yet.",
                ))
            }
            _ => Err(RpcError::method_not_found()),
        }
    }
}
