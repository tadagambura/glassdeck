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
