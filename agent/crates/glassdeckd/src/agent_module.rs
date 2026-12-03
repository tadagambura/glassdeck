//! The `agent` module: facts about the agent itself.

use std::time::Instant;

use gd_core::{CallCtx, Capability, Host, MethodSpec, Module, Risk, RpcError, async_trait};
use serde_json::{Value, json};

pub const SCHEMAS: &str = include_str!("../../../../protocol/v1/agent.schema.json");

static METHODS: &[MethodSpec] = &[MethodSpec {
    name: "info",
    scope: "monitor.read",
    risk: Risk::Read,
    params_schema: "urn:glassdeck:v1:agent:InfoParams",
    result_schema: "urn:glassdeck:v1:agent:InfoResult",
}];

pub struct AgentModule {
    started: Instant,
    started_at: String,
    modules: Vec<String>,
}

impl AgentModule {
    pub fn new(modules: Vec<String>) -> Self {
        Self { started: Instant::now(), started_at: gd_core::audit::now_rfc3339(), modules }
    }
}

#[async_trait]
impl Module for AgentModule {
    fn id(&self) -> &'static str {
        "agent"
    }
    async fn probe(&self, _host: &Host) -> Vec<Capability> {
        vec![Capability::available("agent.info", 1, &["info"])]
    }
    fn methods(&self) -> &'static [MethodSpec] {
        METHODS
    }
    async fn call(&self, _ctx: &CallCtx, method: &str, _params: Value) -> Result<Value, RpcError> {
        match method {
            "info" => Ok(json!({
                "version": env!("CARGO_PKG_VERSION"),
                "started_at": self.started_at,
                "uptime_s": self.started.elapsed().as_secs(),
                "modules": self.modules,
            })),
            _ => Err(RpcError::method_not_found()),
        }
    }
}
