#![allow(clippy::unwrap_used)]

//! The apps module on fixture XDG dirs: a user dir that overrides a system app,
//! hidden and other-desktop entries, a vendor subfolder, and a fake launcher.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use gd_core::*;
use gd_mod_apps::{AppsModule, Launcher, SCHEMAS, Sources, desktop, schema_id};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

#[derive(Default)]
struct Fake {
    launched: Mutex<Vec<PathBuf>>,
    fail: bool,
}

#[async_trait]
impl Launcher for Fake {
    async fn launch(&self, p: &Path) -> Result<(), String> {
        if self.fail {
            return Err("Failed to execute child process".into());
        }
        self.launched.lock().unwrap().push(p.to_path_buf());
        Ok(())
    }
}

fn module(fake: Arc<Fake>) -> AppsModule {
    AppsModule::new(
        Sources {
            data_dirs: vec![fixtures().join("home"), fixtures().join("system")],
            desktops: vec!["ubuntu".into(), "GNOME".into()],
            proc_dir: fixtures().join("proc"),
        },
        fake,
    )
}

fn store() -> SchemaStore {
    let mut s = SchemaStore::new();
    s.add_bundle(&serde_json::from_str(SCHEMAS).unwrap()).unwrap();
    s
}

fn ctx() -> CallCtx {
    CallCtx { device: DeviceId("test".into()), session: SessionId(1), cancel: CancellationToken::new() }
}

fn host() -> Host {
    Host::without_buses(
        HostFacts {
            os: "linux".into(),
            os_version: None,
            hostname: "host".into(),
            desktop: DesktopFacts { kind: "gnome".into(), version: None, server: "wayland".into() },
        },
        Value::Null,
    )
}

#[tokio::test]
async fn list_follows_the_xdg_rules() {
    let m = module(Arc::new(Fake::default()));
    let v = m.call(&ctx(), "list", json!({})).await.unwrap();
    store().check(&schema_id("ListResult"), &v).unwrap();
    let ids: Vec<&str> = v["apps"].as_array().unwrap().iter().map(|a| a["id"].as_str().unwrap()).collect();
    assert_eq!(ids, vec!["org.gnome.Nautilus.desktop", "firefox_firefox.desktop", "vendor-tool.desktop"], "by name");

    let files = &v["apps"][0];
    assert_eq!(files["name"], "Files (mine)", "the user's copy hides the system one");
    assert_eq!(files["categories"], json!(["Utility"]));
    assert_eq!(files["running"], true, "a process in app-gnome-org.gnome.Nautilus-*.scope");

    let ff = &v["apps"][1];
    assert_eq!(ff["name"], "Firefox", "unlocalized name, not an action's");
    assert_eq!(ff["running"], true, "snap.firefox.firefox-<uuid>.scope");
    assert_eq!(v["apps"][2]["running"], false);
}

#[tokio::test]
async fn launch_uses_the_listed_file_only() {
    let f = Arc::new(Fake::default());
    let m = module(f.clone());
    let v = m.call(&ctx(), "launch", json!({"id": "org.gnome.Nautilus.desktop"})).await.unwrap();
    store().check(&schema_id("Ok"), &v).unwrap();
    assert_eq!(f.launched.lock().unwrap()[0], fixtures().join("home/applications/org.gnome.Nautilus.desktop"));

    for id in ["hidden-helper.desktop", "kde-only.desktop", "a-link.desktop", "nope.desktop"] {
        assert_eq!(m.call(&ctx(), "launch", json!({"id": id})).await.unwrap_err().code, error::NOT_FOUND, "{id}");
    }
    for id in ["../x.desktop", "x", "a/b.desktop"] {
        assert_eq!(m.call(&ctx(), "launch", json!({"id": id})).await.unwrap_err().code, error::INVALID_PARAMS, "{id}");
    }
    assert_eq!(f.launched.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn launch_failure_names_the_app() {
    let m = module(Arc::new(Fake { fail: true, ..Fake::default() }));
    let e = m.call(&ctx(), "launch", json!({"id": "firefox_firefox.desktop"})).await.unwrap_err();
    assert_eq!(e.code, error::BACKEND);
    assert!(e.message.starts_with("Firefox didn't start"), "{}", e.message);
}

#[tokio::test]
async fn icons_wait_for_the_blob_store() {
    let m = module(Arc::new(Fake::default()));
    let caps = m.probe(&host()).await;
    assert_eq!(caps.iter().find(|c| c.id == "apps.launch").unwrap().status, CapStatus::Available);
    assert_eq!(caps.iter().find(|c| c.id == "apps.icons").unwrap().status, CapStatus::Unsupported);
    let e = m.call(&ctx(), "icon_token", json!({"id": "firefox_firefox.desktop"})).await.unwrap_err();
    assert_eq!(e.code, error::UNSUPPORTED);
}

#[tokio::test]
async fn registers_with_the_router() {
    let dir = std::env::temp_dir().join(format!("gd-apps-{}", std::process::id()));
    let mut r = Router::new(store(), AuditLog::new(dir.join("audit.jsonl")));
    r.register(gd_mod_apps::module()).unwrap();
}

#[test]
fn ids() {
    assert!(desktop::valid_id("org.gnome.Nautilus.desktop"));
    assert!(!desktop::valid_id(".desktop"));
    assert!(!desktop::valid_id("a b.desktop"));
    let kde = desktop::parse(
        "k.desktop",
        Path::new("/k"),
        "[Desktop Entry]\nType=Application\nName=K\nNotShowIn=GNOME;\n",
        &["GNOME".into()],
    );
    assert!(kde.is_none());
}

/// Lists the i7's real apps. Read-only: nothing is launched.
#[tokio::test]
#[ignore]
async fn live_list() {
    let m = AppsModule::new(Sources::from_env(), Arc::new(Fake::default()));
    let v = m.call(&ctx(), "list", json!({})).await.unwrap();
    store().check(&schema_id("ListResult"), &v).unwrap();
    let apps = v["apps"].as_array().unwrap();
    eprintln!("{} apps, {} running", apps.len(), apps.iter().filter(|a| a["running"] == true).count());
    assert!(!apps.is_empty());
}
