//! GlassDeck `process` module: process list and end (procfs, signals).
//!
//! Phase 1, in progress: the schemas are settled (`protocol/v1/process.schema.json`,
//! written by `protocol/v1/gen_modules.py`); the `Module` impl comes next.

/// This module's schema bundle, for `SchemaStore::add_bundle`.
pub const SCHEMAS: &str = include_str!("../../../../protocol/v1/process.schema.json");

/// Schema `$id` for one of this module's types, e.g. `schema_id("ListResult")`.
pub fn schema_id(name: &str) -> String {
    format!("urn:glassdeck:v1:process:{name}")
}
