#![allow(clippy::unwrap_used)]

//! The soundboard on a temp folder. `sleep` stands in for the player and `mv`
//! for the trash, so tests make no sound and touch nothing outside the folder.

use std::path::Path;
use std::time::Duration;

use futures::StreamExt;
use gd_core::*;
use gd_mod_soundboard::{SCHEMAS, SoundboardModule, Sources, board, schema_id};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

/// One second of 8 kHz mono 16-bit silence.
fn wav(path: &Path) {
    let data = 16_000u32;
    let mut b = Vec::new();
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + data).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes()); // PCM
    b.extend_from_slice(&1u16.to_le_bytes()); // mono
    b.extend_from_slice(&8000u32.to_le_bytes());
    b.extend_from_slice(&16_000u32.to_le_bytes()); // byte rate
    b.extend_from_slice(&2u16.to_le_bytes());
    b.extend_from_slice(&16u16.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&data.to_le_bytes());
    b.resize(b.len() + data as usize, 0);
    std::fs::write(path, b).unwrap();
}

struct Board {
    _dir: tempfile::TempDir,
    sounds: std::path::PathBuf,
    trash: std::path::PathBuf,
    m: SoundboardModule,
}

fn board_with_files() -> Board {
    let dir = tempfile::tempdir().unwrap();
    let sounds = dir.path().join("sounds");
    let trash = dir.path().join("trash");
    std::fs::create_dir_all(&sounds).unwrap();
    std::fs::create_dir_all(&trash).unwrap();
    wav(&sounds.join("air_horn-2.wav"));
    std::fs::write(sounds.join("boing.mp3"), b"not really an mp3").unwrap();
    std::fs::write(sounds.join("notes.txt"), b"ignored").unwrap();
    std::fs::write(sounds.join(".hidden.mp3"), b"ignored").unwrap();
    let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
    let m = SoundboardModule::new(Sources {
        dir: sounds.clone(),
        player: s(&["sleep", "3"]),
        player_m4a: None,
        probe_length: None,
        trash: vec!["mv".into(), "{file}".into(), trash.to_string_lossy().into_owned()],
    });
    Board { _dir: dir, sounds, trash, m }
}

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

async fn call(b: &Board, method: &str, p: Value) -> Result<Value, RpcError> {
    b.m.call(&ctx(), method, p).await
}

#[tokio::test]
async fn list_shows_audio_files_with_defaults() {
    let b = board_with_files();
    let v = call(&b, "list", json!({})).await.unwrap();
    store().check(&schema_id("ListResult"), &v).unwrap();
    assert_eq!(v["volume_pct"], 80.0);
    assert_eq!(v["folder"], b.sounds.to_string_lossy().as_ref());
    let items = v["items"].as_array().unwrap();
    assert_eq!(items.len(), 2, "txt and dotfiles are not pads");
    assert_eq!(items[0]["id"], "air_horn-2.wav");
    assert_eq!(items[0]["name"], "Air horn 2");
    assert_eq!(items[0]["length_ms"], 1000, "from the WAV header");
    assert_eq!(items[1]["length_ms"], Value::Null);
    assert_eq!(items[1]["bytes"], 17);
}

#[tokio::test]
async fn edits_persist_in_board_json() {
    let b = board_with_files();
    let ok = json!({"ok": true});
    let s = store();
    let v = call(
        &b,
        "update",
        json!({"id": "boing.mp3", "name": "Boing!", "color": "#FF8800", "volume_pct": 40, "position": 0}),
    )
    .await
    .unwrap();
    s.check(&schema_id("Ok"), &v).unwrap();
    assert_eq!(call(&b, "set_volume", json!({"volume_pct": 55})).await.unwrap(), ok);

    // a fresh module reads the same board back
    let again = SoundboardModule::new(Sources { dir: b.sounds.clone(), ..Sources::default() });
    let v = again.call(&ctx(), "list", json!({})).await.unwrap();
    assert_eq!(v["volume_pct"], 55.0);
    assert_eq!(v["items"][0]["name"], "Boing!", "moved to the front");
    assert_eq!(v["items"][0]["color"], "#ff8800");
    assert_eq!(v["items"][0]["volume_pct"], 40.0);

    call(&b, "update", json!({"id": "boing.mp3", "color": null})).await.unwrap();
    assert_eq!(call(&b, "list", json!({})).await.unwrap()["items"][0]["color"], Value::Null);
    assert_eq!(call(&b, "update", json!({"id": "gone.mp3"})).await.unwrap_err().code, error::NOT_FOUND);
}

#[tokio::test]
async fn play_toggles_and_the_topic_follows() {
    let b = board_with_files();
    let s = store();
    let c = ctx();
    let mut topic = b.m.subscribe(&c, "playing", json!({})).await.unwrap();
    let first = tokio::time::timeout(Duration::from_secs(2), topic.next()).await.unwrap().unwrap();
    assert_eq!(first, json!({"playing": []}));

    let v = call(&b, "play", json!({"id": "air_horn-2.wav"})).await.unwrap();
    s.check(&schema_id("PlayResult"), &v).unwrap();
    assert_eq!(v["playing"], true);
    let ev = tokio::time::timeout(Duration::from_secs(2), topic.next()).await.unwrap().unwrap();
    s.check(&schema_id("PlayingEvent"), &ev).unwrap();
    assert_eq!(ev["playing"][0]["id"], "air_horn-2.wav");
    assert_eq!(ev["playing"][0]["len_ms"], 1000);

    assert_eq!(
        call(&b, "play", json!({"id": "air_horn-2.wav"})).await.unwrap()["playing"],
        false,
        "a second tap stops it"
    );
    call(&b, "play", json!({"id": "boing.mp3"})).await.unwrap();
    call(&b, "play", json!({"id": "air_horn-2.wav"})).await.unwrap();
    assert_eq!(call(&b, "stop", json!({})).await.unwrap(), json!({"ok": true}));
    loop {
        let ev = tokio::time::timeout(Duration::from_secs(2), topic.next()).await.unwrap().unwrap();
        if ev == json!({"playing": []}) {
            break;
        }
    }
    c.cancel.cancel();
    assert!(tokio::time::timeout(Duration::from_secs(2), topic.next()).await.unwrap().is_none());
}

#[tokio::test]
async fn delete_moves_to_the_trash() {
    let b = board_with_files();
    assert_eq!(call(&b, "delete", json!({"id": "boing.mp3"})).await.unwrap(), json!({"ok": true}));
    assert!(!b.sounds.join("boing.mp3").exists());
    assert!(b.trash.join("boing.mp3").exists(), "moved, not destroyed");
    assert_eq!(call(&b, "list", json!({})).await.unwrap()["items"].as_array().unwrap().len(), 1);
    assert_eq!(call(&b, "delete", json!({"id": "boing.mp3"})).await.unwrap_err().code, error::NOT_FOUND);
}

#[tokio::test]
async fn bad_ids_and_uploads() {
    let b = board_with_files();
    for id in ["../x.mp3", "a/b.mp3", "x.exe", ".hidden.mp3", ""] {
        assert_eq!(call(&b, "play", json!({"id": id})).await.unwrap_err().code, error::INVALID_PARAMS, "{id}");
    }
    let e = call(&b, "upload_token", json!({"name": "x", "bytes": 10, "format": "mp3"})).await.unwrap_err();
    assert_eq!(e.code, error::UNSUPPORTED);
    let caps = b.m.probe(&host()).await;
    assert_eq!(caps[0].status, CapStatus::Available);
    assert_eq!(caps[1].status, CapStatus::Unsupported);
}

#[tokio::test]
async fn works_before_any_probe_and_makes_the_folder() {
    let dir = tempfile::tempdir().unwrap();
    let m = SoundboardModule::new(Sources { dir: dir.path().join("new/sounds"), ..Sources::default() });
    let v = m.call(&ctx(), "list", json!({})).await.unwrap();
    assert_eq!(v["items"], json!([]));
    assert!(dir.path().join("new/sounds").is_dir());
}

#[tokio::test]
async fn registers_with_the_router() {
    let dir = std::env::temp_dir().join(format!("gd-sb-{}", std::process::id()));
    let mut r = Router::new(store(), AuditLog::new(dir.join("audit.jsonl")));
    r.register(gd_mod_soundboard::module()).unwrap();
}

#[test]
fn names_and_ids() {
    assert_eq!(board::default_name("air_horn-2.wav"), "Air horn 2");
    assert!(board::valid_id("My Sound 1.MP3"));
    assert!(!board::valid_id("x.desktop"));
}
