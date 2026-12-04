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

fn store() -> SchemaStore {
    let mut s = SchemaStore::new();
    s.add_bundle(&serde_json::from_str(SCHEMAS).unwrap()).unwrap();
    s
}

fn ctx() -> CallCtx {
    CallCtx::for_test()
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
        art_url: None,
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

// MPRIS art is a file:// URL to a Unix path; there is no MPRIS on Windows
#[cfg(unix)]
#[tokio::test]
async fn art_is_served_only_when_it_is_a_local_image() {
    let d = tempfile::tempdir().unwrap();
    let png = d.path().join("cover art.png");
    std::fs::write(&png, b"\x89PNG\r\n\x1a\nrest").unwrap();
    let secret = d.path().join("id_rsa");
    std::fs::write(&secret, b"-----BEGIN OPENSSH PRIVATE KEY-----").unwrap();
    let url = |p: &std::path::Path| format!("file://{}", p.display().to_string().replace(' ', "%20"));

    let f = Arc::new(Fake::default());
    let with = |status: &str, title: &str, art: Option<String>| PlayerState { art_url: art, ..st(status, title) };
    *f.players.lock().unwrap() = vec![
        ("good".into(), with("Playing", "Song", Some(url(&png)))),
        ("evil".into(), with("Paused", "x", Some(url(&secret)))),
        ("web".into(), with("Paused", "y", Some("https://example.com/a.jpg".into()))),
        ("dir".into(), with("Paused", "z", Some(url(d.path())))),
    ];
    let m = MediaModule::new(Some(f.clone()));
    let blobs = Arc::new(gd_core::blob::MemoryBlobs::new());
    let c = CallCtx::for_test_with_blobs(blobs.clone());
    let v = m.call(&c, "players", json!({})).await.unwrap();
    store().check(&schema_id("PlayersResult"), &v).unwrap();
    let art = |i: usize| v["players"][i]["art"].clone();
    for i in 1..4 {
        assert_eq!(art(i), Value::Null, "{}", v["players"][i]["id"]);
    }
    assert_eq!(v["players"][2]["art_url"], "https://example.com/a.jpg", "web art is passed on");
    assert_eq!(v["players"][0]["art_url"], Value::Null, "file:// never is");
    let token = art(0)["path"].as_str().unwrap().strip_prefix(gd_core::blob::PATH_PREFIX).unwrap().to_string();
    match blobs.take(&token, &c.device).unwrap() {
        gd_core::blob::Pending::Offer { mime, data } => {
            assert_eq!(mime, "image/png");
            assert!(data.starts_with(b"\x89PNG"));
        }
        _ => panic!("expected a download"),
    }
    assert_eq!(blobs.len(), 0, "only the image was offered");

    // the topic makes one token per artwork, not one per push
    let mut s = m.subscribe(&c, "now_playing", json!({})).await.unwrap();
    let first = s.next().await.unwrap();
    store().check(&schema_id("NowPlayingEvent"), &first).unwrap();
    assert!(first["player"]["art"]["path"].is_string());
    f.players.lock().unwrap()[0].1.position_us = Some(9_000_000);
    let second = s.next().await.unwrap();
    assert_eq!(second["player"]["art"], first["player"]["art"], "same artwork, same token");
    assert_eq!(blobs.len(), 1);
    // without a blob store: null
    assert_eq!(m.call(&ctx(), "players", json!({})).await.unwrap()["players"][0]["art"], Value::Null);
}

#[test]
fn art_paths() {
    use gd_mod_media::{art_path, image_mime};
    assert_eq!(art_path("file:///tmp/a%20b.png").unwrap(), std::path::PathBuf::from("/tmp/a b.png"));
    assert_eq!(art_path("file://localhost/x.jpg").unwrap(), std::path::PathBuf::from("/x.jpg"));
    assert!(art_path("https://x/y.png").is_none());
    assert!(art_path("file://host/x.png").is_none());
    assert!(art_path("file:///a%00b").is_none());
    assert!(art_path("file:///a%2").is_some_and(|p| p.to_str() == Some("/a%2")));
    assert_eq!(image_mime(b"\xFF\xD8\xFF\xE0"), Some("image/jpeg"));
    assert_eq!(image_mime(b"#!/bin/sh"), None);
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
