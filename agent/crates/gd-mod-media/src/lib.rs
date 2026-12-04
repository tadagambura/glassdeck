//! GlassDeck `media` module: MPRIS media players on the session bus.
//!
//! - `media.players`: every player with what it's playing, and which is active.
//! - `media.play_pause` / `next` / `prev`: on the named player, or the active one.
//! - topic `media.now_playing`: the active player, pushed when it changes.
//!
//! Album art (`art`) is a one-time download of a local image file the player
//! names (anything else, such as a file that isn't an image, is null), and
//! `art_url` passes https:// artwork on for the deck to fetch itself.
//! Schemas: `protocol/v1/media.schema.json`.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::stream::{BoxStream, StreamExt};
use gd_core::{CallCtx, CapStatus, Capability, Host, MethodSpec, Module, Risk, RpcError, TopicSpec, async_trait};
use serde_json::{Value, json};

/// This module's schema bundle, for `SchemaStore::add_bundle`.
pub const SCHEMAS: &str = include_str!("../../../../protocol/v1/media.schema.json");

/// Schema `$id` for one of this module's types, e.g. `schema_id("PlayersResult")`.
pub fn schema_id(name: &str) -> String {
    format!("urn:glassdeck:v1:media:{name}")
}

/// The module as glassdeckd registers it. It uses the Host's session bus,
/// which it picks up at the first probe.
pub fn module() -> Arc<dyn Module> {
    Arc::new(MediaModule::new(None))
}

const fn control(name: &'static str) -> MethodSpec {
    MethodSpec {
        name,
        scope: "media",
        risk: Risk::Benign,
        params_schema: "urn:glassdeck:v1:media:ControlParams",
        result_schema: "urn:glassdeck:v1:media:Ok",
    }
}

static METHODS: &[MethodSpec] = &[
    MethodSpec {
        name: "players",
        scope: "media",
        risk: Risk::Read,
        params_schema: "urn:glassdeck:v1:media:PlayersParams",
        result_schema: "urn:glassdeck:v1:media:PlayersResult",
    },
    control("play_pause"),
    control("next"),
    control("prev"),
];

static TOPICS: &[TopicSpec] = &[TopicSpec {
    name: "now_playing",
    scope: "media",
    schema: "urn:glassdeck:v1:media:NowPlayingEvent",
    min_interval_ms: 1000,
}];

const PREFIX: &str = "org.mpris.MediaPlayer2.";

/// What one MPRIS player reports.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PlayerState {
    /// Identity, e.g. "Spotify".
    pub identity: Option<String>,
    /// PlaybackStatus: "Playing", "Paused" or "Stopped".
    pub status: String,
    pub can_play: bool,
    pub can_pause: bool,
    pub can_next: bool,
    pub can_prev: bool,
    pub title: Option<String>,
    pub artists: Vec<String>,
    pub album: Option<String>,
    pub length_us: Option<i64>,
    pub position_us: Option<i64>,
    /// mpris:artUrl as the player gave it (file:// or https://).
    pub art_url: Option<String>,
}

/// What the module needs from the session bus. The real one is MPRIS over
/// D-Bus; tests use a fake.
#[async_trait]
pub trait Backend: Send + Sync {
    /// Player ids: bus names without `org.mpris.MediaPlayer2.`.
    async fn players(&self) -> Result<Vec<String>, String>;
    async fn state(&self, id: &str) -> Result<PlayerState, String>;
    /// "PlayPause", "Next" or "Previous".
    async fn send(&self, id: &str, method: &str) -> Result<(), String>;
}

/// MPRIS on a session bus connection.
pub struct Mpris(pub zbus::Connection);

const PLAYER_IFACE: &str = "org.mpris.MediaPlayer2.Player";
const PATH: &str = "/org/mpris/MediaPlayer2";

impl Mpris {
    async fn get_all(&self, dest: &str, iface: &str) -> Result<HashMap<String, zbus::OwnedVariant>, String> {
        let reply = self
            .0
            .call_method(Some(dest), PATH, Some("org.freedesktop.DBus.Properties"), "GetAll", &(iface,))
            .await
            .map_err(|e| e.to_string())?;
        reply.body().deserialize().map_err(|e| e.to_string())
    }
}

fn s(v: Option<&zbus::OwnedVariant>) -> Option<String> {
    v.and_then(|v| v.try_clone().ok()).and_then(|v| String::try_from(v).ok()).filter(|x| !x.is_empty())
}

fn b(v: Option<&zbus::OwnedVariant>) -> bool {
    v.and_then(|v| bool::try_from(v).ok()).unwrap_or(false)
}

fn i(v: Option<&zbus::OwnedVariant>) -> Option<i64> {
    let v = v?;
    i64::try_from(v).ok().or_else(|| u64::try_from(v).ok().and_then(|u| i64::try_from(u).ok()))
}

#[async_trait]
impl Backend for Mpris {
    async fn players(&self) -> Result<Vec<String>, String> {
        let reply = self
            .0
            .call_method(
                Some("org.freedesktop.DBus"),
                "/org/freedesktop/DBus",
                Some("org.freedesktop.DBus"),
                "ListNames",
                &(),
            )
            .await
            .map_err(|e| e.to_string())?;
        let names: Vec<String> = reply.body().deserialize().map_err(|e| e.to_string())?;
        let mut ids: Vec<String> = names
            .into_iter()
            .filter_map(|n| n.strip_prefix(PREFIX).map(str::to_string))
            // playerctld mirrors another player: listing it would show everything twice
            .filter(|id| id != "playerctld")
            .collect();
        ids.sort();
        Ok(ids)
    }

    async fn state(&self, id: &str) -> Result<PlayerState, String> {
        let dest = format!("{PREFIX}{id}");
        let p = self.get_all(&dest, PLAYER_IFACE).await?;
        let root = self.get_all(&dest, "org.mpris.MediaPlayer2").await.unwrap_or_default();
        let meta: HashMap<String, zbus::OwnedVariant> = p
            .get("Metadata")
            .and_then(|v| v.try_clone().ok())
            .and_then(|v| HashMap::try_from(v).ok())
            .unwrap_or_default();
        let artists = meta
            .get("xesam:artist")
            .and_then(|v| v.try_clone().ok())
            .and_then(|v| Vec::<String>::try_from(v).ok())
            .unwrap_or_default();
        Ok(PlayerState {
            identity: s(root.get("Identity")),
            status: s(p.get("PlaybackStatus")).unwrap_or_else(|| "Stopped".into()),
            can_play: b(p.get("CanPlay")),
            can_pause: b(p.get("CanPause")),
            can_next: b(p.get("CanGoNext")),
            can_prev: b(p.get("CanGoPrevious")),
            title: s(meta.get("xesam:title")),
            artists,
            album: s(meta.get("xesam:album")),
            length_us: i(meta.get("mpris:length")),
            position_us: i(p.get("Position")),
            art_url: s(meta.get("mpris:artUrl")),
        })
    }

    async fn send(&self, id: &str, method: &str) -> Result<(), String> {
        self.0
            .call_method(Some(format!("{PREFIX}{id}").as_str()), PATH, Some(PLAYER_IFACE), method, &())
            .await
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
}

/// The biggest artwork file served.
const MAX_ART: u64 = 8 * 1024 * 1024;

/// A file:// URL's path, percent-decoded; None for anything else.
pub fn art_path(url: &str) -> Option<std::path::PathBuf> {
    let rest = url.strip_prefix("file://")?;
    let rest = rest.strip_prefix("localhost").unwrap_or(rest);
    if !rest.starts_with('/') {
        return None;
    }
    let b = rest.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            let hex = std::str::from_utf8(&b[i + 1..i + 3]).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    let s = String::from_utf8(out).ok()?;
    (!s.contains('\0')).then(|| s.into())
}

/// The image type of `data` from its first bytes, if it is one.
pub fn image_mime(data: &[u8]) -> Option<&'static str> {
    let at = |i: usize, m: &[u8]| data.get(i..i + m.len()) == Some(m);
    if at(0, b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if at(0, b"\xFF\xD8\xFF") {
        Some("image/jpeg")
    } else if at(0, b"GIF8") {
        Some("image/gif")
    } else if at(0, b"RIFF") && at(8, b"WEBP") {
        Some("image/webp")
    } else {
        None
    }
}

/// A player's artwork, for a one-time download. Any app on the session bus can
/// set artUrl, so only a regular local file that really is an image is served:
/// never an arbitrary file a hostile player points at.
pub async fn art_token(blobs: &dyn gd_core::blob::Blobs, device: &gd_core::DeviceId, url: &str) -> Value {
    let Some(path) = art_path(url) else { return Value::Null };
    let ok = tokio::fs::metadata(&path).await.is_ok_and(|m| m.is_file() && m.len() <= MAX_ART);
    let data = if ok { tokio::fs::read(&path).await.ok() } else { None };
    let Some((mime, data)) = data.and_then(|d| image_mime(&d).map(|m| (m, d))) else { return Value::Null };
    match blobs.offer(device, mime, data) {
        Ok(t) => json!({ "path": t.path, "expires_s": t.expires_s }),
        Err(_) => Value::Null,
    }
}

/// One player as the schema has it; `art` is a blob token or null.
pub fn player_json(id: &str, st: &PlayerState, art: Value) -> Value {
    let status = match st.status.as_str() {
        "Playing" => "playing",
        "Paused" => "paused",
        _ => "stopped",
    };
    let ms = |us: Option<i64>| us.filter(|u| *u >= 0).map(|u| u / 1000);
    let name = st.identity.clone().unwrap_or_else(|| {
        let base = id.split('.').next().unwrap_or(id);
        let mut c = base.chars();
        c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_else(|| id.to_string())
    });
    json!({
        "id": id,
        "name": name,
        "status": status,
        "can_play_pause": st.can_play || st.can_pause,
        "can_next": st.can_next,
        "can_prev": st.can_prev,
        "title": st.title,
        "artist": (!st.artists.is_empty()).then(|| st.artists.join(", ")),
        "album": st.album,
        "length_ms": ms(st.length_us),
        "position_ms": ms(st.position_us),
        "art": art,
        // web artwork is passed on for the deck to fetch if it likes; the agent has no HTTP client
        "art_url": st.art_url.as_deref().filter(|u| u.starts_with("https://") && u.len() <= 2048),
    })
}

/// The active player: the first playing, else the first paused, else the first.
pub fn active(players: &[(String, PlayerState)]) -> Option<&str> {
    let by = |s: &str| players.iter().find(|(_, p)| p.status == s).map(|(id, _)| id.as_str());
    by("Playing").or_else(|| by("Paused")).or_else(|| players.first().map(|(id, _)| id.as_str()))
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 200 && id.chars().all(|c| c.is_ascii_alphanumeric() || "_.-".contains(c))
}

/// The topic's last artwork and the token made for it.
struct ArtCache {
    blobs: Option<Arc<dyn gd_core::blob::Blobs>>,
    device: gd_core::DeviceId,
    url: Option<String>,
    token: Value,
}

pub struct MediaModule {
    backend: Mutex<Option<Arc<dyn Backend>>>,
}

impl MediaModule {
    /// With `None`, the backend is the Host's session bus, taken at the first probe.
    pub fn new(backend: Option<Arc<dyn Backend>>) -> Self {
        Self { backend: Mutex::new(backend) }
    }

    fn backend(&self) -> Result<Arc<dyn Backend>, RpcError> {
        self.backend
            .lock()
            .ok()
            .and_then(|b| b.clone())
            .ok_or_else(|| RpcError::unsupported("media", "There's no desktop session bus, so no media players."))
    }

    /// Every player's state; a player that vanished mid-read is skipped.
    async fn all(b: &dyn Backend) -> Result<Vec<(String, PlayerState)>, RpcError> {
        let ids = b.players().await.map_err(|e| RpcError::backend(format!("Can't list media players: {e}")))?;
        let mut out = Vec::new();
        for id in ids {
            if let Ok(st) = b.state(&id).await {
                out.push((id, st));
            }
        }
        Ok(out)
    }

    /// The topic's event. A new art token is made only when the artwork
    /// changes (the deck fetches when `art.path` changes); a playing track is
    /// pushed every second and must not use up the device's tokens.
    async fn now_playing(b: &dyn Backend, art: &mut ArtCache) -> Value {
        let all = Self::all(b).await.unwrap_or_default();
        let Some((id, st)) = active(&all).and_then(|a| all.iter().find(|(id, _)| id == a)) else {
            return json!({ "player": null });
        };
        if art.url != st.art_url {
            art.url = st.art_url.clone();
            art.token = match (&art.blobs, &st.art_url) {
                (Some(blobs), Some(url)) => art_token(blobs.as_ref(), &art.device, url).await,
                _ => Value::Null,
            };
        }
        json!({ "player": player_json(id, st, art.token.clone()) })
    }
}

#[async_trait]
impl Module for MediaModule {
    fn id(&self) -> &'static str {
        "media"
    }

    #[cfg_attr(not(unix), allow(unused_variables))]
    async fn probe(&self, host: &Host) -> Vec<Capability> {
        #[cfg(unix)]
        if let (Ok(mut b), Some(bus)) = (self.backend.lock(), host.session_bus.clone())
            && b.is_none()
        {
            *b = Some(Arc::new(Mpris(bus)));
        }
        let c = Capability::available("media.mpris", 1, &["players", "play_pause", "next", "prev", "now_playing"]);
        vec![match self.backend() {
            Ok(_) => c,
            Err(_) => Capability::available("media.mpris", 1, &[])
                .with_status(CapStatus::Unsupported, "There's no desktop session bus."),
        }]
    }

    fn methods(&self) -> &'static [MethodSpec] {
        METHODS
    }

    fn topics(&self) -> &'static [TopicSpec] {
        TOPICS
    }

    async fn call(&self, ctx: &CallCtx, method: &str, params: Value) -> Result<Value, RpcError> {
        let b = self.backend()?;
        if method == "players" {
            let all = Self::all(b.as_ref()).await?;
            let active = active(&all).map(str::to_string);
            let mut players = Vec::new();
            for (id, st) in &all {
                let art = match (&ctx.blobs, &st.art_url) {
                    (Some(blobs), Some(url)) => art_token(blobs.as_ref(), &ctx.device, url).await,
                    _ => Value::Null,
                };
                players.push(player_json(id, st, art));
            }
            return Ok(json!({ "players": players, "active": active }));
        }
        let mpris = match method {
            "play_pause" => "PlayPause",
            "next" => "Next",
            "prev" => "Previous",
            _ => return Err(RpcError::method_not_found()),
        };
        let target = match params.get("player").and_then(Value::as_str) {
            Some(id) if valid_id(id) => id.to_string(),
            Some(_) => return Err(RpcError::invalid_params("/player", "That isn't a player id.")),
            None => {
                let all = Self::all(b.as_ref()).await?;
                active(&all).map(str::to_string).ok_or_else(|| RpcError::not_found("Nothing is playing on the PC."))?
            }
        };
        b.send(&target, mpris).await.map_err(|e| {
            if e.contains("ServiceUnknown") || e.contains("NameHasNoOwner") {
                RpcError::not_found("That player has closed.")
            } else {
                RpcError::backend(format!("The player didn't respond: {e}"))
            }
        })?;
        Ok(json!({ "ok": true }))
    }

    async fn subscribe(
        &self,
        ctx: &CallCtx,
        topic: &str,
        _params: Value,
    ) -> Result<BoxStream<'static, Value>, RpcError> {
        if topic != "now_playing" {
            return Err(RpcError::method_not_found());
        }
        let b = self.backend()?;
        let cancel = ctx.cancel.clone();
        let art = ArtCache { blobs: ctx.blobs.clone(), device: ctx.device.clone(), url: None, token: Value::Null };
        // poll once a second and push only changes; position moves while playing,
        // so a playing track is pushed every second
        let stream = futures::stream::unfold((b, None::<Value>, true, art), move |(b, last, first, mut art)| {
            let cancel = cancel.clone();
            async move {
                loop {
                    if !first || last.is_some() {
                        tokio::select! {
                            biased;
                            _ = cancel.cancelled() => return None,
                            _ = tokio::time::sleep(Duration::from_secs(1)) => {}
                        }
                    } else if cancel.is_cancelled() {
                        return None;
                    }
                    let ev = MediaModule::now_playing(b.as_ref(), &mut art).await;
                    if last.as_ref() != Some(&ev) {
                        return Some((ev.clone(), (b, Some(ev), false, art)));
                    }
                }
            }
        });
        Ok(stream.boxed())
    }
}
