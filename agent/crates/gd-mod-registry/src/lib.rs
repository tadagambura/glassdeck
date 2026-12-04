//! GlassDeck `registry` module: the persistent record of Archie's Network
//! (docs/REGISTRY.md). It runs on the controller (Tada's choice: the N95),
//! and is off unless the agent config sets `modules.registry.enabled`.
//!
//! - `registry.list`, `registry.device`, `registry.dhcp_plan` (Read, `monitor.read`)
//! - `registry.checkin` (Benign, `registry.checkin`): an agent reports itself.
//!   Its identity is the caller's authenticated device key, never a field
//!   it sends.
//! - `registry.update` (Consequential), `registry.approve`, `registry.revoke`,
//!   `registry.remove` (Destructive), all `registry.admin`.
//!
//! Status (online, stale, offline, waiting, never) and discrepancies are
//! derived on every read from the stored intended config and the last
//! check-in, so nothing stale is ever stored as a fact.

pub mod logic;
pub mod store;

use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

use gd_core::{CallCtx, CapStatus, Capability, Host, MethodSpec, Module, Risk, RpcError, async_trait};
use serde_json::{Value, json};

pub const SCHEMAS: &str = include_str!("../../../../protocol/v1/registry.schema.json");

pub fn schema_id(name: &str) -> String {
    format!("urn:glassdeck:v1:registry:{name}")
}

macro_rules! m {
    ($n:literal, $s:literal, $r:expr, $p:literal, $o:literal) => {
        MethodSpec {
            name: $n,
            scope: $s,
            risk: $r,
            params_schema: concat!("urn:glassdeck:v1:registry:", $p),
            result_schema: concat!("urn:glassdeck:v1:registry:", $o),
        }
    };
}

static METHODS: &[MethodSpec] = &[
    m!("list", "monitor.read", Risk::Read, "ListParams", "ListResult"),
    m!("device", "monitor.read", Risk::Read, "DeviceParams", "DeviceResult"),
    m!("dhcp_plan", "monitor.read", Risk::Read, "DhcpPlanParams", "DhcpPlanResult"),
    m!("checkin", "registry.checkin", Risk::Benign, "CheckinParams", "CheckinResult"),
    m!("update", "registry.admin", Risk::Consequential, "UpdateParams", "OkResult"),
    m!("approve", "registry.admin", Risk::Destructive, "DeviceParams", "OkResult"),
    m!("revoke", "registry.admin", Risk::Destructive, "DeviceParams", "OkResult"),
    m!("remove", "registry.admin", Risk::Destructive, "DeviceParams", "OkResult"),
];

pub fn now_ms() -> i64 {
    (time::OffsetDateTime::now_utc().unix_timestamp_nanos() / 1_000_000) as i64
}

pub fn module(state: PathBuf, config: Option<&Value>) -> Arc<dyn Module> {
    registry(state, config)
}

pub fn registry(state: PathBuf, config: Option<&Value>) -> Arc<RegistryModule> {
    let enabled = config.and_then(|c| c.get("enabled")).and_then(Value::as_bool).unwrap_or(false);
    Arc::new(RegistryModule::new(state.join("registry"), enabled, now_ms()))
}

pub struct RegistryModule {
    dir: PathBuf,
    enabled: bool,
    started: i64,
    db: OnceLock<Result<Arc<store::Store>, String>>,
}

impl RegistryModule {
    /// `started` opens the recovery window (docs/REGISTRY.md §5).
    pub fn new(dir: PathBuf, enabled: bool, started: i64) -> Self {
        Self { dir, enabled, started, db: OnceLock::new() }
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }

    pub fn store(&self) -> Result<Arc<store::Store>, RpcError> {
        self.db
            .get_or_init(|| store::Store::open(&self.dir.join("registry.db")).map(Arc::new))
            .clone()
            .map_err(|e| RpcError::backend(format!("Can't open the registry: {e}")))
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

    /// A device row plus its derived status and discrepancies, as of `now`.
    pub fn derive(&self, mut d: Value, now: i64) -> Value {
        let trust = d["trust"].as_str().unwrap_or("").to_string();
        let st = logic::status(&trust, d["last_checkin"].as_i64(), now, self.started);
        let disc = if trust == "registered" {
            logic::discrepancies(&d, d.get("observed").filter(|v| !v.is_null()), st)
        } else {
            vec![]
        };
        d["status"] = json!(st);
        d["discrepancies"] = json!(disc);
        d
    }

    pub async fn list_at(&self, now: i64) -> Result<Value, RpcError> {
        let devs = self.blocking(|db| db.devices()).await?;
        let devices: Vec<Value> = devs.into_iter().map(|d| self.derive(d, now)).collect();
        let in_window = now - self.started < logic::RECOVERY_WINDOW_MS;
        Ok(json!({ "devices": devices, "controller_started": self.started, "recovering": in_window, "at": now }))
    }

    fn id_param(p: &Value) -> Result<String, RpcError> {
        p.get("id")
            .and_then(Value::as_str)
            .map(str::to_string)
            .ok_or_else(|| RpcError::invalid_params("/id", "Which device?"))
    }

    async fn dhcp_plan(&self, p: &Value) -> Result<Value, RpcError> {
        // the pool is entered by Tada once and kept; it can't be discovered
        if let (Some(a), Some(b)) =
            (p.get("pool_start").and_then(Value::as_str), p.get("pool_end").and_then(Value::as_str))
        {
            let v = json!({ "start": a, "end": b });
            self.blocking(move |db| db.set_setting("dhcp_pool", &v)).await?;
        }
        let pool = self.blocking(|db| db.setting("dhcp_pool")).await?;
        let devs = self.blocking(|db| db.devices()).await?;
        // the subnet and gateway come from the controller's own check-in
        let me = devs
            .iter()
            .find(|d| d["observed"]["controller"] == true)
            .or_else(|| devs.iter().find(|d| d["role"] == "admin"));
        let observed = me.map(|d| d["observed"].clone()).unwrap_or(Value::Null);
        let cidr = observed["subnet"].as_str().unwrap_or("").to_string();
        let gw = observed["gateway"].as_str().unwrap_or("").to_string();
        let mut used: Vec<String> = observed["neighbours"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|x| x.as_str().map(str::to_string))
            .collect();
        let mut wanted = Vec::new();
        for d in devs.iter().filter(|d| d["trust"] == "registered") {
            for (_, ip) in logic::reported_v4(&d["observed"]) {
                used.push(ip);
            }
            for i in d["interfaces"].as_array().into_iter().flatten() {
                for k in ["reserved_ip", "static_ip"] {
                    if let Some(ip) = i[k].as_str() {
                        used.push(ip.to_string());
                    }
                }
                if i["reserved_ip"].is_null() && i["static_ip"].is_null() {
                    wanted.push((
                        d["name"].as_str().unwrap_or("").to_string(),
                        i["name"].as_str().unwrap_or("").to_string(),
                        i["mac"].as_str().unwrap_or("").to_string(),
                    ));
                }
            }
        }
        let pool_pair = pool.as_ref().and_then(|p| Some((p["start"].as_str()?, p["end"].as_str()?)));
        Ok(match logic::dhcp_plan(&cidr, &gw, pool_pair, &used, &wanted) {
            Ok(rows) => {
                json!({ "ok": true, "subnet": cidr, "gateway": gw, "pool": pool, "proposals": rows, "reason": null })
            }
            Err(r) => json!({ "ok": false, "subnet": cidr, "gateway": gw, "pool": pool, "proposals": [], "reason": r }),
        })
    }
}

#[async_trait]
impl Module for RegistryModule {
    fn id(&self) -> &'static str {
        "registry"
    }

    async fn probe(&self, _host: &Host) -> Vec<Capability> {
        let names: Vec<&str> = METHODS.iter().map(|m| m.name).collect();
        if self.enabled {
            vec![Capability::available("registry", 1, &names)]
        } else {
            vec![
                Capability::available("registry", 1, &[])
                    .with_status(CapStatus::Unsupported, "This PC isn't the registry controller."),
            ]
        }
    }

    fn methods(&self) -> &'static [MethodSpec] {
        METHODS
    }

    async fn call(&self, ctx: &CallCtx, method: &str, p: Value) -> Result<Value, RpcError> {
        if !self.enabled {
            return Err(RpcError::unsupported(
                "registry",
                "This PC isn't the registry controller. Set modules.registry.enabled on the controller.",
            ));
        }
        let now = now_ms();
        match method {
            "list" => self.list_at(now).await,
            "device" => {
                let id = Self::id_param(&p)?;
                let devs = self.blocking(|db| db.devices()).await?;
                let d =
                    devs.into_iter().find(|d| d["id"] == id).ok_or_else(|| RpcError::not_found("No such device."))?;
                let ev = self.blocking(move |db| db.events(Some(&id), 200)).await?;
                Ok(json!({ "device": self.derive(d, now), "events": ev }))
            }
            "checkin" => {
                let id = ctx.device.0.clone();
                let (trust, events) = self.blocking(move |db| db.checkin(&id, now, &p)).await?;
                Ok(json!({ "trust": trust, "events": events, "interval_ms": logic::INTERVAL_MS }))
            }
            "update" => {
                let id = Self::id_param(&p)?;
                let added = self.blocking(move |db| db.update(&id, &p, now)).await?;
                Ok(json!({ "ok": true, "added": added }))
            }
            "approve" | "revoke" => {
                let id = Self::id_param(&p)?;
                let trust = if method == "approve" { "registered" } else { "revoked" };
                let by = ctx.device.0.clone();
                if !self.blocking(move |db| db.set_trust(&id, trust, now, &by)).await? {
                    return Err(RpcError::not_found("No such device."));
                }
                Ok(json!({ "ok": true, "added": false }))
            }
            "remove" => {
                let id = Self::id_param(&p)?;
                if !self.blocking(move |db| db.remove(&id, now)).await? {
                    return Err(RpcError::not_found("No such device."));
                }
                Ok(json!({ "ok": true, "added": false }))
            }
            "dhcp_plan" => self.dhcp_plan(&p).await,
            _ => Err(RpcError::method_not_found()),
        }
    }
}
