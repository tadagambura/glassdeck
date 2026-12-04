//! Routes "module.method" calls to modules, enforcing scope, schema,
//! confirmation and audit rules before any module code runs.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use futures::stream::BoxStream;
use serde_json::{Map, Value};
use tokio::sync::Mutex;
use tokio_util::sync::CancellationToken;

use crate::audit::{AuditLog, AuditRecord, digest, now_rfc3339};
use crate::error::RpcError;
use crate::module::Module;
use crate::schema::SchemaStore;
use crate::types::{
    CallCtx, Caller, Capability, DeviceId, Host, MethodInfo, MethodSpec, ReleaseReason, Risk, TopicSpec,
};

/// Key a deck puts in `params` to carry a confirmation token. Stripped before validation.
pub const CONFIRM_KEY: &str = "$confirm";
/// Module ids the core keeps for its own methods.
pub const RESERVED: &[&str] = &["session", "devices", "pair", "blob"];

const CONFIRM_TTL: Duration = Duration::from_secs(30);
const DEFAULT_TIMEOUT: Duration = Duration::from_secs(30);

struct PendingConfirm {
    device: DeviceId,
    method: String,
    params_digest: String,
    expires: Instant,
}

pub struct Router {
    modules: HashMap<&'static str, Arc<dyn Module>>,
    schemas: SchemaStore,
    audit: AuditLog,
    confirms: Mutex<HashMap<String, PendingConfirm>>,
    timeout: Duration,
    blobs: Option<Arc<dyn crate::blob::Blobs>>,
}

fn valid_name(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

impl Router {
    pub fn new(schemas: SchemaStore, audit: AuditLog) -> Self {
        Self {
            modules: HashMap::new(),
            schemas,
            audit,
            confirms: Mutex::new(HashMap::new()),
            timeout: DEFAULT_TIMEOUT,
            blobs: None,
        }
    }

    /// Lets modules hand out blob tokens (the transport provides the store).
    pub fn with_blobs(mut self, blobs: Arc<dyn crate::blob::Blobs>) -> Self {
        self.blobs = Some(blobs);
        self
    }

    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// Adds a module. Fails if its id is taken or reserved, a name is malformed,
    /// or a schema it names isn't registered: a module can't serve unvalidated input.
    pub fn register(&mut self, module: Arc<dyn Module>) -> Result<(), String> {
        let id = module.id();
        if !valid_name(id) || RESERVED.contains(&id) {
            return Err(format!("module id '{id}' is invalid or reserved"));
        }
        if self.modules.contains_key(id) {
            return Err(format!("module '{id}' is registered twice"));
        }
        let mut seen = std::collections::HashSet::new();
        for m in module.methods() {
            if !valid_name(m.name) || !seen.insert(m.name) {
                return Err(format!("{id}.{}: bad or duplicate method name", m.name));
            }
            for s in [m.params_schema, m.result_schema] {
                if !self.schemas.contains(s) {
                    return Err(format!("{id}.{}: schema {s} is not registered", m.name));
                }
            }
        }
        // topics are their own namespace: `process.list` may be both a call and a topic
        let mut seen_topics = std::collections::HashSet::new();
        for t in module.topics() {
            if !valid_name(t.name) || !seen_topics.insert(t.name) {
                return Err(format!("{id}.{}: bad or duplicate topic name", t.name));
            }
            if !self.schemas.contains(t.schema) {
                return Err(format!("{id}.{}: schema {} is not registered", t.name, t.schema));
            }
        }
        self.modules.insert(id, module);
        Ok(())
    }

    /// Every module's capabilities, in module-id order.
    pub async fn capabilities(&self, host: &Host) -> Vec<Capability> {
        let mut ids: Vec<_> = self.modules.keys().copied().collect();
        ids.sort_unstable();
        let mut out = Vec::new();
        for id in ids {
            out.extend(self.modules[id].probe(host).await);
        }
        out
    }

    /// Every method of every module, sorted by name, with its scope and risk.
    pub fn methods(&self) -> Vec<MethodInfo> {
        let mut out: Vec<MethodInfo> = self
            .modules
            .iter()
            .flat_map(|(id, m)| {
                m.methods().iter().map(move |s| MethodInfo {
                    method: format!("{id}.{}", s.name),
                    scope: s.scope,
                    risk: s.risk,
                })
            })
            .collect();
        out.sort_by(|a, b| a.method.cmp(&b.method));
        out
    }

    fn find<'q>(&self, qualified: &'q str) -> Result<(&Arc<dyn Module>, &'q str), RpcError> {
        let (m, name) = qualified.split_once('.').ok_or_else(RpcError::method_not_found)?;
        let module = self.modules.get(m).ok_or_else(RpcError::method_not_found)?;
        Ok((module, name))
    }

    fn method_spec(&self, qualified: &str) -> Result<(&Arc<dyn Module>, &'static MethodSpec), RpcError> {
        let (module, name) = self.find(qualified)?;
        let spec = module.methods().iter().find(|s| s.name == name).ok_or_else(RpcError::method_not_found)?;
        Ok((module, spec))
    }

    fn topic_spec(&self, qualified: &str) -> Result<(&Arc<dyn Module>, &'static TopicSpec), RpcError> {
        let (module, name) = self.find(qualified)?;
        let spec = module.topics().iter().find(|s| s.name == name).ok_or_else(RpcError::method_not_found)?;
        Ok((module, spec))
    }

    /// Handles one call from an authenticated device.
    pub async fn call(
        &self,
        caller: &Caller,
        cancel: CancellationToken,
        method: &str,
        params: Value,
    ) -> Result<Value, RpcError> {
        let (module, spec) = self.method_spec(method)?;
        if !caller.may(spec.scope) {
            return Err(RpcError::forbidden(spec.scope));
        }

        let (params, confirm) = split_confirm(params)?;
        self.schemas.check(spec.params_schema, &params)?;

        let params_digest = digest(&params);
        if spec.risk == Risk::Destructive {
            self.check_confirm(caller, method, &params_digest, confirm).await?;
        }

        let mut record = spec.risk.audited().then(|| AuditRecord {
            ts: now_rfc3339(),
            device: caller.device.clone(),
            device_name: caller.name.clone(),
            method: method.to_string(),
            risk: spec.risk,
            params_sha256: params_digest,
            outcome: "requested".into(),
        });
        if let Some(rec) = &record {
            // No unaudited consequential actions: if the log can't be written, refuse.
            if let Err(e) = self.audit.append(rec).await {
                tracing::error!(error = %e, path = %self.audit.path().display(), "audit log write failed");
                return Err(RpcError::backend("GlassDeck couldn't write its audit log, so it won't do that."));
            }
        }

        let ctx = CallCtx {
            device: caller.device.clone(),
            session: caller.session,
            cancel: cancel.child_token(),
            blobs: self.blobs.clone(),
        };
        let name = method.split_once('.').map(|(_, n)| n).unwrap_or(method);
        // biased: a disconnect or timeout wins over a module that reacts to
        // the same cancellation in the same poll
        let result = tokio::select! {
            biased;
            _ = cancel.cancelled() => Err(RpcError::backend("The deck disconnected.")),
            _ = tokio::time::sleep(self.timeout) => {
                ctx.cancel.cancel();
                Err(RpcError::backend("That took too long, so GlassDeck stopped waiting."))
            }
            r = module.call(&ctx, name, params) => r,
        };
        let result = result.and_then(|v| {
            self.schemas.check(spec.result_schema, &v).map(|_| v).map_err(|e| {
                tracing::error!(method, error = %e, "module returned a result that breaks its schema");
                RpcError::backend("The PC sent back something unexpected.")
            })
        });

        if let Some(rec) = record.as_mut() {
            rec.ts = now_rfc3339();
            rec.outcome = match &result {
                Ok(_) => "ok".into(),
                Err(e) => format!("error {}: {}", e.code, e.message),
            };
            if let Err(e) = self.audit.append(rec).await {
                tracing::error!(error = %e, "audit log write failed after the call");
            }
        }
        result
    }

    /// Starts a live stream for an authenticated device.
    pub async fn subscribe(
        &self,
        caller: &Caller,
        cancel: CancellationToken,
        topic: &str,
        params: Value,
    ) -> Result<BoxStream<'static, Value>, RpcError> {
        let (module, spec) = self.topic_spec(topic)?;
        if !caller.may(spec.scope) {
            return Err(RpcError::forbidden(spec.scope));
        }
        let ctx = CallCtx { device: caller.device.clone(), session: caller.session, cancel, blobs: self.blobs.clone() };
        let name = topic.split_once('.').map(|(_, n)| n).unwrap_or(topic);
        module.subscribe(&ctx, name, params).await
    }

    /// Tells every module to let go of held resources.
    pub async fn release_all(&self, reason: ReleaseReason) {
        for m in self.modules.values() {
            m.release(reason).await;
        }
    }

    async fn check_confirm(
        &self,
        caller: &Caller,
        method: &str,
        params_digest: &str,
        token: Option<String>,
    ) -> Result<(), RpcError> {
        let mut pending = self.confirms.lock().await;
        let now = Instant::now();
        pending.retain(|_, p| p.expires > now);
        if let Some(t) = token {
            // single use: remove whether or not it matches
            if let Some(p) = pending.remove(&t)
                && p.device == caller.device
                && p.method == method
                && p.params_digest == params_digest
            {
                return Ok(());
            }
        }
        let t = hex::encode(rand::random::<[u8; 16]>());
        pending.insert(
            t.clone(),
            PendingConfirm {
                device: caller.device.clone(),
                method: method.to_string(),
                params_digest: params_digest.to_string(),
                expires: now + CONFIRM_TTL,
            },
        );
        Err(RpcError::confirm_required(&t))
    }
}

/// Takes the confirmation token out of `params`, if there is one.
fn split_confirm(params: Value) -> Result<(Value, Option<String>), RpcError> {
    match params {
        Value::Object(mut m) => {
            let token = match m.remove(CONFIRM_KEY) {
                None => None,
                Some(Value::String(s)) => Some(s),
                Some(_) => {
                    return Err(RpcError::invalid_params(format!("/{CONFIRM_KEY}"), "The confirmation must be text."));
                }
            };
            Ok((Value::Object(m), token))
        }
        Value::Null => Ok((Value::Object(Map::new()), None)),
        _ => Err(RpcError::invalid_params("/", "Params must be an object.")),
    }
}
