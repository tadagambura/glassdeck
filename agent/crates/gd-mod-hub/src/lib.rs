//! GlassDeck `hub` module: settings shared between decks (docs/HUB.md).
//! This first step syncs dashboards.
//!
//! - `hub.boards_get` (Read): the shared dashboards document and its `rev`.
//! - `hub.boards_put` (Benign): compare-and-set. Saves only when `base_rev` is
//!   still current, otherwise returns `saved: false` with the hub's copy.
//!
//! - `hub.inventory`, `hub.history`, `hub.events` (Read): what the hub has
//!   recorded about the homelab, from SQLite (`store`, `<state>/hub/hub.db`).
//!   `ingest_snapshot` and `ingest_telemetry` feed it.
//!
//! - `hub.report` (Benign, scope `hub.report`): batches an agent pushes over
//!   its uplink. They're recorded under the caller's device id, never a name
//!   the agent claims; entries already taken are skipped.
//!
//! The rest use the `hub.sync` scope. History is keyed by host id: a
//! reporting agent's device fingerprint, or this PC's own host id. The module is off unless the agent config
//! turns it on (`modules.hub.enabled`); while it's off, the capability is
//! unsupported and calls say so. The document lives in `<state>/hub/boards.json`,
//! written atomically (a temp file, then a rename). Schemas: `protocol/v1/hub.schema.json`.

pub mod store;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use gd_core::{CallCtx, CapStatus, Capability, Host, MethodSpec, Module, Risk, RpcError, async_trait};
use serde_json::{Value, json};
// one writer at a time; the work under the lock is a small file write
use std::sync::Mutex;

/// This module's schema bundle, for `SchemaStore::add_bundle`.
pub const SCHEMAS: &str = include_str!("../../../../protocol/v1/hub.schema.json");

/// The most entries one `hub.report` may carry.
pub const MAX_REPORT: usize = 120;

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
    MethodSpec {
        name: "inventory",
        scope: "hub.sync",
        risk: Risk::Read,
        params_schema: "urn:glassdeck:v1:hub:InventoryParams",
        result_schema: "urn:glassdeck:v1:hub:InventoryResult",
    },
    MethodSpec {
        name: "history",
        scope: "hub.sync",
        risk: Risk::Read,
        params_schema: "urn:glassdeck:v1:hub:HistoryParams",
        result_schema: "urn:glassdeck:v1:hub:HistoryResult",
    },
    MethodSpec {
        name: "report",
        scope: "hub.report",
        risk: Risk::Benign,
        params_schema: "urn:glassdeck:v1:hub:ReportParams",
        result_schema: "urn:glassdeck:v1:hub:ReportResult",
    },
    MethodSpec {
        name: "events",
        scope: "hub.sync",
        risk: Risk::Read,
        params_schema: "urn:glassdeck:v1:hub:EventsParams",
        result_schema: "urn:glassdeck:v1:hub:EventsResult",
    },
];

/// Records a `net.snapshot` into `db`: only what changed becomes events.
pub fn ingest_snapshot(db: &store::Store, host: &str, ts: i64, snap: &Value) -> Result<usize, RpcError> {
    let items = store::snapshot_items(snap);
    let empty = BTreeMap::new();
    let mut n = 0;
    for kind in store::SNAPSHOT_KINDS {
        n += db.record_set(ts, host, kind, items.get(kind).unwrap_or(&empty)).map_err(RpcError::backend)?;
    }
    Ok(n)
}

/// Records a telemetry reading into `db` as samples.
pub fn ingest_telemetry(db: &store::Store, host: &str, ts: i64, t: &Value) -> Result<usize, RpcError> {
    let m = telemetry_metrics(t);
    for (k, v) in &m {
        db.sample(ts, host, k, *v).map_err(RpcError::backend)?;
    }
    Ok(m.len())
}

/// Unix milliseconds now.
pub fn now_ms() -> i64 {
    (time::OffsetDateTime::now_utc().unix_timestamp_nanos() / 1_000_000) as i64
}

/// The telemetry numbers the hub keeps history for: metric name → value.
pub fn telemetry_metrics(t: &Value) -> Vec<(&'static str, f64)> {
    let mut out = Vec::new();
    let mut put = |k: &'static str, v: Option<f64>| {
        if let Some(v) = v.filter(|v| v.is_finite()) {
            out.push((k, v));
        }
    };
    put("cpu.util_pct", t.pointer("/cpu/util_pct").and_then(Value::as_f64));
    put("cpu.temp_c", t.pointer("/cpu/temp_c").and_then(Value::as_f64));
    let used = t.pointer("/memory/used_bytes").and_then(Value::as_f64);
    let total = t.pointer("/memory/total_bytes").and_then(Value::as_f64).filter(|t| *t > 0.0);
    put("memory.used_pct", used.zip(total).map(|(u, t)| 100.0 * u / t));
    if let Some(gpus) = t.get("gpus").and_then(Value::as_array)
        && let Some(g) = gpus.first()
    {
        put("gpu.util_pct", g.get("util_pct").and_then(Value::as_f64));
        put("gpu.temp_c", g.get("temp_c").and_then(Value::as_f64));
    }
    out
}

/// The module as glassdeckd registers it: `state` is the agent's state
/// directory, and `config` is the `modules.hub` section of its config.
pub fn module(state: PathBuf, config: Option<&Value>) -> Arc<dyn Module> {
    hub(state, config)
}

/// The same module, typed, for glassdeckd's recorder (`ingest_*`, `prune`).
pub fn hub(state: PathBuf, config: Option<&Value>) -> Arc<HubModule> {
    let enabled = config.and_then(|c| c.get("enabled")).and_then(Value::as_bool).unwrap_or(false);
    Arc::new(HubModule::new(state.join("hub"), enabled))
}

pub struct HubModule {
    dir: PathBuf,
    enabled: bool,
    lock: Mutex<()>,
    db: std::sync::OnceLock<std::result::Result<Arc<store::Store>, String>>,
}

fn empty() -> Value {
    json!({ "rev": 0, "boards": [], "updated_at": null, "updated_by": null })
}

impl HubModule {
    pub fn new(dir: PathBuf, enabled: bool) -> Self {
        Self { dir, enabled, lock: Mutex::new(()), db: std::sync::OnceLock::new() }
    }

    /// Whether the agent config turned the hub on.
    pub fn enabled(&self) -> bool {
        self.enabled
    }

    /// Applies the retention limits (store::prune) as of now.
    pub fn prune(&self) -> Result<(usize, usize), RpcError> {
        self.store()?.prune(now_ms()).map_err(RpcError::backend)
    }

    /// The history database, opened on first use.
    pub fn store(&self) -> Result<Arc<store::Store>, RpcError> {
        self.db
            .get_or_init(|| store::Store::open(&self.dir.join("hub.db")).map(Arc::new))
            .clone()
            .map_err(|e| RpcError::backend(format!("Can't open the hub's history: {e}")))
    }

    /// Records one host's `net.snapshot`: only what changed becomes events.
    pub fn ingest_snapshot(&self, host: &str, ts: i64, snap: &Value) -> Result<usize, RpcError> {
        ingest_snapshot(&*self.store()?, host, ts, snap)
    }

    /// Records one host's telemetry reading as samples.
    pub fn ingest_telemetry(&self, host: &str, ts: i64, t: &Value) -> Result<usize, RpcError> {
        ingest_telemetry(&*self.store()?, host, ts, t)
    }

    async fn blocking<T: Send + 'static>(
        &self,
        f: impl FnOnce(Arc<store::Store>) -> store::Result<T> + Send + 'static,
    ) -> Result<T, RpcError> {
        let db = self.store()?;
        tokio::task::spawn_blocking(move || f(db))
            .await
            .map_err(|e| RpcError::backend(e.to_string()))?
            .map_err(RpcError::backend)
    }

    async fn inventory(&self, p: &Value) -> Result<Value, RpcError> {
        let at = p.get("at").and_then(Value::as_i64).unwrap_or(i64::MAX);
        let host = p.get("host").and_then(Value::as_str).map(str::to_string);
        let items = self.blocking(move |db| db.at(at, host.as_deref())).await?;
        Ok(
            json!({ "at": if at == i64::MAX { Value::Null } else { json!(at) }, "items": items.iter().map(store::Item::to_json).collect::<Vec<_>>() }),
        )
    }

    async fn history(&self, p: &Value) -> Result<Value, RpcError> {
        let host = p.get("host").and_then(Value::as_str).unwrap_or("").to_string();
        let metric = p.get("metric").and_then(Value::as_str).unwrap_or("").to_string();
        let now = now_ms();
        let to = p.get("to").and_then(Value::as_i64).unwrap_or(now);
        let from = p.get("from").and_then(Value::as_i64).unwrap_or(to - 3600 * 1000);
        if from > to {
            return Err(RpcError::invalid_params("/from", "from is after to."));
        }
        self.blocking(move |db| db.history(&host, &metric, from, to, now)).await
    }

    /// One batch from a reporting agent, recorded under its device id.
    async fn report(&self, ctx: &CallCtx, p: &Value) -> Result<Value, RpcError> {
        let host = ctx.device.0.clone();
        let batch = p.get("batch").and_then(Value::as_array).cloned().unwrap_or_default();
        if batch.len() > MAX_REPORT {
            return Err(RpcError::invalid_params("/batch", format!("At most {MAX_REPORT} entries per report.")));
        }
        let db = self.store()?;
        tokio::task::spawn_blocking(move || {
            let mut accepted = 0u64;
            for e in &batch {
                let (Some(ts), Some(kind), Some(data)) =
                    (e.get("ts").and_then(Value::as_i64), e.get("kind").and_then(Value::as_str), e.get("data"))
                else {
                    continue;
                };
                if !db.first_report(&host, kind, ts).map_err(RpcError::backend)? {
                    continue;
                }
                match kind {
                    "snapshot" => {
                        ingest_snapshot(&db, &host, ts, data)?;
                    }
                    "telemetry" => {
                        ingest_telemetry(&db, &host, ts, data)?;
                    }
                    _ => continue,
                }
                accepted += 1;
            }
            Ok::<_, RpcError>(json!({ "accepted": accepted }))
        })
        .await
        .map_err(|e| RpcError::backend(e.to_string()))?
    }

    async fn events(&self, p: &Value) -> Result<Value, RpcError> {
        let to = p.get("to").and_then(Value::as_i64).unwrap_or(i64::MAX);
        let from = p.get("from").and_then(Value::as_i64).unwrap_or(0);
        let host = p.get("host").and_then(Value::as_str).map(str::to_string);
        let ev = self.blocking(move |db| db.events(from, to, host.as_deref(), 1000)).await?;
        Ok(json!({ "events": ev }))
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
            vec![
                Capability::available("hub.boards", 1, &["boards_get", "boards_put"]),
                Capability::available("hub.history", 1, &["inventory", "history", "events", "report"]),
            ]
        } else {
            vec![
                Capability::available("hub.boards", 1, &[])
                    .with_status(CapStatus::Unsupported, "The hub is turned off on this PC."),
                Capability::available("hub.history", 1, &[])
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
            "inventory" => self.inventory(&params).await,
            "history" => self.history(&params).await,
            "events" => self.events(&params).await,
            "report" => self.report(ctx, &params).await,
            _ => Err(RpcError::method_not_found()),
        }
    }
}
