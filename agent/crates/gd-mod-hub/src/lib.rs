//! GlassDeck `hub` module: settings shared between decks (docs/HUB.md).
//! This first step syncs dashboards.
//!
//! - `hub.boards_get` (Read): the shared dashboards document and its `rev`.
//! - `hub.boards_put` (Benign): compare-and-set. Saves only when `base_rev` is
//!   still current, otherwise returns `saved: false` with the hub's copy.
//!
//! Both use the `hub.sync` scope. The module is off unless the agent config
//! turns it on (`modules.hub.enabled`); while it's off, the capability is
//! unsupported and calls say so. The document lives in `<state>/hub/boards.json`,
//! written atomically (a temp file, then a rename). Schemas: `protocol/v1/hub.schema.json`.

use std::path::PathBuf;
use std::sync::Arc;

use gd_core::{CallCtx, CapStatus, Capability, Host, MethodSpec, Module, Risk, RpcError, async_trait};
use serde_json::{Value, json};
// one writer at a time; the work under the lock is a small file write
use std::sync::Mutex;

/// This module's schema bundle, for `SchemaStore::add_bundle`.
pub const SCHEMAS: &str = include_str!("../../../../protocol/v1/hub.schema.json");

/// The largest document the hub keeps (docs/HUB.md §3).
pub const MAX_BYTES: usize = 256 * 1024;

pub fn schema_id(name: &str) -> String {
    format!("urn:glassdeck:v1:hub:{name}")
}

static METHODS: &[MethodSpec] = &[
    MethodSpec {
        name: "boards_get",
        scope: "hub.sync",
        risk: Risk::Read,
        params_schema: "urn:glassdeck:v1:hub:BoardsGetParams",
        result_schema: "urn:glassdeck:v1:hub:BoardsDoc",
    },
    MethodSpec {
        name: "boards_put",
        scope: "hub.sync",
        risk: Risk::Benign,
        params_schema: "urn:glassdeck:v1:hub:BoardsPutParams",
        result_schema: "urn:glassdeck:v1:hub:BoardsPutResult",
    },
];

/// The module as glassdeckd registers it: `state` is the agent's state
/// directory, and `config` is the `modules.hub` section of its config.
pub fn module(state: PathBuf, config: Option<&Value>) -> Arc<dyn Module> {
    let enabled = config.and_then(|c| c.get("enabled")).and_then(Value::as_bool).unwrap_or(false);
    Arc::new(HubModule::new(state.join("hub"), enabled))
}

pub struct HubModule {
    dir: PathBuf,
    enabled: bool,
    lock: Mutex<()>,
}

fn empty() -> Value {
    json!({ "rev": 0, "boards": [], "updated_at": null, "updated_by": null })
}

impl HubModule {
    pub fn new(dir: PathBuf, enabled: bool) -> Self {
        Self { dir, enabled, lock: Mutex::new(()) }
    }

    fn file(&self) -> PathBuf {
        self.dir.join("boards.json")
    }

    fn off() -> RpcError {
        RpcError::unsupported(
            "hub.boards",
            "The hub is turned off on this PC. Set modules.hub.enabled in its config.json.",
        )
    }

    /// The saved document, or an empty one before the first save.
    fn read(&self) -> Result<Value, RpcError> {
        match std::fs::read(self.file()) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map_err(|e| RpcError::backend(format!("The hub's dashboards file is damaged: {e}"))),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(empty()),
            Err(e) => Err(RpcError::backend(format!("Can't read the hub's dashboards: {e}"))),
        }
    }

    fn write(&self, doc: &Value) -> Result<(), RpcError> {
        let fail = |e: std::io::Error| RpcError::backend(format!("Can't save the hub's dashboards: {e}"));
        std::fs::create_dir_all(&self.dir).map_err(fail)?;
        let tmp = self.dir.join(".boards.json.tmp");
        let bytes = serde_json::to_vec_pretty(doc).map_err(|e| RpcError::backend(e.to_string()))?;
        std::fs::write(&tmp, bytes).map_err(fail)?;
        std::fs::rename(&tmp, self.file()).map_err(fail)
    }

    fn get(&self) -> Result<Value, RpcError> {
        let _g = self.lock.lock().map_err(|_| RpcError::backend("The hub's lock is poisoned."))?;
        self.read()
    }

    fn put(&self, ctx: &CallCtx, params: &Value) -> Result<Value, RpcError> {
        let base = params.get("base_rev").and_then(Value::as_u64).unwrap_or(0);
        let boards = params.get("boards").cloned().unwrap_or_else(|| json!([]));
        if serde_json::to_vec(&boards).map(|b| b.len()).unwrap_or(usize::MAX) > MAX_BYTES {
            return Err(RpcError::invalid_params("/boards", "The dashboards are larger than the hub keeps (256 KiB)."));
        }
        let _g = self.lock.lock().map_err(|_| RpcError::backend("The hub's lock is poisoned."))?;
        let cur = self.read()?;
        let rev = cur.get("rev").and_then(Value::as_u64).unwrap_or(0);
        if base != rev {
            return Ok(json!({ "saved": false, "doc": cur }));
        }
        let now =
            time::OffsetDateTime::now_utc().replace_nanosecond(0).unwrap_or_else(|_| time::OffsetDateTime::now_utc());
        let at =
            now.format(&time::format_description::well_known::Rfc3339).map_err(|e| RpcError::backend(e.to_string()))?;
        let doc = json!({ "rev": rev + 1, "boards": boards, "updated_at": at, "updated_by": ctx.device.0 });
        self.write(&doc)?;
        Ok(json!({ "saved": true, "doc": doc }))
    }
}

#[async_trait]
impl Module for HubModule {
    fn id(&self) -> &'static str {
        "hub"
    }

    async fn probe(&self, _host: &Host) -> Vec<Capability> {
        if self.enabled {
            vec![Capability::available("hub.boards", 1, &["boards_get", "boards_put"])]
        } else {
            vec![
                Capability::available("hub.boards", 1, &[])
                    .with_status(CapStatus::Unsupported, "The hub is turned off on this PC."),
            ]
        }
    }

    fn methods(&self) -> &'static [MethodSpec] {
        METHODS
    }

    async fn call(&self, ctx: &CallCtx, method: &str, params: Value) -> Result<Value, RpcError> {
        if !self.enabled {
            return Err(Self::off());
        }
        match method {
            "boards_get" => self.get(),
            "boards_put" => self.put(ctx, &params),
            _ => Err(RpcError::method_not_found()),
        }
    }
}
