#![allow(clippy::unwrap_used)]

//! The apps module on fixture XDG dirs: a user dir that overrides a system app,
//! hidden and other-desktop entries, a vendor subfolder, and a fake launcher.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use gd_core::*;
use gd_mod_apps::{AppsModule, Launcher, SCHEMAS, Sources, desktop, schema_id};
use serde_json::{Value, json};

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
            icon_theme: Some("Mytheme".into()),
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
    CallCtx::for_test()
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
    assert_eq!(
        ids,
        vec!["org.gnome.Nautilus.desktop", "firefox_firefox.desktop", "gone-icon.desktop", "vendor-tool.desktop"],
        "by name"
    );

    let files = &v["apps"][0];
    assert_eq!(files["name"], "Files (mine)", "the user's copy hides the system one");
    assert_eq!(files["categories"], json!(["Utility"]));
    assert_eq!(files["running"], true, "a process in app-gnome-org.gnome.Nautilus-*.scope");

    let ff = &v["apps"][1];
    assert_eq!(ff["name"], "Firefox", "unlocalized name, not an action's");
    assert_eq!(ff["running"], true, "snap.firefox.firefox-<uuid>.scope");
    assert_eq!(v["apps"][3]["running"], false);
}

/// Archie, 2026-12-08: `applications/applications` linked to its own folder,
/// and My Apps showed Canva 16 times.
#[cfg(unix)]
#[test]
fn a_link_back_to_the_folder_lists_nothing_twice() {
    use std::os::unix::fs::symlink;
    let tmp = std::env::temp_dir().join(format!("gd-apps-loop-{}", std::process::id()));
    let (apps, other) = (tmp.join("share/applications"), tmp.join("other"));
    std::fs::create_dir_all(apps.join("vendor")).unwrap();
    std::fs::create_dir_all(&other).unwrap();
    let app = |name: &str| format!("[Desktop Entry]\nType=Application\nName={name}\nExec=true\n");
    std::fs::write(apps.join("canva.desktop"), app("Canva")).unwrap();
    std::fs::write(apps.join("vendor/tool.desktop"), app("Tool")).unwrap();
    std::fs::write(other.join("linked.desktop"), app("Linked")).unwrap();
    symlink(&apps, apps.join("applications")).unwrap();
    symlink(&apps, apps.join("vendor/up")).unwrap();
    symlink(&other, apps.join("other")).unwrap();
    let ids: Vec<String> = desktop::scan(&[tmp.join("share")], &[]).into_iter().map(|e| e.id).collect();
    std::fs::remove_dir_all(&tmp).unwrap();
    assert_eq!(ids, ["canva.desktop", "other-linked.desktop", "vendor-tool.desktop"], "other links still count");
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

/// Asks for an icon and fetches it the way the agent's blob endpoint does.
async fn icon(m: &AppsModule, id: &str, size: u32) -> Result<(String, Vec<u8>), RpcError> {
    let blobs = Arc::new(gd_core::blob::MemoryBlobs::new());
    let c = CallCtx::for_test_with_blobs(blobs.clone());
    let v = m.call(&c, "icon_token", json!({"id": id, "size": size})).await?;
    store().check(&schema_id("IconTokenResult"), &v).unwrap();
    let token = v["path"].as_str().unwrap().strip_prefix(gd_core::blob::PATH_PREFIX).unwrap();
    match blobs.take(token, &c.device).unwrap() {
        gd_core::blob::Pending::Offer { mime, data } => Ok((mime, data)),
        _ => panic!("expected a download"),
    }
}

#[tokio::test]
async fn icons_come_from_the_theme_chain() {
    let m = module(Arc::new(Fake::default()));
    let caps = m.probe(&host()).await;
    assert_eq!(caps.iter().find(|c| c.id == "apps.icons").unwrap().status, CapStatus::Available);

    // the desktop's theme first
    assert_eq!(
        icon(&m, "org.gnome.Nautilus.desktop", 48).await.unwrap(),
        ("image/png".into(), b"\x89PNG theme-48".to_vec())
    );
    // then hicolor: the smallest PNG at least as big as asked, else the SVG
    assert_eq!(icon(&m, "vendor-tool.desktop", 32).await.unwrap().1, b"\x89PNG hicolor-48".to_vec());
    assert_eq!(icon(&m, "vendor-tool.desktop", 200).await.unwrap().1, b"\x89PNG hicolor-256".to_vec());
    assert_eq!(icon(&m, "vendor-tool.desktop", 512).await.unwrap(), ("image/svg+xml".into(), b"<svg/>".to_vec()));
    // an absolute Icon= that isn't there (e.g. a removed snap)
    assert_eq!(icon(&m, "gone-icon.desktop", 128).await.unwrap_err().code, error::NOT_FOUND);
    // no blob store: unsupported
    let e = m.call(&ctx(), "icon_token", json!({"id": "vendor-tool.desktop"})).await.unwrap_err();
    assert_eq!(e.code, error::UNSUPPORTED);
}

#[test]
fn theme_chain_follows_inherits() {
    let dirs = vec![fixtures().join("system")];
    assert_eq!(desktop::theme_chain(&dirs, Some("Mytheme")), vec!["Mytheme", "hicolor"]);
    assert_eq!(desktop::theme_chain(&dirs, None), vec!["hicolor"]);
    assert_eq!(desktop::theme_chain(&dirs, Some("../etc")), vec!["hicolor"]);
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
    for id in ["org.gnome.Nautilus.desktop", "firefox_firefox.desktop"] {
        match icon(&m, id, 128).await {
            Ok((mime, data)) => eprintln!("{id}: {mime}, {} bytes", data.len()),
            Err(e) => eprintln!("{id}: {}", e.message),
        }
    }
    let v = m.call(&ctx(), "list", json!({})).await.unwrap();
    store().check(&schema_id("ListResult"), &v).unwrap();
    let apps = v["apps"].as_array().unwrap();
    eprintln!("{} apps, {} running", apps.len(), apps.iter().filter(|a| a["running"] == true).count());
    assert!(!apps.is_empty());
}

/// id, connector, zone, fx, fy
type Arranged = (u32, String, String, f64, f64);

#[derive(Default)]
struct FakePlacer {
    asked: Mutex<Vec<(String, String)>>,
    moved: Mutex<Vec<(u32, String, f64, f64)>>,
    arranged: Mutex<Vec<Arranged>>,
    acted: Mutex<Vec<(u32, String)>>,
}

#[async_trait]
impl gd_mod_apps::Placer for FakePlacer {
    async fn ready(&self) -> bool {
        true
    }
    async fn place_next(&self, app: &str, conn: &str) -> Result<bool, String> {
        self.asked.lock().unwrap().push((app.into(), conn.into()));
        Ok(conn == "HDMI-1")
    }
    async fn list_windows(&self) -> Result<Value, String> {
        Ok(json!([{"id": 7, "title": "Notes", "app_id": "org.gnome.TextEditor.desktop", "app_name": "Text Editor",
            "connector": "DP-1", "x": 10, "y": 20, "width": 800, "height": 600, "minimized": false, "maximized": false, "focused": true}]))
    }
    async fn move_window(&self, id: u32, conn: &str, fx: f64, fy: f64) -> Result<bool, String> {
        self.moved.lock().unwrap().push((id, conn.into(), fx, fy));
        Ok(id == 7 && conn == "HDMI-1")
    }
    async fn arrange_window(&self, id: u32, conn: &str, zone: &str, fx: f64, fy: f64) -> Result<bool, String> {
        self.arranged.lock().unwrap().push((id, conn.into(), zone.into(), fx, fy));
        Ok(id == 7)
    }
    async fn window_action(&self, id: u32, action: &str) -> Result<bool, String> {
        self.acted.lock().unwrap().push((id, action.into()));
        Ok(id == 7)
    }
}

#[tokio::test]
async fn snaps_focuses_minimizes_and_closes_windows() {
    let p = Arc::new(FakePlacer::default());
    let m = module(Arc::new(Fake::default())).with_placer(p.clone());
    let params = json!({"id": 7, "monitor": "DP-1", "zone": "left"});
    store().check(&schema_id("ArrangeWindowParams"), &params).unwrap();
    m.call(&ctx(), "arrange_window", params).await.unwrap();
    assert_eq!(p.arranged.lock().unwrap()[0], (7, "DP-1".into(), "left".into(), 0.5, 0.5));
    m.call(&ctx(), "arrange_window", json!({"id": 7, "monitor": "DP-1", "zone": "move", "fx": 0.2, "fy": 3.0}))
        .await
        .unwrap();
    assert_eq!(p.arranged.lock().unwrap()[1].3, 0.2);
    assert_eq!(p.arranged.lock().unwrap()[1].4, 1.0);
    let e =
        m.call(&ctx(), "arrange_window", json!({"id": 7, "monitor": "DP-1", "zone": "sideways"})).await.unwrap_err();
    assert_eq!(e.code, error::INVALID_PARAMS);
    assert!(
        store()
            .check(&schema_id("ArrangeWindowParams"), &json!({"id": 7, "monitor": "DP-1", "zone": "sideways"}))
            .is_err()
    );
    let e = m.call(&ctx(), "arrange_window", json!({"id": 8, "monitor": "DP-1", "zone": "full"})).await.unwrap_err();
    assert_eq!(e.code, error::NOT_FOUND);

    for a in ["focus", "minimize"] {
        let params = json!({"id": 7, "action": a});
        store().check(&schema_id("WindowActionParams"), &params).unwrap();
        m.call(&ctx(), "window_action", params).await.unwrap();
    }
    // close is its own (audited) method, never a window_action
    let e = m.call(&ctx(), "window_action", json!({"id": 7, "action": "close"})).await.unwrap_err();
    assert_eq!(e.code, error::INVALID_PARAMS);
    store().check(&schema_id("CloseWindowParams"), &json!({"id": 7})).unwrap();
    m.call(&ctx(), "close_window", json!({"id": 7})).await.unwrap();
    assert_eq!(*p.acted.lock().unwrap(), vec![(7, "focus".into()), (7, "minimize".into()), (7, "close".into())]);
    let close = m.methods().iter().find(|s| s.name == "close_window").unwrap();
    assert_eq!(close.risk, gd_core::Risk::Consequential);
}

#[tokio::test]
async fn lists_and_moves_open_windows() {
    let p = Arc::new(FakePlacer::default());
    let m = module(Arc::new(Fake::default())).with_placer(p.clone());
    let caps = m.probe(&host()).await;
    assert!(caps.iter().any(|c| c.id == "apps.windows" && c.status == CapStatus::Available));
    let v = m.call(&ctx(), "windows", json!({})).await.unwrap();
    store().check(&schema_id("WindowsResult"), &v).unwrap();
    assert_eq!(v["windows"][0]["title"], "Notes");
    let params = json!({"id": 7, "monitor": "HDMI-1", "fx": 0.5, "fy": 0.25});
    store().check(&schema_id("MoveWindowParams"), &params).unwrap();
    m.call(&ctx(), "move_window", params).await.unwrap();
    assert_eq!(p.moved.lock().unwrap()[0], (7, "HDMI-1".into(), 0.5, 0.25));
    // gone window: not found; no params: invalid; fx out of range is clamped
    let e = m.call(&ctx(), "move_window", json!({"id": 8, "monitor": "HDMI-1"})).await.unwrap_err();
    assert_eq!(e.code, error::NOT_FOUND);
    assert_eq!(p.moved.lock().unwrap()[1].2, -1.0);
    let e = m.call(&ctx(), "move_window", json!({"monitor": "HDMI-1"})).await.unwrap_err();
    assert_eq!(e.code, error::INVALID_PARAMS);
    m.call(&ctx(), "move_window", json!({"id": 7, "monitor": "HDMI-1", "fx": 9.0})).await.unwrap();
    assert_eq!(p.moved.lock().unwrap()[2].2, 1.0);
}

#[tokio::test]
async fn without_the_extension_windows_are_unsupported() {
    let m = module(Arc::new(Fake::default()));
    let caps = m.probe(&host()).await;
    assert!(caps.iter().any(|c| c.id == "apps.windows" && c.status == CapStatus::Unsupported));
    let e = m.call(&ctx(), "windows", json!({})).await.unwrap_err();
    assert_eq!(e.code, error::UNSUPPORTED);
}

#[tokio::test]
async fn launch_on_a_chosen_screen_arms_the_placer_first() {
    let f = Arc::new(Fake::default());
    let p = Arc::new(FakePlacer::default());
    let m = module(f.clone()).with_placer(p.clone());
    let caps = m.probe(&host()).await;
    assert!(caps.iter().any(|c| c.id == "apps.place" && c.status == CapStatus::Available));
    let params = json!({"id": "org.gnome.Nautilus.desktop", "monitor": "HDMI-1"});
    store().check(&schema_id("LaunchParams"), &params).unwrap();
    m.call(&ctx(), "launch", params).await.unwrap();
    assert_eq!(p.asked.lock().unwrap()[0], ("org.gnome.Nautilus.desktop".into(), "HDMI-1".into()));
    assert_eq!(f.launched.lock().unwrap().len(), 1);
    // a screen that isn't there: nothing opens
    let e = m.call(&ctx(), "launch", json!({"id": "org.gnome.Nautilus.desktop", "monitor": "DP-9"})).await.unwrap_err();
    assert_eq!(e.code, error::INVALID_PARAMS);
    assert_eq!(f.launched.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn without_the_extension_placing_is_unsupported_but_plain_launch_works() {
    let f = Arc::new(Fake::default());
    let m = module(f.clone());
    let caps = m.probe(&host()).await;
    assert!(caps.iter().any(|c| c.id == "apps.place" && c.status == CapStatus::Unsupported));
    let e =
        m.call(&ctx(), "launch", json!({"id": "org.gnome.Nautilus.desktop", "monitor": "HDMI-1"})).await.unwrap_err();
    assert_eq!(e.code, error::UNSUPPORTED);
    m.call(&ctx(), "launch", json!({"id": "org.gnome.Nautilus.desktop"})).await.unwrap();
    assert_eq!(f.launched.lock().unwrap().len(), 1);
}
