//! GlassDeck `soundboard` module: pads that play sound files on the host.
//!
//! The board is a folder of sound files (default `~/.local/share/glassdeck/sounds`)
//! plus `board.json` beside them for names, colours, per-pad volume, order and
//! the master volume. Files dropped into the folder by hand show up as pads.
//!
//! - `soundboard.list`, `play` (toggles), `stop`, `update`, `set_volume`.
//! - `soundboard.delete` moves the file to the desktop's trash (`gio trash`).
//! - topic `soundboard.playing`: what's playing and how far in.
//! - `soundboard.upload_token {name, bytes, format}`: a one-time PUT; the body
//!   must really be that audio format, then it becomes a pad named `name`.
//!
//! Playback is `pw-play` (libsndfile: wav, flac, ogg, mp3) or `ffplay` for m4a,
//! as fixed argument lists. Schemas: `protocol/v1/soundboard.schema.json`.

pub mod board;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use futures::stream::{BoxStream, StreamExt};
use gd_core::{
    CallCtx, CapStatus, Capability, Host, MethodSpec, Module, ReleaseReason, Risk, RpcError, TopicSpec, async_trait,
};
use serde_json::{Value, json};
use tokio::sync::Mutex;

/// This module's schema bundle, for `SchemaStore::add_bundle`.
pub const SCHEMAS: &str = include_str!("../../../../protocol/v1/soundboard.schema.json");

/// Schema `$id` for one of this module's types, e.g. `schema_id("ListResult")`.
pub fn schema_id(name: &str) -> String {
    format!("urn:glassdeck:v1:soundboard:{name}")
}

/// The module as glassdeckd registers it: the default sounds folder, pw-play/ffplay.
pub fn module() -> Arc<dyn Module> {
    Arc::new(SoundboardModule::new(Sources::default()))
}

/// The schema's limit for one upload.
const MAX_UPLOAD: u64 = 8 * 1024 * 1024;

const fn spec(name: &'static str, risk: Risk, params: &'static str, result: &'static str) -> MethodSpec {
    MethodSpec { name, scope: "audio", risk, params_schema: params, result_schema: result }
}

static METHODS: &[MethodSpec] = &[
    spec("list", Risk::Read, "urn:glassdeck:v1:soundboard:ListParams", "urn:glassdeck:v1:soundboard:ListResult"),
    spec("play", Risk::Benign, "urn:glassdeck:v1:soundboard:PlayParams", "urn:glassdeck:v1:soundboard:PlayResult"),
    spec("stop", Risk::Benign, "urn:glassdeck:v1:soundboard:StopParams", "urn:glassdeck:v1:soundboard:Ok"),
    spec("update", Risk::Benign, "urn:glassdeck:v1:soundboard:UpdateParams", "urn:glassdeck:v1:soundboard:Ok"),
    spec("set_volume", Risk::Benign, "urn:glassdeck:v1:soundboard:SetVolumeParams", "urn:glassdeck:v1:soundboard:Ok"),
    spec("delete", Risk::Consequential, "urn:glassdeck:v1:soundboard:DeleteParams", "urn:glassdeck:v1:soundboard:Ok"),
    spec(
        "upload_token",
        Risk::Benign,
        "urn:glassdeck:v1:soundboard:UploadTokenParams",
        "urn:glassdeck:v1:soundboard:UploadTokenResult",
    ),
];

static TOPICS: &[TopicSpec] = &[TopicSpec {
    name: "playing",
    scope: "audio",
    schema: "urn:glassdeck:v1:soundboard:PlayingEvent",
    min_interval_ms: 250,
}];

/// What to run. `{file}` and `{volume}` (0.0–1.0) are substituted per argument.
#[derive(Debug, Clone)]
pub struct Sources {
    pub dir: PathBuf,
    pub player: Vec<String>,
    /// For m4a, which libsndfile can't read. `{volume}` here is 0–100.
    pub player_m4a: Option<Vec<String>>,
    /// Prints a file's duration in seconds; None leaves lengths null.
    pub probe_length: Option<Vec<String>>,
    /// Moves a file to the trash.
    pub trash: Vec<String>,
}

fn argv(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

impl Default for Sources {
    fn default() -> Self {
        let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
        let data = std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .unwrap_or_else(|| home.join(".local/share"));
        Self {
            dir: data.join("glassdeck/sounds"),
            player: argv(&["pw-play", "--volume", "{volume}", "{file}"]),
            player_m4a: Some(argv(&[
                "ffplay",
                "-nodisp",
                "-autoexit",
                "-loglevel",
                "quiet",
                "-volume",
                "{volume}",
                "{file}",
            ])),
            probe_length: Some(argv(&[
                "ffprobe",
                "-v",
                "error",
                "-show_entries",
                "format=duration",
                "-of",
                "csv=p=0",
                "{file}",
            ])),
            trash: argv(&["gio", "trash", "{file}"]),
        }
    }
}

fn fill(template: &[String], file: &std::path::Path, volume: &str) -> Vec<std::ffi::OsString> {
    template
        .iter()
        .map(|a| if a == "{file}" { file.as_os_str().to_owned() } else { a.replace("{volume}", volume).into() })
        .collect()
}

struct Playing {
    child: tokio::process::Child,
    started: Instant,
    len_ms: Option<u64>,
}

pub struct SoundboardModule {
    src: Sources,
    playing: Arc<Mutex<HashMap<String, Playing>>>,
    lengths: Mutex<HashMap<(String, u64), Option<u64>>>,
}

impl SoundboardModule {
    pub fn new(src: Sources) -> Self {
        Self { src, playing: Arc::new(Mutex::new(HashMap::new())), lengths: Mutex::new(HashMap::new()) }
    }

    fn board(&self) -> Result<board::Board, RpcError> {
        // the folder is made on first use, whether or not a probe ran first
        std::fs::create_dir_all(&self.src.dir)
            .map_err(|e| RpcError::backend(format!("Can't make the sounds folder: {e}")))?;
        board::Board::load(&self.src.dir).map_err(|e| RpcError::backend(format!("Can't read the sounds folder: {e}")))
    }

    fn save(&self, b: &board::Board) -> Result<(), RpcError> {
        b.save(&self.src.dir).map_err(|e| RpcError::backend(format!("Can't save the board: {e}")))
    }

    async fn run(argv: &[std::ffi::OsString]) -> Result<String, String> {
        let (cmd, args) = argv.split_first().ok_or("no command")?;
        let out = tokio::time::timeout(
            Duration::from_secs(10),
            tokio::process::Command::new(cmd).args(args).kill_on_drop(true).output(),
        )
        .await
        .map_err(|_| "timed out".to_string())?
        .map_err(|e| e.to_string())?;
        if out.status.success() {
            Ok(String::from_utf8_lossy(&out.stdout).into_owned())
        } else {
            Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
        }
    }

    async fn length_ms(&self, id: &str, bytes: u64) -> Option<u64> {
        let key = (id.to_string(), bytes);
        if let Some(v) = self.lengths.lock().await.get(&key) {
            return *v;
        }
        let path = self.src.dir.join(id);
        let v = match board::wav_length_ms(&path) {
            Some(ms) => Some(ms),
            None => match &self.src.probe_length {
                Some(t) => Self::run(&fill(t, &path, ""))
                    .await
                    .ok()
                    .and_then(|s| s.trim().parse::<f64>().ok())
                    .map(|s| (s * 1000.0).round() as u64),
                None => None,
            },
        };
        self.lengths.lock().await.insert(key, v);
        v
    }

    /// Drops finished players.
    async fn reap(&self) {
        let mut p = self.playing.lock().await;
        p.retain(|_, pl| matches!(pl.child.try_wait(), Ok(None)));
    }

    async fn list(&self) -> Result<Value, RpcError> {
        let b = self.board()?;
        let mut items = Vec::new();
        for it in &b.items {
            let len = self.length_ms(&it.id, it.bytes).await;
            items.push(json!({
                "id": it.id,
                "name": it.name,
                "volume_pct": it.volume_pct,
                "color": it.color,
                "bytes": it.bytes,
                "length_ms": len,
            }));
        }
        Ok(json!({ "volume_pct": b.volume_pct, "folder": self.src.dir.to_string_lossy(), "items": items }))
    }

    fn id_of(params: &Value) -> Result<String, RpcError> {
        let id = params.get("id").and_then(Value::as_str).unwrap_or("");
        if board::valid_id(id) {
            Ok(id.to_string())
        } else {
            Err(RpcError::invalid_params("/id", "That isn't a sound id."))
        }
    }

    async fn play(&self, id: String) -> Result<Value, RpcError> {
        self.reap().await;
        if let Some(mut pl) = self.playing.lock().await.remove(&id) {
            let _ = pl.child.start_kill();
            return Ok(json!({ "playing": false }));
        }
        let b = self.board()?;
        let it = b.items.iter().find(|i| i.id == id).ok_or_else(|| RpcError::not_found("That sound is gone."))?;
        let path = self.src.dir.join(&it.id);
        let gain = (b.volume_pct / 100.0) * (it.volume_pct / 100.0);
        let m4a = it.id.to_lowercase().ends_with(".m4a");
        let args = match (m4a, &self.src.player_m4a) {
            (true, Some(t)) => fill(t, &path, &format!("{}", (gain * 100.0).round() as u32)),
            (true, None) => {
                return Err(RpcError::unsupported("soundboard", "m4a needs ffplay, which isn't installed."));
            }
            (false, _) => fill(&self.src.player, &path, &format!("{gain:.3}")),
        };
        let (cmd, rest) = args.split_first().ok_or_else(|| RpcError::backend("No player is set."))?;
        let child = tokio::process::Command::new(cmd)
            .args(rest)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| RpcError::backend(format!("Can't start the player: {e}")))?;
        let len_ms = self.length_ms(&it.id, it.bytes).await;
        self.playing.lock().await.insert(id, Playing { child, started: Instant::now(), len_ms });
        Ok(json!({ "playing": true }))
    }

    async fn stop(&self, id: Option<String>) {
        let mut p = self.playing.lock().await;
        let ids: Vec<String> = match id {
            Some(i) => vec![i],
            None => p.keys().cloned().collect(),
        };
        for i in ids {
            if let Some(mut pl) = p.remove(&i) {
                let _ = pl.child.start_kill();
                let _ = pl.child.wait().await;
            }
        }
    }

    async fn playing_event(playing: &Mutex<HashMap<String, Playing>>) -> Value {
        let mut p = playing.lock().await;
        p.retain(|_, pl| matches!(pl.child.try_wait(), Ok(None)));
        let mut rows: Vec<(String, u64, Option<u64>)> =
            p.iter().map(|(id, pl)| (id.clone(), pl.started.elapsed().as_millis() as u64, pl.len_ms)).collect();
        rows.sort();
        json!({ "playing": rows.into_iter().map(|(id, pos, len)| json!({"id": id, "pos_ms": len.map_or(pos, |l| pos.min(l)), "len_ms": len})).collect::<Vec<_>>() })
    }

    /// Hands out a PUT token; the body becomes a new pad once it checks out as audio.
    fn upload_token(
        &self,
        blobs: &dyn gd_core::blob::Blobs,
        device: &gd_core::DeviceId,
        p: &Value,
    ) -> Result<Value, RpcError> {
        let name = p.get("name").and_then(Value::as_str).unwrap_or("").to_string();
        let format = p.get("format").and_then(Value::as_str).unwrap_or("").to_string();
        if !board::AUDIO.contains(&format.as_str()) {
            return Err(RpcError::invalid_params("/format", "That isn't a sound format the board plays."));
        }
        let bytes = p
            .get("bytes")
            .and_then(Value::as_u64)
            .filter(|b| (1..=MAX_UPLOAD).contains(b))
            .ok_or_else(|| RpcError::invalid_params("/bytes", "A sound can be at most 8 MB."))?;
        let dir = self.src.dir.clone();
        let done: gd_core::blob::BlobSink = Box::new(move |data: Vec<u8>| {
            Box::pin(async move {
                if !board::sniff(&format, &data) {
                    return Err(format!("That file isn't a real {format} file."));
                }
                std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
                let file = board::upload_name(&dir, &name, &format);
                let tmp = dir.join(format!(".upload-{file}.part"));
                std::fs::write(&tmp, &data).map_err(|e| e.to_string())?;
                std::fs::rename(&tmp, dir.join(&file)).map_err(|e| e.to_string())?;
                let mut b = board::Board::load(&dir).map_err(|e| e.to_string())?;
                if let Some(it) = b.items.iter_mut().find(|i| i.id == file) {
                    it.name = name.trim().chars().take(200).collect::<String>();
                    if it.name.is_empty() {
                        it.name = board::default_name(&file);
                    }
                }
                b.save(&dir).map_err(|e| e.to_string())
            })
        });
        let t = blobs.accept(device, bytes, done)?;
        Ok(json!({ "path": t.path, "expires_s": t.expires_s }))
    }

    async fn call_inner(&self, method: &str, p: &Value) -> Result<Value, RpcError> {
        let ok = json!({ "ok": true });
        match method {
            "list" => self.list().await,
            "play" => self.play(Self::id_of(p)?).await,
            "stop" => {
                let id = if p.get("id").is_some() { Some(Self::id_of(p)?) } else { None };
                self.stop(id).await;
                Ok(ok)
            }
            "update" => {
                let id = Self::id_of(p)?;
                let mut b = self.board()?;
                b.update(&id, p).map_err(RpcError::not_found)?;
                self.save(&b)?;
                Ok(ok)
            }
            "set_volume" => {
                let v = p
                    .get("volume_pct")
                    .and_then(Value::as_f64)
                    .ok_or_else(|| RpcError::invalid_params("/volume_pct", "volume_pct is required."))?;
                let mut b = self.board()?;
                b.volume_pct = v.clamp(0.0, 100.0);
                self.save(&b)?;
                Ok(ok)
            }
            "delete" => {
                let id = Self::id_of(p)?;
                let mut b = self.board()?;
                if !b.items.iter().any(|i| i.id == id) {
                    return Err(RpcError::not_found("That sound is gone."));
                }
                self.stop(Some(id.clone())).await;
                Self::run(&fill(&self.src.trash, &self.src.dir.join(&id), ""))
                    .await
                    .map_err(|e| RpcError::backend(format!("Couldn't move it to the trash: {e}")))?;
                b.items.retain(|i| i.id != id);
                self.save(&b)?;
                Ok(ok)
            }
            "upload_token" => Err(RpcError::unsupported("soundboard.upload", "This agent has no file transfer.")),
            _ => Err(RpcError::method_not_found()),
        }
    }
}

#[async_trait]
impl Module for SoundboardModule {
    fn id(&self) -> &'static str {
        "soundboard"
    }

    async fn probe(&self, _host: &Host) -> Vec<Capability> {
        let _ = std::fs::create_dir_all(&self.src.dir);
        let board = match self.board() {
            Ok(_) => Capability::available(
                "soundboard",
                1,
                &["list", "play", "stop", "update", "set_volume", "delete", "playing"],
            ),
            Err(e) => Capability::available("soundboard", 1, &[]).with_status(CapStatus::Unsupported, e.message),
        };
        vec![board, Capability::available("soundboard.upload", 1, &["upload_token"])]
    }

    fn methods(&self) -> &'static [MethodSpec] {
        METHODS
    }

    fn topics(&self) -> &'static [TopicSpec] {
        TOPICS
    }

    async fn call(&self, ctx: &CallCtx, method: &str, params: Value) -> Result<Value, RpcError> {
        if method == "upload_token"
            && let Some(blobs) = &ctx.blobs
        {
            return self.upload_token(blobs.as_ref(), &ctx.device, &params);
        }
        self.call_inner(method, &params).await
    }

    async fn subscribe(
        &self,
        ctx: &CallCtx,
        topic: &str,
        _params: Value,
    ) -> Result<BoxStream<'static, Value>, RpcError> {
        if topic != "playing" {
            return Err(RpcError::method_not_found());
        }
        let playing = self.playing.clone();
        let cancel = ctx.cancel.clone();
        // pushes on change, and 4 times a second while something plays (positions move)
        let stream = futures::stream::unfold((playing, None::<Value>), move |(playing, last)| {
            let cancel = cancel.clone();
            async move {
                loop {
                    if last.is_some() {
                        tokio::select! {
                            biased;
                            _ = cancel.cancelled() => return None,
                            _ = tokio::time::sleep(Duration::from_millis(250)) => {}
                        }
                    } else if cancel.is_cancelled() {
                        return None;
                    }
                    let ev = Self::playing_event(&playing).await;
                    if last.as_ref() != Some(&ev) {
                        return Some((ev.clone(), (playing, Some(ev))));
                    }
                }
            }
        });
        Ok(stream.boxed())
    }

    async fn release(&self, reason: ReleaseReason) {
        // sounds keep playing if the deck drops off Wi-Fi; they stop when the agent does
        if matches!(reason, ReleaseReason::Shutdown) {
            self.stop(None).await;
        }
    }
}
