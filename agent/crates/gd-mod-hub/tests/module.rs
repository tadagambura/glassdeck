#![allow(clippy::unwrap_used)]

//! The hub's dashboards document: compare-and-set, limits, persistence, and off by default.

use gd_core::*;
use gd_mod_hub::{HubModule, SCHEMAS, schema_id};
use serde_json::{Value, json};

fn store() -> SchemaStore {
    let mut s = SchemaStore::new();
    s.add_bundle(&serde_json::from_str(SCHEMAS).unwrap()).unwrap();
    s
}

fn deck(id: &str) -> CallCtx {
    CallCtx { device: DeviceId(id.into()), ..CallCtx::for_test() }
}

fn host() -> Host {
    Host::without_buses(
        HostFacts {
            os: "linux".into(),
            os_version: None,
            hostname: "n95".into(),
            desktop: DesktopFacts { kind: "none".into(), version: None, server: "none".into() },
        },
        Value::Null,
    )
}

fn boards(name: &str) -> Value {
    json!([{ "id": "b1", "name": name, "widgets": [{ "id": "w2", "type": "cpu", "x": 0, "y": 0, "w": 2, "h": 1 }] }])
}

#[tokio::test]
async fn empty_then_saved_then_bumped() {
    let dir = tempfile::tempdir().unwrap();
    let m = HubModule::new(dir.path().join("hub"), true);
    let s = store();
    let v = m.call(&deck("a"), "boards_get", json!({})).await.unwrap();
    s.check(&schema_id("BoardsDoc"), &v).unwrap();
    assert_eq!(v["rev"], 0);

    let r = m.call(&deck("a"), "boards_put", json!({ "base_rev": 0, "boards": boards("One") })).await.unwrap();
    s.check(&schema_id("BoardsPutResult"), &r).unwrap();
    assert_eq!((r["saved"].as_bool(), r["doc"]["rev"].as_u64()), (Some(true), Some(1)));
    assert_eq!(r["doc"]["updated_by"], "a");
    assert!(r["doc"]["updated_at"].as_str().unwrap().ends_with('Z'));

    let r = m.call(&deck("a"), "boards_put", json!({ "base_rev": 1, "boards": boards("Two") })).await.unwrap();
    assert_eq!(r["doc"]["rev"], 2);
    assert_eq!(m.call(&deck("b"), "boards_get", json!({})).await.unwrap()["boards"][0]["name"], "Two");
}

#[tokio::test]
async fn a_stale_base_rev_saves_nothing_and_returns_the_hubs_copy() {
    let dir = tempfile::tempdir().unwrap();
    let m = HubModule::new(dir.path().join("hub"), true);
    m.call(&deck("a"), "boards_put", json!({ "base_rev": 0, "boards": boards("From A") })).await.unwrap();
    let r = m.call(&deck("b"), "boards_put", json!({ "base_rev": 0, "boards": boards("From B") })).await.unwrap();
    store().check(&schema_id("BoardsPutResult"), &r).unwrap();
    assert_eq!(r["saved"], false);
    assert_eq!(r["doc"]["rev"], 1);
    assert_eq!(r["doc"]["boards"][0]["name"], "From A");
    assert_eq!(m.call(&deck("b"), "boards_get", json!({})).await.unwrap()["boards"][0]["name"], "From A");
    let r = m.call(&deck("b"), "boards_put", json!({ "base_rev": 5, "boards": boards("Ahead") })).await.unwrap();
    assert_eq!(r["saved"], false, "a rev from the future is stale too");
}

#[tokio::test]
async fn survives_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let m = HubModule::new(dir.path().join("hub"), true);
    m.call(&deck("a"), "boards_put", json!({ "base_rev": 0, "boards": boards("Kept") })).await.unwrap();
    drop(m);
    let m = HubModule::new(dir.path().join("hub"), true);
    let v = m.call(&deck("a"), "boards_get", json!({})).await.unwrap();
    assert_eq!((v["rev"].as_u64(), v["boards"][0]["name"].as_str()), (Some(1), Some("Kept")));
    assert!(!dir.path().join("hub/.boards.json.tmp").exists(), "no temp file left behind");
}

#[tokio::test]
async fn too_big_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let m = HubModule::new(dir.path().join("hub"), true);
    let huge = json!([{ "id": "b1", "name": "x".repeat(300 * 1024), "widgets": [] }]);
    let e = m.call(&deck("a"), "boards_put", json!({ "base_rev": 0, "boards": huge })).await.unwrap_err();
    assert_eq!(e.code, error::INVALID_PARAMS);
}

#[tokio::test]
async fn the_schema_holds_the_limits() {
    let s = store();
    let bad = [
        json!({ "base_rev": 0, "boards": [{ "id": "b1", "name": "x", "widgets": [{ "id": "w", "type": "cpu", "x": 6, "y": 0, "w": 1, "h": 1 }] }] }),
        json!({ "base_rev": 0, "boards": [{ "id": "b1", "name": "", "widgets": [] }] }),
        json!({ "base_rev": -1, "boards": [] }),
        json!({ "base_rev": 0, "boards": (0..33).map(|i| json!({ "id": format!("b{i}"), "name": "x", "widgets": [] })).collect::<Vec<_>>() }),
    ];
    for p in bad {
        assert!(s.check(&schema_id("BoardsPutParams"), &p).is_err(), "{p}");
    }
}

#[tokio::test]
async fn off_by_default() {
    let dir = tempfile::tempdir().unwrap();
    let m = gd_mod_hub::module(dir.path().to_path_buf(), None);
    let caps = m.probe(&host()).await;
    assert_eq!((caps[0].id.as_str(), caps[0].status), ("hub.boards", CapStatus::Unsupported));
    let e = m.call(&deck("a"), "boards_get", json!({})).await.unwrap_err();
    assert_eq!(e.code, error::UNSUPPORTED);
    assert!(!dir.path().join("hub").exists(), "nothing is written while off");

    let m = gd_mod_hub::module(dir.path().to_path_buf(), Some(&json!({ "enabled": true })));
    assert_eq!(m.probe(&host()).await[0].status, CapStatus::Available);
}

#[tokio::test]
async fn registers_with_the_router() {
    let dir = tempfile::tempdir().unwrap();
    let mut r = Router::new(store(), AuditLog::new(dir.path().join("audit.jsonl")));
    r.register(gd_mod_hub::module(dir.path().to_path_buf(), None)).unwrap();
    // decks read and sync with hub.sync; only reporting agents get hub.report
    assert!(r.methods().iter().all(|m| if m.method == "hub.report" {
        m.scope == "hub.report"
    } else {
        m.scope == "hub.sync"
    }));
}
