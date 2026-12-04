#![allow(clippy::unwrap_used)]

//! The process module on the i7 fixtures, plus `end` on real child processes
//! this test starts itself (never anything else on the machine).

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use futures::StreamExt;
use gd_core::*;
use gd_mod_process::{ProcessModule, SCHEMAS, Sources, proc, schema_id};
use serde_json::{Value, json};

fn fixture() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/i7")
}

fn fixture_module() -> ProcessModule {
    ProcessModule::new(Sources { root: fixture(), own_uid: 1000, own_pid: 999_999 })
}

fn store() -> SchemaStore {
    let mut s = SchemaStore::new();
    s.add_bundle(&serde_json::from_str(SCHEMAS).unwrap()).unwrap();
    s
}

fn ctx() -> CallCtx {
    CallCtx::for_test()
}

fn find<'a>(list: &'a Value, name: &str) -> Option<&'a Value> {
    list["processes"].as_array().unwrap().iter().find(|p| p["name"] == name)
}

#[tokio::test]
async fn list_matches_the_fixture_and_the_schema() {
    let v = fixture_module().call(&ctx(), "list", json!({"sort": "name"})).await.unwrap();
    store().check(&schema_id("ListResult"), &v).unwrap();
    assert_eq!(v["total"], 2, "kthreadd is left out");
    assert!(find(&v, "kthreadd").is_none());

    let init = find(&v, "systemd").unwrap();
    assert_eq!(init["pid"], 1);
    assert_eq!(init["user"], "root");
    assert_eq!(init["protected"], true);
    assert_eq!(init["mem_bytes"], 4279 * 4096);

    let sleep = find(&v, "sleep").unwrap();
    assert_eq!(sleep["user"], "user");
    assert_eq!(sleep["start_ticks"], 36_392_067u64);
    assert_eq!(sleep["protected"], false);
    assert_eq!(sleep["app_id"], "org.gnome.Ptyxis");
    assert_eq!(sleep["threads"], 1);
}

#[tokio::test]
async fn end_refuses_protected_and_stale_targets() {
    let m = fixture_module();
    let e = m.call(&ctx(), "end", json!({"pid": 1, "start_ticks": 13})).await.unwrap_err();
    assert_eq!(e.code, error::FORBIDDEN);
    assert!(e.message.contains("systemd"));
    // right pid, wrong start time: the pid was reused, so nothing is signalled
    let e = m.call(&ctx(), "end", json!({"pid": 1766364, "start_ticks": 1})).await.unwrap_err();
    assert_eq!(e.code, error::NOT_FOUND);
    let e = m.call(&ctx(), "end", json!({"pid": 424242, "start_ticks": 1})).await.unwrap_err();
    assert_eq!(e.code, error::NOT_FOUND);
}

#[test]
fn parsers() {
    let (name, state, ppid, ticks, threads, start) =
        proc::stat("77 (Web Content (x)) S 1 77 77 0 -1 0 0 0 0 0 30 12 0 0 20 0 9 0 5555 0 0").unwrap();
    assert_eq!((name.as_str(), state, ppid, ticks, threads, start), ("Web Content (x)", 'S', 1, 42, 9, 5555));

    let cg = |unit: &str| proc::app_id(&format!("0::/user.slice/user-1000.slice/user@1000.service/app.slice/{unit}"));
    assert_eq!(cg("app-gnome-google\\x2dchrome-12345.scope").as_deref(), Some("google-chrome"));
    assert_eq!(cg("app-gnome-org.gnome.Nautilus-777.scope").as_deref(), Some("org.gnome.Nautilus"));
    assert_eq!(cg("app-com.google.Chrome-99.scope").as_deref(), Some("com.google.Chrome"));
    assert_eq!(cg("app-flatpak-org.mozilla.firefox-1.scope").as_deref(), Some("org.mozilla.firefox"));
    assert_eq!(
        cg("snap.firefox.firefox-4157435d-c2ca-4cd1-bcca-95de063cd347.scope").as_deref(),
        Some("firefox_firefox")
    );
    assert_eq!(cg("app-gnome\\x2dsession\\x2dmanager.slice/gnome-session-manager@ubuntu.service"), None);
    assert_eq!(proc::app_id("0::/init.scope"), None);

    assert_eq!(proc::users("root:x:0:0::/root:/bin/sh\nuser:x:1000:1000::/home/user:/bin/sh\n")[&1000], "user");
    assert_eq!(proc::total_ticks("cpu  1 2 3 4 5 6 7 8 9 10\ncpu0 1 1 1 1\n"), 36);
}

#[tokio::test]
async fn registers_with_the_router() {
    let dir = std::env::temp_dir().join(format!("gd-proc-{}", std::process::id()));
    let mut r = Router::new(store(), AuditLog::new(dir.join("audit.jsonl")));
    r.register(Arc::new(fixture_module())).unwrap();
    assert_eq!(gd_mod_process::module().id(), "process");
}

#[tokio::test]
async fn list_streams_until_cancelled() {
    let m = fixture_module();
    let c = ctx();
    let mut s = m.subscribe(&c, "list", json!({"interval_ms": 1000, "sort": "memory", "limit": 1})).await.unwrap();
    let first = tokio::time::timeout(Duration::from_secs(3), s.next()).await.unwrap().unwrap();
    store().check(&schema_id("ListEvent"), &first).unwrap();
    assert_eq!(first["processes"].as_array().unwrap().len(), 1);
    assert_eq!(first["processes"][0]["name"], "systemd", "biggest resident memory first");
    c.cancel.cancel();
    assert!(tokio::time::timeout(Duration::from_secs(3), s.next()).await.unwrap().is_none());
}

// ---- real processes: children this test spawns, nothing else ----

#[cfg(unix)]
fn live() -> ProcessModule {
    ProcessModule::default()
}

#[cfg(unix)]
async fn row_for(m: &ProcessModule, pid: u32) -> Value {
    let v = m.call(&ctx(), "list", json!({"sort": "name", "limit": 500})).await.unwrap();
    store().check(&schema_id("ListResult"), &v).unwrap();
    v["processes"].as_array().unwrap().iter().find(|p| p["pid"] == pid).cloned().unwrap()
}

#[cfg(unix)] // real /proc and signals
#[tokio::test]
async fn end_terminates_a_child() {
    let mut child = std::process::Command::new("sleep").arg("30").spawn().unwrap();
    let m = live();
    let row = row_for(&m, child.id()).await;
    assert_eq!(row["protected"], false);
    let v = m.call(&ctx(), "end", json!({"pid": child.id(), "start_ticks": row["start_ticks"]})).await.unwrap();
    store().check(&schema_id("EndResult"), &v).unwrap();
    assert_eq!(v["how"], "terminated");
    assert!(!child.wait().unwrap().success());
}

#[cfg(unix)] // real /proc and signals
#[tokio::test]
async fn end_kills_a_child_that_ignores_term() {
    // a shell that traps TERM, so only SIGKILL ends it
    let mut child =
        std::process::Command::new("sh").args(["-c", "trap '' TERM; while :; do sleep 0.1; done"]).spawn().unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;
    let m = live();
    let row = row_for(&m, child.id()).await;
    let v = m.call(&ctx(), "end", json!({"pid": child.id(), "start_ticks": row["start_ticks"]})).await.unwrap();
    assert_eq!(v["how"], "killed");
    let _ = child.wait();
}

#[cfg(unix)] // real /proc and signals
#[tokio::test]
async fn live_list_protects_the_agent_and_init() {
    let m = live();
    let me = row_for(&m, std::process::id()).await;
    assert_eq!(me["protected"], true, "the agent never ends itself");
    let v = m.call(&ctx(), "list", json!({"limit": 500, "sort": "name"})).await.unwrap();
    if let Some(init) = v["processes"].as_array().unwrap().iter().find(|p| p["pid"] == 1) {
        assert_eq!(init["protected"], true);
    }
}

/// The sysinfo backend (Windows) on this machine: same shapes; ending a child works.
#[cfg(unix)]
#[tokio::test]
async fn portable_backend_lists_and_ends() {
    let m = gd_mod_process::portable::PortableProcess::default();
    let v = m.call(&ctx(), "list", serde_json::json!({"sort": "memory", "limit": 20})).await.unwrap();
    store().check(&schema_id("ListResult"), &v).unwrap();
    assert!(v["total"].as_u64().unwrap() > 1);
    let mut child = std::process::Command::new("sleep").arg("30").spawn().unwrap();
    let pid = child.id();
    let start = gd_mod_process::portable::start_ticks(pid).unwrap();
    let e = m.call(&ctx(), "end", serde_json::json!({"pid": pid, "start_ticks": start + 1})).await.unwrap_err();
    assert_eq!(e.code, gd_core::error::NOT_FOUND, "a different start time is a different process");
    let r = m.call(&ctx(), "end", serde_json::json!({"pid": pid, "start_ticks": start})).await.unwrap();
    store().check(&schema_id("EndResult"), &r).unwrap();
    let _ = child.wait();
    assert_eq!(r["how"], "terminated");
    let e = m.call(&ctx(), "end", serde_json::json!({"pid": pid, "start_ticks": start})).await.unwrap_err();
    assert_eq!(e.code, gd_core::error::NOT_FOUND);
}
