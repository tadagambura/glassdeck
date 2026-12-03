//! The interface every feature module implements (docs/PROTOCOL.md §3).

use async_trait::async_trait;
use futures::stream::BoxStream;
use serde_json::Value;

use crate::error::RpcError;
use crate::types::{CallCtx, Capability, Host, MethodSpec, ReleaseReason, TopicSpec};

/// One area of functionality on a host, e.g. "audio" or "system".
///
/// The router validates params against the method's schema, checks the
/// caller's scope, asks for confirmation on `Risk::Destructive` and writes the
/// audit record, all before `call` runs. Modules only do the work.
#[async_trait]
pub trait Module: Send + Sync + 'static {
    /// Stable id and method prefix: "audio" serves "audio.*".
    fn id(&self) -> &'static str;

    /// Inspects this machine and reports capabilities with an honest status.
    async fn probe(&self, host: &Host) -> Vec<Capability>;

    /// Every method this module serves.
    fn methods(&self) -> &'static [MethodSpec];

    async fn call(&self, ctx: &CallCtx, method: &str, params: Value) -> Result<Value, RpcError>;

    /// Subscribable live streams.
    fn topics(&self) -> &'static [TopicSpec] {
        &[]
    }

    /// Push only real readings; send `null` for anything unavailable, never a made-up value.
    async fn subscribe(
        &self,
        _ctx: &CallCtx,
        _topic: &str,
        _params: Value,
    ) -> Result<BoxStream<'static, Value>, RpcError> {
        Err(RpcError::method_not_found())
    }

    /// Release anything held: pressed keys, captures, fan control back to auto.
    async fn release(&self, _reason: ReleaseReason) {}
}
