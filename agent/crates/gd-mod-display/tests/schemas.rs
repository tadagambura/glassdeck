#![allow(clippy::unwrap_used)]

use gd_core::SchemaStore;
use serde_json::json;

#[test]
fn bundle_loads_and_checks_params() {
    let mut s = SchemaStore::new();
    s.add_bundle(&serde_json::from_str(gd_mod_display::SCHEMAS).unwrap()).unwrap();
    let id = gd_mod_display::schema_id("StartParams");
    assert!(s.check(&id, &json!({ "width": 1920, "height": 1200, "scale": 1.5, "codecs": ["avc1.640033"] })).is_ok());
    assert!(s.check(&id, &json!({ "width": 100, "height": 1200 })).is_err(), "too small");
    assert!(s.check(&id, &json!({ "width": 1920 })).is_err(), "height required");
    assert!(s.check(&id, &json!({ "width": 1920, "height": 1080, "cmd": "x" })).is_err(), "no extra fields");
}

fn store() -> SchemaStore {
    let mut s = SchemaStore::new();
    s.add_bundle(&serde_json::from_str(gd_mod_display::SCHEMAS).unwrap()).unwrap();
    s
}

#[test]
fn arrange_params_are_bounded() {
    let s = store();
    let id = gd_mod_display::schema_id("ArrangeParams");
    let one = |l: serde_json::Value| s.check(&id, &json!({ "logical": [l] }));
    let m = json!([{ "connector": "DP-1", "mode": "1920x1080@60.000" }]);
    assert!(one(json!({ "x": 0, "y": 0, "scale": 1.0, "primary": true, "monitors": m })).is_ok());
    assert!(one(json!({ "x": 0, "y": 0, "scale": 1.0, "transform": 8, "monitors": m })).is_err(), "transform 0..7");
    assert!(one(json!({ "x": 0, "y": 0, "scale": 0, "monitors": m })).is_err(), "scale > 0");
    assert!(one(json!({ "x": 0, "y": 0, "scale": 1.0, "monitors": [] })).is_err(), "a monitor each");
    assert!(s.check(&id, &json!({ "logical": [] })).is_err(), "at least one");
}

/// Reads this PC's real monitors through GNOME (read only, changes nothing):
/// cargo test -p gd-mod-display --test schemas -- --ignored
#[cfg(unix)]
#[tokio::test]
#[ignore = "needs a GNOME session"]
async fn live_monitors_match_the_schema() {
    use gd_mod_display::layout;
    let bus = zbus::Connection::session().await.unwrap();
    let dc = layout::DisplayConfig::new(&bus).await.unwrap();
    let st = dc.state().await.unwrap();
    let mut v = layout::describe(&st, dc.can_change().await);
    v["pending"] = json!(false);
    store().check(&gd_mod_display::schema_id("MonitorsResult"), &v).unwrap();
    for m in v["monitors"].as_array().unwrap() {
        let cur = m["modes"].as_array().unwrap().iter().find(|x| x["current"] == true);
        println!(
            "{} {} virtual={} current={}",
            m["connector"],
            m["name"],
            m["virtual"],
            cur.map(|c| c["id"].to_string()).unwrap_or_default()
        );
    }
    println!("logical: {}", v["logical"]);
    assert!(!layout::current_layout(&st).is_empty());
}
