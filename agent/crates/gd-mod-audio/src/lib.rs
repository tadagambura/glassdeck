//! GlassDeck `audio` module: the PipeWire mixer.
//!
//! Reads the graph with `pw-dump` and changes it with `wpctl`, both as fixed
//! argument lists (no shell). Volumes are shown the way GNOME and wpctl show
//! them: the cube root of PipeWire's linear channel volume.
//!
//! - `audio.mixer` and topic `audio.mixer`: outputs, inputs and apps.
//! - `audio.set_volume` / `set_mute` on an output or input the mixer listed,
//!   and `audio.app_volume` on every stream of one app (Benign).
//! - `audio.stream_set`: volume and mute of one stream (Benign).
//! - `audio.set_default`: the output or input new sound uses (Consequential).
//! - `audio.move_stream`: one stream to another output (or input, for a
//!   recording), through the `target.object` metadata WirePlumber follows
//!   (`pw-metadata`; Consequential).
//!
//! - topic `audio.levels`: live peaks per output and input, read from
//!   PipeWire while someone is subscribed (`meter`).
//!
//! Schemas: `protocol/v1/audio.schema.json`.

pub mod meter;
pub mod pw;

use std::sync::Arc;
use std::time::Duration;

use futures::stream::{BoxStream, StreamExt};
use gd_core::{CallCtx, CapStatus, Capability, Host, MethodSpec, Module, Risk, RpcError, TopicSpec, async_trait};
use serde_json::{Value, json};

/// This module's schema bundle, for `SchemaStore::add_bundle`.
pub const SCHEMAS: &str = include_str!("../../../../protocol/v1/audio.schema.json");

/// Schema `$id` for one of this module's types, e.g. `schema_id("MixerResult")`.
pub fn schema_id(name: &str) -> String {
    format!("urn:glassdeck:v1:audio:{name}")
}

/// The module as glassdeckd registers it: the user's PipeWire via pw-dump and wpctl.
pub fn module() -> Arc<dyn Module> {
    Arc::new(AudioModule::new(Arc::new(Commands)))
}

const fn spec(name: &'static str, risk: Risk, params: &'static str, result: &'static str) -> MethodSpec {
    MethodSpec { name, scope: "audio", risk, params_schema: params, result_schema: result }
}

static METHODS: &[MethodSpec] = &[
    spec("mixer", Risk::Read, "urn:glassdeck:v1:audio:MixerParams", "urn:glassdeck:v1:audio:MixerResult"),
    spec("set_volume", Risk::Benign, "urn:glassdeck:v1:audio:SetVolumeParams", "urn:glassdeck:v1:audio:Ok"),
    spec("set_mute", Risk::Benign, "urn:glassdeck:v1:audio:SetMuteParams", "urn:glassdeck:v1:audio:Ok"),
    spec("set_default", Risk::Consequential, "urn:glassdeck:v1:audio:SetDefaultParams", "urn:glassdeck:v1:audio:Ok"),
    spec("app_volume", Risk::Benign, "urn:glassdeck:v1:audio:AppVolumeParams", "urn:glassdeck:v1:audio:Ok"),
    spec("stream_set", Risk::Benign, "urn:glassdeck:v1:audio:StreamSetParams", "urn:glassdeck:v1:audio:Ok"),
    spec("move_stream", Risk::Consequential, "urn:glassdeck:v1:audio:MoveStreamParams", "urn:glassdeck:v1:audio:Ok"),
];

static TOPICS: &[TopicSpec] = &[
    TopicSpec { name: "mixer", scope: "audio", schema: "urn:glassdeck:v1:audio:MixerEvent", min_interval_ms: 1000 },
    TopicSpec { name: "levels", scope: "audio", schema: "urn:glassdeck:v1:audio:LevelsEvent", min_interval_ms: 50 },
];

/// What the module needs from PipeWire. The real one runs pw-dump and wpctl;
/// tests use a fake.
#[async_trait]
pub trait Backend: Send + Sync {
    /// `pw-dump` output.
    async fn dump(&self) -> Result<String, String>;
    /// Runs `wpctl` with these arguments.
    async fn wpctl(&self, args: &[String]) -> Result<(), String>;
    /// Runs `pw-metadata` with these arguments.
    async fn metadata(&self, args: &[String]) -> Result<(), String>;
}

/// pw-dump and wpctl from PATH.
pub struct Commands;

async fn run(cmd: &str, args: &[String]) -> Result<String, String> {
    let out = tokio::time::timeout(
        Duration::from_secs(5),
        tokio::process::Command::new(cmd).args(args).kill_on_drop(true).output(),
    )
    .await
    .map_err(|_| format!("{cmd} didn't answer in time"))?
    .map_err(|e| format!("can't run {cmd}: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

#[async_trait]
impl Backend for Commands {
    async fn dump(&self) -> Result<String, String> {
        run("pw-dump", &[]).await
    }
    async fn wpctl(&self, args: &[String]) -> Result<(), String> {
        run("wpctl", args).await.map(|_| ())
    }
    async fn metadata(&self, args: &[String]) -> Result<(), String> {
        run("pw-metadata", args).await.map(|_| ())
    }
}

pub struct AudioModule {
    backend: Arc<dyn Backend>,
    meter: Arc<dyn meter::Meter>,
}

fn vol_arg(pct: f64) -> String {
    format!("{:.4}", (pct.clamp(0.0, 150.0)) / 100.0)
}

impl AudioModule {
    pub fn new(backend: Arc<dyn Backend>) -> Self {
        Self { backend, meter: Arc::new(meter::PwCat) }
    }

    /// Reads levels from `meter` instead of pw-cat (tests).
    pub fn with_meter(mut self, meter: Arc<dyn meter::Meter>) -> Self {
        self.meter = meter;
        self
    }

    /// Live peaks for every output and input, one event per interval:
    /// `{ levels: [{ id, peak, db }] }`, peak null when the device sent nothing.
    async fn levels(&self, ctx: &CallCtx, params: &Value) -> Result<BoxStream<'static, Value>, RpcError> {
        let every =
            Duration::from_millis(params.get("interval_ms").and_then(Value::as_u64).unwrap_or(100).clamp(50, 2000));
        let m = Self::graph(self.backend.as_ref()).await?;
        let mut targets: Vec<(u32, String, bool)> =
            m.outputs.iter().map(|d| (d.id, d.node_name.clone(), true)).collect();
        targets.extend(m.inputs.iter().map(|d| (d.id, d.node_name.clone(), false)));
        if let Some(want) = params.get("ids").and_then(Value::as_array) {
            let want: Vec<u64> = want.iter().filter_map(Value::as_u64).collect();
            targets.retain(|t| want.contains(&u64::from(t.0)));
        }
        targets.truncate(meter::MAX_METERS);
        if targets.is_empty() {
            return Err(RpcError::not_found("There's no sound device to measure."));
        }
        let ids: Vec<u32> = targets.iter().map(|t| t.0).collect();
        let caps = Arc::new(meter::Captures::start(self.meter.as_ref(), &targets).await);
        let cancel = ctx.cancel.clone();
        let s = futures::stream::unfold((caps, ids), move |(caps, ids)| {
            let cancel = cancel.clone();
            async move {
                tokio::select! {
                    biased;
                    _ = cancel.cancelled() => return None,
                    _ = tokio::time::sleep(every) => {}
                }
                let levels: Vec<Value> = caps
                    .take(&ids)
                    .into_iter()
                    .map(|(id, p)| match p {
                        Some(p) => json!({ "id": id, "peak": (f64::from(p) * 1000.0).round() / 1000.0, "db": (meter::db(p) * 10.0).round() / 10.0 }),
                        None => json!({ "id": id, "peak": null, "db": null }),
                    })
                    .collect();
                Some((json!({ "levels": levels }), (caps, ids)))
            }
        });
        Ok(s.boxed())
    }

    async fn graph(b: &dyn Backend) -> Result<pw::Mixer, RpcError> {
        let text = b.dump().await.map_err(|e| RpcError::backend(format!("Can't read PipeWire: {e}")))?;
        pw::mixer(&text).map_err(|e| RpcError::backend(format!("PipeWire's answer didn't parse: {e}")))
    }

    async fn wpctl(&self, args: Vec<String>) -> Result<(), RpcError> {
        self.backend.wpctl(&args).await.map_err(|e| RpcError::backend(format!("PipeWire refused: {e}")))
    }

    /// A device id the mixer listed; anything else is not_found.
    async fn device(&self, params: &Value) -> Result<u32, RpcError> {
        let id = params
            .get("id")
            .and_then(Value::as_u64)
            .and_then(|i| u32::try_from(i).ok())
            .ok_or_else(|| RpcError::invalid_params("/id", "id is required."))?;
        let m = Self::graph(self.backend.as_ref()).await?;
        if m.outputs.iter().chain(&m.inputs).any(|d| d.id == id) {
            Ok(id)
        } else {
            Err(RpcError::not_found("That audio device is gone. Refresh the mixer."))
        }
    }

    async fn call_inner(&self, method: &str, p: &Value) -> Result<Value, RpcError> {
        let ok = json!({ "ok": true });
        match method {
            "mixer" => Ok(Self::graph(self.backend.as_ref()).await?.to_json()),
            "set_volume" => {
                let id = self.device(p).await?;
                let pct = p
                    .get("volume_pct")
                    .and_then(Value::as_f64)
                    .ok_or_else(|| RpcError::invalid_params("/volume_pct", "volume_pct is required."))?;
                self.wpctl(vec!["set-volume".into(), "--limit".into(), "1.5".into(), id.to_string(), vol_arg(pct)])
                    .await?;
                Ok(ok)
            }
            "set_mute" => {
                let id = self.device(p).await?;
                let muted = p
                    .get("muted")
                    .and_then(Value::as_bool)
                    .ok_or_else(|| RpcError::invalid_params("/muted", "muted is required."))?;
                self.wpctl(vec!["set-mute".into(), id.to_string(), if muted { "1" } else { "0" }.into()]).await?;
                Ok(ok)
            }
            "set_default" => {
                let id = self.device(p).await?;
                self.wpctl(vec!["set-default".into(), id.to_string()]).await?;
                Ok(ok)
            }
            "stream_set" => {
                let id = p
                    .get("id")
                    .and_then(Value::as_u64)
                    .and_then(|i| u32::try_from(i).ok())
                    .ok_or_else(|| RpcError::invalid_params("/id", "id is required."))?;
                let vol = p.get("volume_pct").and_then(Value::as_f64);
                let muted = p.get("muted").and_then(Value::as_bool);
                if vol.is_none() && muted.is_none() {
                    return Err(RpcError::invalid_params("/", "Give volume_pct, muted or both."));
                }
                let m = Self::graph(self.backend.as_ref()).await?;
                if !m.streams.iter().any(|s| s.id == id) {
                    return Err(RpcError::not_found("That stream has ended. Refresh the mixer."));
                }
                if let Some(v) = vol {
                    self.wpctl(vec!["set-volume".into(), "--limit".into(), "1.5".into(), id.to_string(), vol_arg(v)])
                        .await?;
                }
                if let Some(mu) = muted {
                    self.wpctl(vec!["set-mute".into(), id.to_string(), if mu { "1" } else { "0" }.into()]).await?;
                }
                Ok(ok)
            }
            "move_stream" => {
                let num = |k: &str| {
                    p.get(k)
                        .and_then(Value::as_u64)
                        .and_then(|i| u32::try_from(i).ok())
                        .ok_or_else(|| RpcError::invalid_params(format!("/{k}"), format!("{k} is required.")))
                };
                let (id, dev) = (num("id")?, num("device")?);
                let m = Self::graph(self.backend.as_ref()).await?;
                let st = m
                    .streams
                    .iter()
                    .find(|s| s.id == id)
                    .ok_or_else(|| RpcError::not_found("That stream has ended. Refresh the mixer."))?;
                // a playback stream goes to an output, a recording takes an input
                let pool = if st.record { &m.inputs } else { &m.outputs };
                let target = pool.iter().find(|d| d.id == dev).ok_or_else(|| {
                    RpcError::not_found(if st.record {
                        "That input is gone, or isn't an input. Refresh the mixer."
                    } else {
                        "That output is gone, or isn't an output. Refresh the mixer."
                    })
                })?;
                self.backend
                    .metadata(&[id.to_string(), "target.object".into(), target.node_name.clone()])
                    .await
                    .map_err(|e| RpcError::backend(format!("PipeWire refused: {e}")))?;
                Ok(ok)
            }
            "app_volume" => {
                let app = p
                    .get("app")
                    .and_then(Value::as_str)
                    .ok_or_else(|| RpcError::invalid_params("/app", "app is required."))?;
                let record = p.get("kind").and_then(Value::as_str) == Some("record");
                let vol = p.get("volume_pct").and_then(Value::as_f64);
                let muted = p.get("muted").and_then(Value::as_bool);
                if vol.is_none() && muted.is_none() {
                    return Err(RpcError::invalid_params("/", "Give volume_pct, muted or both."));
                }
                let m = Self::graph(self.backend.as_ref()).await?;
                let ids: Vec<u32> =
                    m.streams.iter().filter(|s| s.app == app && s.record == record).map(|s| s.id).collect();
                if ids.is_empty() {
                    return Err(RpcError::not_found(format!("{app} isn't playing any sound now.")));
                }
                for id in ids {
                    if let Some(v) = vol {
                        self.wpctl(vec![
                            "set-volume".into(),
                            "--limit".into(),
                            "1.5".into(),
                            id.to_string(),
                            vol_arg(v),
                        ])
                        .await?;
                    }
                    if let Some(mu) = muted {
                        self.wpctl(vec!["set-mute".into(), id.to_string(), if mu { "1" } else { "0" }.into()]).await?;
                    }
                }
                Ok(ok)
            }
            _ => Err(RpcError::method_not_found()),
        }
    }
}

#[async_trait]
impl Module for AudioModule {
    fn id(&self) -> &'static str {
        "audio"
    }

    async fn probe(&self, _host: &Host) -> Vec<Capability> {
        let ops = &["mixer", "set_volume", "set_mute", "set_default", "app_volume", "stream_set", "move_stream"];
        vec![match Self::graph(self.backend.as_ref()).await {
            Ok(m) if m.outputs.is_empty() && m.inputs.is_empty() => Capability::available("audio.mixer", 1, ops)
                .with_status(CapStatus::Degraded, "PipeWire is running but shows no sound devices."),
            Ok(_) => Capability::available("audio.mixer", 1, ops),
            Err(e) => Capability::available("audio.mixer", 1, &[]).with_status(CapStatus::Unsupported, e.message),
        }]
    }

    fn methods(&self) -> &'static [MethodSpec] {
        METHODS
    }

    fn topics(&self) -> &'static [TopicSpec] {
        TOPICS
    }

    async fn call(&self, _ctx: &CallCtx, method: &str, params: Value) -> Result<Value, RpcError> {
        self.call_inner(method, &params).await
    }

    async fn subscribe(
        &self,
        ctx: &CallCtx,
        topic: &str,
        params: Value,
    ) -> Result<BoxStream<'static, Value>, RpcError> {
        if topic == "levels" {
            return self.levels(ctx, &params).await;
        }
        if topic != "mixer" {
            return Err(RpcError::method_not_found());
        }
        let every = Duration::from_millis(
            params.get("interval_ms").and_then(Value::as_u64).unwrap_or(1500).clamp(1000, 60_000),
        );
        let b = self.backend.clone();
        let cancel = ctx.cancel.clone();
        // poll and push only changes; the first reading goes out at once
        let stream = futures::stream::unfold((b, None::<Value>), move |(b, last)| {
            let cancel = cancel.clone();
            async move {
                loop {
                    if last.is_some() {
                        tokio::select! {
                            biased;
                            _ = cancel.cancelled() => return None,
                            _ = tokio::time::sleep(every) => {}
                        }
                    } else if cancel.is_cancelled() {
                        return None;
                    }
                    let Ok(m) = Self::graph(b.as_ref()).await else {
                        // PipeWire restarting: try again next tick
                        if last.is_none() {
                            tokio::select! {
                                biased;
                                _ = cancel.cancelled() => return None,
                                _ = tokio::time::sleep(every) => {}
                            }
                        }
                        continue;
                    };
                    let ev = m.to_json();
                    if last.as_ref() != Some(&ev) {
                        return Some((ev.clone(), (b, Some(ev))));
                    }
                }
            }
        });
        Ok(stream.boxed())
    }
}
