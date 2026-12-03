#![allow(clippy::unwrap_used)]

//! The media module two ways: with a fake backend, and with the real MPRIS
//! code talking to a fake player on a private dbus-daemon this test starts
//! (the desktop's own session bus is never touched).

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::StreamExt;
use gd_core::*;
use gd_mod_media::{Backend, MediaModule, Mpris, PlayerState, SCHEMAS, schema_id};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

fn store() -> SchemaStore {
    let mut s = SchemaStore::new();
    s.add_bundle(&serde_json::from_str(SCHEMAS).unwrap()).unwrap();
    s
}

fn ctx() -> CallCtx {
    CallCtx { device: DeviceId("test".into()), session: SessionId(1), cancel: CancellationToken::new() }
}

fn host() -> Host {
    Host::without_buses(
        HostFacts {
            os: "linux".into(),
            os_version: None,
            hostname: "host".into(),
            desktop: DesktopFacts { kind: "gnome".into(), version: None, server: "wayland".into() },
        },
        Value::Null,
    )
}

// ---------------------------------------------------------------- fake backend

#[derive(Default)]
struct Fake {
    players: Mutex<Vec<(String, PlayerState)>>,
    sent: Mutex<Vec<String>>,
}

#[async_trait]
impl Backend for Fake {
    async fn players(&self) -> Result<Vec<String>, String> {
        Ok(self.players.lock().unwrap().iter().map(|(id, _)| id.clone()).collect())
    }
    async fn state(&self, id: &str) -> Result<PlayerState, String> {
        self.players.lock().unwrap().iter().find(|(i, _)| i == id).map(|(_, s)| s.clone()).ok_or("gone".into())
    }
    async fn send(&self, id: &str, method: &str) -> Result<(), String> {
        self.sent.lock().unwrap().push(format!("{id} {method}"));
        Ok(())
    }
}

fn st(status: &str, title: &str) -> PlayerState {
    PlayerState {
        identity: None,
        status: status.into(),
        can_play: true,
        can_pause: true,
        can_next: true,
        can_prev: false,
        title: Some(title.into()),
        artists: vec!["A".into(), "B".into()],
        album: None,
        length_us: Some(200_000_000),
        position_us: Some(1_500_000),
    }
}

#[tokio::test]
async fn players_and_controls_with_a_fake() {
    let f = Arc::new(Fake::default());
    *f.players.lock().unwrap() =
        vec![("firefox.instance_1_2".into(), st("Paused", "Video")), ("spotify".into(), st("Playing", "Song"))];
    let m = MediaModule::new(Some(f.clone()));
    let v = m.call(&ctx(), "players", json!({})).await.unwrap();
    store().check(&schema_id("PlayersResult"), &v).unwrap();
    assert_eq!(v["active"], "spotify", "a playing player beats a paused one");
    let sp = &v["players"][1];
    assert_eq!(sp["name"], "Spotify");
    assert_eq!(sp["artist"], "A, B");
    assert_eq!(sp["length_ms"], 200_000);
    assert_eq!(sp["position_ms"], 1500);
    assert_eq!(sp["art"], Value::Null);

    m.call(&ctx(), "next", json!({})).await.unwrap();
    m.call(&ctx(), "play_pause", json!({"player": "firefox.instance_1_2"})).await.unwrap();
    assert_eq!(*f.sent.lock().unwrap(), vec!["spotify Next", "firefox.instance_1_2 PlayPause"]);

    let e = m.call(&ctx(), "prev", json!({"player": "../x"})).await.unwrap_err();
    assert_eq!(e.code, error::INVALID_PARAMS);
}

#[tokio::test]
async fn nothing_playing() {
    let m = MediaModule::new(Some(Arc::new(Fake::default())));
    let v = m.call(&ctx(), "players", json!({})).await.unwrap();
    store().check(&schema_id("PlayersResult"), &v).unwrap();
    assert_eq!(v, json!({"players": [], "active": null}));
    assert_eq!(m.call(&ctx(), "next", json!({})).await.unwrap_err().code, error::NOT_FOUND);

    let c = ctx();
    let mut s = m.subscribe(&c, "now_playing", json!({})).await.unwrap();
    let first = tokio::time::timeout(Duration::from_secs(3), s.next()).await.unwrap().unwrap();
    store().check(&schema_id("NowPlayingEvent"), &first).unwrap();
    assert_eq!(first, json!({"player": null}));
    c.cancel.cancel();
    assert!(tokio::time::timeout(Duration::from_secs(3), s.next()).await.unwrap().is_none());
}

#[tokio::test]
async fn no_session_bus_is_unsupported() {
    let m = MediaModule::new(None);
    let caps = m.probe(&host()).await;
    assert_eq!(caps[0].status, CapStatus::Unsupported);
    assert_eq!(m.call(&ctx(), "players", json!({})).await.unwrap_err().code, error::UNSUPPORTED);
}

#[tokio::test]
async fn registers_with_the_router() {
    let dir = std::env::temp_dir().join(format!("gd-media-{}", std::process::id()));
    let mut r = Router::new(store(), AuditLog::new(dir.join("audit.jsonl")));
    r.register(gd_mod_media::module()).unwrap();
}

// ------------------------------------------- real MPRIS on a private bus

struct Root;

#[zbus::interface(name = "org.mpris.MediaPlayer2")]
impl Root {
    #[zbus(property)]
    fn identity(&self) -> String {
        "Test Player".into()
    }
}

struct Player {
    playing: bool,
    track: u32,
}

#[zbus::interface(name = "org.mpris.MediaPlayer2.Player")]
impl Player {
    fn play_pause(&mut self) {
        self.playing = !self.playing;
    }
    fn next(&mut self) {
        self.track += 1;
    }
    fn previous(&mut self) {
        self.track = self.track.saturating_sub(1);
    }
    #[zbus(property)]
    fn playback_status(&self) -> String {
        if self.playing { "Playing" } else { "Paused" }.into()
    }
    #[zbus(property)]
    fn can_play(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn can_pause(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn can_go_next(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn can_go_previous(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn position(&self) -> i64 {
        42_000_000
    }
    #[zbus(property)]
    fn metadata(&self) -> HashMap<String, zbus::OwnedVariant> {
        let mut m = HashMap::new();
        let mut put = |k: &str, v: zbus::Variant<'_>| {
            m.insert(k.to_string(), v.try_into().unwrap());
        };
        put("xesam:title", format!("Track {}", self.track).into());
        put("xesam:artist", vec!["Some Artist".to_string()].into());
        put("xesam:album", "Some Album".into());
        put("mpris:length", 180_000_000i64.into());
        m
    }
}

/// A private session bus, killed when dropped.
struct PrivateBus(std::process::Child, String);

impl Drop for PrivateBus {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn private_bus() -> Option<PrivateBus> {
    use std::io::BufRead;
    let mut child = std::process::Command::new("dbus-daemon")
        .args(["--session", "--nofork", "--print-address=1"])
        .stdout(std::process::Stdio::piped())
        .spawn()
        .ok()?;
    let mut line = String::new();
    std::io::BufReader::new(child.stdout.take()?).read_line(&mut line).ok()?;
    Some(PrivateBus(child, line.trim().to_string()))
}

#[tokio::test]
async fn real_mpris_code_against_a_fake_player() {
    let Some(bus) = private_bus() else {
        eprintln!("dbus-daemon isn't installed; skipping");
        return;
    };
    let _server = zbus::connection::Builder::address(bus.1.as_str())
        .name("org.mpris.MediaPlayer2.gdtest")
        .serve_at("/org/mpris/MediaPlayer2", Root)
        .serve_at("/org/mpris/MediaPlayer2", Player { playing: true, track: 1 })
        .build()
        .await
        .unwrap();
    let client = zbus::connection::Builder::address(bus.1.as_str()).build().await.unwrap();
    let m = MediaModule::new(Some(Arc::new(Mpris(client))));

    let v = m.call(&ctx(), "players", json!({})).await.unwrap();
    store().check(&schema_id("PlayersResult"), &v).unwrap();
    assert_eq!(v["active"], "gdtest");
    let p = &v["players"][0];
    assert_eq!(p["name"], "Test Player");
    assert_eq!(p["status"], "playing");
    assert_eq!(p["title"], "Track 1");
    assert_eq!(p["artist"], "Some Artist");
    assert_eq!(p["album"], "Some Album");
    assert_eq!(p["length_ms"], 180_000);
    assert_eq!(p["position_ms"], 42_000);

    m.call(&ctx(), "next", json!({})).await.unwrap();
    m.call(&ctx(), "play_pause", json!({"player": "gdtest"})).await.unwrap();
    let v = m.call(&ctx(), "players", json!({})).await.unwrap();
    assert_eq!(v["players"][0]["title"], "Track 2");
    assert_eq!(v["players"][0]["status"], "paused");

    let e = m.call(&ctx(), "next", json!({"player": "closed"})).await.unwrap_err();
    assert_eq!(e.code, error::NOT_FOUND);
}
