//! GlassDeck agent core. See docs/PROTOCOL.md.
//!
//! This crate holds the module interface and the router that enforces scopes,
//! param schemas, confirmations and the audit log. Transport (mutual TLS,
//! WebSocket JSON-RPC) and pairing are added on top of [`Router`].

pub mod audit;
pub mod blob;
pub mod error;
pub mod module;
pub mod router;
pub mod schema;
pub mod types;

pub use async_trait::async_trait;
pub use audit::{AuditLog, AuditRecord};
pub use blob::{BlobSink, BlobToken, Blobs, StreamConn, StreamHandler};
pub use error::RpcError;
pub use module::Module;
pub use router::Router;
pub use schema::SchemaStore;
pub use types::*;
