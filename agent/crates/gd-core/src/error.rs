//! JSON-RPC errors, with the GlassDeck codes from docs/PROTOCOL.md §2.

use serde::Serialize;
use serde_json::{Value, json};

pub const PARSE_ERROR: i32 = -32700;
pub const INVALID_REQUEST: i32 = -32600;
pub const METHOD_NOT_FOUND: i32 = -32601;
pub const INVALID_PARAMS: i32 = -32602;
pub const FORBIDDEN: i32 = -32001;
pub const UNSUPPORTED: i32 = -32002;
pub const NEEDS_SETUP: i32 = -32003;
pub const CONFIRM_REQUIRED: i32 = -32004;
pub const RATE_LIMITED: i32 = -32005;
pub const BACKEND: i32 = -32010;
pub const NOT_FOUND: i32 = -32011;

/// An error as the deck sees it. `message` is plain language the UI can show as-is.
#[derive(Debug, Clone, PartialEq, Serialize, thiserror::Error)]
#[error("{message} ({code})")]
pub struct RpcError {
    pub code: i32,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
}

impl RpcError {
    pub fn new(code: i32, message: impl Into<String>) -> Self {
        Self { code, message: message.into(), data: None }
    }

    pub fn with_data(mut self, data: Value) -> Self {
        self.data = Some(data);
        self
    }

    pub fn parse_error() -> Self {
        Self::new(PARSE_ERROR, "That message isn't valid JSON.")
    }

    pub fn invalid_request(why: impl Into<String>) -> Self {
        Self::new(INVALID_REQUEST, why)
    }

    pub fn method_not_found() -> Self {
        Self::new(METHOD_NOT_FOUND, "This PC doesn't know that command.")
    }

    pub fn invalid_params(path: impl Into<String>, why: impl Into<String>) -> Self {
        Self::new(INVALID_PARAMS, why).with_data(json!({ "path": path.into() }))
    }

    pub fn forbidden(scope: &str) -> Self {
        Self::new(FORBIDDEN, format!("This device hasn't been allowed '{scope}' on this PC."))
            .with_data(json!({ "scope": scope }))
    }

    pub fn unsupported(capability: &str, note: impl Into<String>) -> Self {
        let note = note.into();
        Self::new(UNSUPPORTED, note.clone()).with_data(json!({ "capability": capability, "note": note }))
    }

    pub fn needs_setup(capability: &str, requires: &[String], note: impl Into<String>) -> Self {
        Self::new(NEEDS_SETUP, note).with_data(json!({ "capability": capability, "requires": requires }))
    }

    pub fn confirm_required(token: &str) -> Self {
        Self::new(CONFIRM_REQUIRED, "Confirm this on the deck first.").with_data(json!({ "confirm_token": token }))
    }

    pub fn rate_limited(retry_ms: u64) -> Self {
        Self::new(RATE_LIMITED, "Too many requests. Try again in a moment.").with_data(json!({ "retry_ms": retry_ms }))
    }

    /// The OS or a tool failed. `why` must make sense to a person, e.g. "PipeWire isn't running".
    pub fn backend(why: impl Into<String>) -> Self {
        Self::new(BACKEND, why)
    }

    pub fn not_found(what: impl Into<String>) -> Self {
        Self::new(NOT_FOUND, what)
    }
}
