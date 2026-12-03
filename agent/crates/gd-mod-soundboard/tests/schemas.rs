#![allow(clippy::unwrap_used)]

//! The schema bundle loads into gd-core's SchemaStore, and the examples in
//! protocol/v1/examples pass gd-core's own validator (not just Python's).

use gd_core::SchemaStore;
use gd_mod_soundboard::{SCHEMAS, schema_id};
use serde_json::Value;

#[test]
fn bundle_loads_and_examples_validate() {
    let doc: Value = serde_json::from_str(SCHEMAS).unwrap();
    let mut store = SchemaStore::new();
    let ids = store.add_bundle(&doc).unwrap();
    assert!(!ids.is_empty());
    assert!(ids.iter().all(|id| id.starts_with("urn:glassdeck:v1:soundboard:")));

    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../protocol/v1/examples");
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let stem = path.file_stem().unwrap().to_str().unwrap().to_string();
        let Some(typ) = stem.strip_prefix("soundboard.") else { continue };
        let value: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        store.check(&schema_id(typ), &value).unwrap_or_else(|e| panic!("{stem}: {e:?}"));
    }
}
