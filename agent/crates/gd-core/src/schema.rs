//! JSON Schemas for method params, results and topics, looked up by `$id`.

use std::collections::HashMap;

use jsonschema::Validator;
use serde_json::Value;

use crate::error::RpcError;

#[derive(Default)]
pub struct SchemaStore {
    validators: HashMap<String, Validator>,
}

impl SchemaStore {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a schema. It must have a string `$id`. Returns that id.
    pub fn add(&mut self, schema: &Value) -> Result<String, String> {
        let id =
            schema.get("$id").and_then(Value::as_str).ok_or_else(|| "schema has no \"$id\"".to_string())?.to_string();
        let v = jsonschema::validator_for(schema).map_err(|e| format!("schema {id} is invalid: {e}"))?;
        if self.validators.insert(id.clone(), v).is_some() {
            return Err(format!("schema {id} is registered twice"));
        }
        Ok(id)
    }

    /// Adds every schema in a JSON document that is either one schema or a
    /// `{"$defs": {...}}` bundle whose entries each carry their own `$id`.
    pub fn add_bundle(&mut self, doc: &Value) -> Result<Vec<String>, String> {
        match doc.get("$defs").and_then(Value::as_object) {
            Some(defs) if doc.get("$id").is_none() => defs.values().map(|s| self.add(s)).collect(),
            _ => self.add(doc).map(|id| vec![id]),
        }
    }

    pub fn contains(&self, id: &str) -> bool {
        self.validators.contains_key(id)
    }

    /// Checks `value` against schema `id`. The error names the first failing path.
    pub fn check(&self, id: &str, value: &Value) -> Result<(), RpcError> {
        let v =
            self.validators.get(id).ok_or_else(|| RpcError::backend(format!("Schema {id} is missing on this PC.")))?;
        match v.iter_errors(value).next() {
            None => Ok(()),
            Some(e) => {
                let path = e.instance_path.to_string();
                let path = if path.is_empty() { "/".to_string() } else { path };
                Err(RpcError::invalid_params(path, format!("Bad request: {e}")))
            }
        }
    }
}
