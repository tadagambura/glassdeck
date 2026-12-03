//! GlassDeck `soundboard` module: pads that play on the host.
//!
//! Phase 1, in progress: the schemas are settled (`protocol/v1/soundboard.schema.json`,
//! written by `protocol/v1/gen_modules.py`); the `Module` impl comes next.

/// This module's schema bundle, for `SchemaStore::add_bundle`.
pub const SCHEMAS: &str = include_str!("../../../../protocol/v1/soundboard.schema.json");

/// Schema `$id` for one of this module's types, e.g. `schema_id("ListResult")`.
pub fn schema_id(name: &str) -> String {
    format!("urn:glassdeck:v1:soundboard:{name}")
}
