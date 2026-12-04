#![allow(clippy::unwrap_used)]

//! The hub's history: change events and the map at time T, samples with
//! minute rollups and gaps, retention, and the methods over them.

use std::collections::BTreeMap;

use gd_core::*;
use gd_mod_hub::store::{RAW_KEEP_MS, ROLLUP_KEEP_MS, Store, snapshot_items};
use gd_mod_hub::{HubModule, SCHEMAS, schema_id, telemetry_metrics};
use serde_json::{Value, json};

const T0: i64 = 1_779_999_960_000; // a fixed time, minute-aligned
const MIN: i64 = 60_000;

fn schemas() -> SchemaStore {
    let mut s = SchemaStore::new();
    s.add_bundle(&serde_json::from_str(SCHEMAS).unwrap()).unwrap();
    s
}

fn set(items: &[(&str, Value)]) -> BTreeMap<String, Value> {
    items.iter().map(|(k, v)| (k.to_string(), v.clone())).collect()
}

#[test]
fn only_changes_are_events_and_the_past_can_be_rebuilt() {
    let db = Store::memory().unwrap();
    let a = json!({ "mac": "02:00:00:00:00:01", "dev": "eno1" });
    let b = json!({ "mac": "02:00:00:00:00:02", "dev": "eno1" });
    assert_eq!(
        db.record_set(T0, "i7", "neighbour", &set(&[("192.168.1.10", a.clone()), ("192.168.1.11", b.clone())]))
            .unwrap(),
        2
    );
    assert_eq!(
        db.record_set(T0 + MIN, "i7", "neighbour", &set(&[("192.168.1.10", a.clone()), ("192.168.1.11", b.clone())]))
            .unwrap(),
        0,
        "nothing changed"
    );
    // .11 leaves, .10 changes MAC
    let a2 = json!({ "mac": "02:00:00:00:00:99", "dev": "eno1" });
    assert_eq!(db.record_set(T0 + 2 * MIN, "i7", "neighbour", &set(&[("192.168.1.10", a2.clone())])).unwrap(), 2);
    // .11 comes back
    assert_eq!(
        db.record_set(
            T0 + 3 * MIN,
            "i7",
            "neighbour",
            &set(&[("192.168.1.10", a2.clone()), ("192.168.1.11", b.clone())])
        )
        .unwrap(),
        1
    );

    let keys = |t| db.at(t, None).unwrap().into_iter().map(|i| (i.key, i.data)).collect::<Vec<_>>();
    assert!(keys(T0 - 1).is_empty(), "before anything was seen");
    assert_eq!(keys(T0 + MIN), vec![("192.168.1.10".into(), a.clone()), ("192.168.1.11".into(), b.clone())]);
    assert_eq!(keys(T0 + 2 * MIN), vec![("192.168.1.10".into(), a2.clone())], "gone at 2 min");
    assert_eq!(keys(T0 + 3 * MIN).len(), 2, "back at 3 min");
    let since = db.at(i64::MAX, None).unwrap().into_iter().find(|i| i.key == "192.168.1.10").unwrap().since;
    assert_eq!(since, T0 + 2 * MIN, "since = its last change");

    let ev = db.events(0, i64::MAX, Some("i7"), 100).unwrap();
    assert_eq!(ev.len(), 5);
    assert_eq!(ev[3]["data"], Value::Null, "a leave is an event with no data");
    assert!(db.at(i64::MAX, Some("n95")).unwrap().is_empty(), "per host");
}

#[test]
fn samples_roll_up_by_minute_with_gaps() {
    let db = Store::memory().unwrap();
    for (dt, v) in [(0, 10.0), (20_000, 20.0), (40_000, 30.0), (3 * MIN, 50.0)] {
        db.sample(T0 + dt, "i7", "cpu.util_pct", v).unwrap();
    }
    assert!(db.sample(T0, "i7", "cpu.util_pct", f64::NAN).is_err());
    let now = T0 + 4 * MIN;
    let raw = db.history("i7", "cpu.util_pct", T0, now, now).unwrap();
    assert_eq!(raw["resolution"], "raw");
    assert_eq!(raw["points"].as_array().unwrap().len(), 4);

    // a long range: minute averages; minutes 1 and 2 had nothing, so they're absent
    let long = db.history("i7", "cpu.util_pct", T0, T0 + 7 * 3600 * 1000, now).unwrap();
    assert_eq!(long["resolution"], "minute");
    let p = long["points"].as_array().unwrap();
    assert_eq!(p.len(), 2);
    assert_eq!(
        (p[0]["ts"].as_i64(), p[0]["v"].as_f64(), p[0]["min"].as_f64(), p[0]["max"].as_f64()),
        (Some(T0), Some(20.0), Some(10.0), Some(30.0))
    );
    assert_eq!(p[1]["ts"].as_i64(), Some(T0 + 3 * MIN));
    assert_eq!(db.history("n95", "cpu.util_pct", T0, now, now).unwrap()["points"], json!([]));
}

#[test]
fn retention_keeps_48h_raw_30d_rollups_and_all_events() {
    let db = Store::memory().unwrap();
    db.sample(T0, "i7", "cpu.util_pct", 1.0).unwrap();
    db.record(T0, "i7", "peer", "n95", Some(&json!({ "online": true }))).unwrap();
    assert_eq!(db.prune(T0 + RAW_KEEP_MS - 1).unwrap(), (0, 0));
    assert_eq!(db.prune(T0 + RAW_KEEP_MS + 1).unwrap(), (1, 0), "raw goes after 48 h");
    assert_eq!(db.prune(T0 + ROLLUP_KEEP_MS + MIN).unwrap(), (0, 1), "rollups after 30 days");
    assert_eq!(db.at(i64::MAX, None).unwrap().len(), 1, "events stay");
}

#[test]
fn snapshots_become_items_without_volatile_fields() {
    let snap: Value = serde_json::from_str(include_str!("../../../../dev/mock-net.json")).unwrap();
    let items = snapshot_items(&snap);
    assert!(items["interface"].contains_key("eno1"));
    assert!(!items["interface"].contains_key("lo"));
    assert!(items["interface"].keys().all(|k| !k.starts_with("veth")));
    assert!(items["peer"].contains_key("archie-n95"));
    assert!(!items["neighbour"].values().any(|v| v.get("state").is_some()), "reachable/stale flapping isn't a change");
    assert_eq!(items["container"].len(), snap["docker"]["containers"].as_array().unwrap().len());
}

#[test]
fn telemetry_numbers() {
    let t = json!({ "cpu": { "util_pct": 12.5, "temp_c": null }, "memory": { "used_bytes": 4, "total_bytes": 16 }, "gpus": [{ "util_pct": 3 }] });
    assert_eq!(telemetry_metrics(&t), vec![("cpu.util_pct", 12.5), ("memory.used_pct", 25.0), ("gpu.util_pct", 3.0)]);
    assert!(telemetry_metrics(&json!({})).is_empty());
}

#[tokio::test]
async fn methods_answer_from_the_database_and_survive_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let s = schemas();
    let snap: Value = serde_json::from_str(include_str!("../../../../dev/mock-net.json")).unwrap();
    {
        let m = HubModule::new(dir.path().join("hub"), true);
        assert!(m.ingest_snapshot("i7", T0, &snap).unwrap() > 10);
        assert_eq!(m.ingest_snapshot("i7", T0 + MIN, &snap).unwrap(), 0, "same snapshot, no events");
        let mut gone = snap.clone();
        gone["docker"] = Value::Null;
        assert_eq!(
            m.ingest_snapshot("i7", T0 + 2 * MIN, &gone).unwrap(),
            snap["docker"]["containers"].as_array().unwrap().len(),
            "Docker stopped: every container left"
        );
        m.ingest_telemetry("i7", T0, &json!({ "cpu": { "util_pct": 40.0 } })).unwrap();
    }
    let m = HubModule::new(dir.path().join("hub"), true); // a restart
    let ctx = CallCtx::for_test();
    let inv = m.call(&ctx, "inventory", json!({})).await.unwrap();
    s.check(&schema_id("InventoryResult"), &inv).unwrap();
    assert!(inv["items"].as_array().unwrap().iter().all(|i| i["kind"] != "container"));
    let then = m.call(&ctx, "inventory", json!({ "at": T0 + MIN })).await.unwrap();
    s.check(&schema_id("InventoryResult"), &then).unwrap();
    assert!(then["items"].as_array().unwrap().iter().any(|i| i["kind"] == "container"), "the past still has them");
    let ev = m.call(&ctx, "events", json!({ "from": T0 + 2 * MIN })).await.unwrap();
    s.check(&schema_id("EventsResult"), &ev).unwrap();
    assert!(ev["events"].as_array().unwrap().iter().all(|e| e["data"].is_null()));
    let h = m
        .call(&ctx, "history", json!({ "host": "i7", "metric": "cpu.util_pct", "from": T0 - MIN, "to": T0 + MIN }))
        .await
        .unwrap();
    s.check(&schema_id("HistoryResult"), &h).unwrap();
    assert_eq!(h["points"].as_array().unwrap().len(), 1);
    let bad = m
        .call(&ctx, "history", json!({ "host": "i7", "metric": "cpu.util_pct", "from": 5, "to": 1 }))
        .await
        .unwrap_err();
    assert_eq!(bad.code, error::INVALID_PARAMS);
}

#[tokio::test]
async fn off_by_default() {
    let dir = tempfile::tempdir().unwrap();
    let m = HubModule::new(dir.path().join("hub"), false);
    let e = m.call(&CallCtx::for_test(), "inventory", json!({})).await.unwrap_err();
    assert_eq!(e.code, error::UNSUPPORTED);
    assert!(!dir.path().join("hub/hub.db").exists(), "no database while off");
}
