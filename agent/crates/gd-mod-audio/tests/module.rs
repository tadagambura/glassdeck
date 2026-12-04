#![allow(clippy::unwrap_used)]

//! The audio module on the i7's pw-dump, with a fake wpctl that only records
//! what it was asked (no test changes the machine's real volume).

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::StreamExt;
use gd_core::*;
use gd_mod_audio::{AudioModule, Backend, SCHEMAS, pw, schema_id};
use serde_json::{Value, json};

fn dump() -> String {
    std::fs::read_to_string(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/i7/pw-dump.json")).unwrap()
}

#[derive(Default)]
struct Fake {
    fail: bool,
    /// adds a second output (id 900, "USB Headset") to the i7's graph
    two_outputs: bool,
    calls: Mutex<Vec<String>>,
}

fn dump_two() -> String {
    let mut v: Vec<Value> = serde_json::from_str(&dump()).unwrap();
    v.push(json!({
        "id": 900, "type": "PipeWire:Interface:Node",
        "info": { "state": "suspended", "props": { "media.class": "Audio/Sink", "node.name": "alsa_output.usb-headset", "node.description": "USB Headset" },
                  "params": { "Props": [{ "channelVolumes": [1.0, 1.0], "mute": false }] } }
    }));
    v.push(json!({
        "id": 901, "type": "PipeWire:Interface:Node",
        "info": { "state": "suspended", "props": { "media.class": "Audio/Source", "node.name": "alsa_input.usb-headset", "node.description": "USB Headset Mic" },
                  "params": { "Props": [{ "channelVolumes": [1.0], "mute": false }] } }
    }));
    serde_json::to_string(&v).unwrap()
}

#[async_trait]
impl Backend for Fake {
    async fn dump(&self) -> Result<String, String> {
        if self.fail {
            Err("Host is down".into())
        } else if self.two_outputs {
            Ok(dump_two())
        } else {
            Ok(dump())
        }
    }
    async fn wpctl(&self, args: &[String]) -> Result<(), String> {
        self.calls.lock().unwrap().push(args.join(" "));
        Ok(())
    }
    async fn metadata(&self, args: &[String]) -> Result<(), String> {
        self.calls.lock().unwrap().push(format!("pw-metadata {}", args.join(" ")));
        Ok(())
    }
}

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

fn with(f: Fake) -> (AudioModule, Arc<Fake>) {
    let f = Arc::new(f);
    (AudioModule::new(f.clone()), f)
}

#[tokio::test]
async fn mixer_matches_the_i7() {
    let (m, _) = with(Fake::default());
    let v = m.call(&ctx(), "mixer", json!({})).await.unwrap();
    store().check(&schema_id("MixerResult"), &v).unwrap();
    let out = &v["outputs"][0];
    assert_eq!(out["id"], 135);
    assert_eq!(out["default"], true, "the default metadata names this sink");
    assert_eq!(out["volume_pct"], 94.0, "cube root of 0.83059, as GNOME shows it");
    assert_eq!(v["inputs"], json!([]), "the i7 has no microphone");
    let apps = v["apps"].as_array().unwrap();
    assert_eq!(apps.len(), 2);
    let play = apps.iter().find(|a| a["kind"] == "playback").unwrap();
    assert_eq!(play["app"], "linux-wallpaperengine");
    assert_eq!(play["streams"], 2);
    let rec = apps.iter().find(|a| a["kind"] == "record").unwrap();
    assert_eq!(rec["streams"], 3);
    assert_eq!(rec["binary"], "linux-wallpaperengine");
}

#[tokio::test]
async fn controls_become_wpctl_calls_on_listed_ids_only() {
    let (m, f) = with(Fake::default());
    let ok = json!({"ok": true});
    let s = store();
    for (method, params) in [
        ("set_volume", json!({"id": 135, "volume_pct": 50})),
        ("set_mute", json!({"id": 135, "muted": true})),
        ("set_default", json!({"id": 135})),
        ("app_volume", json!({"app": "linux-wallpaperengine", "volume_pct": 120})),
        ("app_volume", json!({"app": "wallpaperengine-audioprocessing", "kind": "record", "muted": false})),
    ] {
        let v = m.call(&ctx(), method, params).await.unwrap();
        s.check(&schema_id("Ok"), &v).unwrap();
        assert_eq!(v, ok);
    }
    assert_eq!(
        *f.calls.lock().unwrap(),
        vec![
            "set-volume --limit 1.5 135 0.5000",
            "set-mute 135 1",
            "set-default 135",
            "set-volume --limit 1.5 71 1.2000",
            "set-volume --limit 1.5 144 1.2000",
            "set-mute 98 0",
            "set-mute 118 0",
            "set-mute 139 0",
        ]
    );

    // a stream id isn't a device, and unknown ids and apps are not found
    for (method, params) in [
        ("set_volume", json!({"id": 71, "volume_pct": 10})),
        ("set_mute", json!({"id": 9999, "muted": true})),
        ("app_volume", json!({"app": "nope", "muted": true})),
    ] {
        assert_eq!(m.call(&ctx(), method, params).await.unwrap_err().code, error::NOT_FOUND);
    }
    assert_eq!(f.calls.lock().unwrap().len(), 8, "nothing more was sent");
}

#[tokio::test]
async fn pipewire_down_is_unsupported_and_a_backend_error() {
    let (m, _) = with(Fake { fail: true, ..Fake::default() });
    assert_eq!(m.probe(&host()).await[0].status, CapStatus::Unsupported);
    assert_eq!(m.call(&ctx(), "mixer", json!({})).await.unwrap_err().code, error::BACKEND);
}

#[tokio::test]
async fn topic_pushes_the_mixer_then_stops() {
    let (m, _) = with(Fake::default());
    let c = ctx();
    let mut s = m.subscribe(&c, "mixer", json!({"interval_ms": 1000})).await.unwrap();
    let first = tokio::time::timeout(Duration::from_secs(3), s.next()).await.unwrap().unwrap();
    store().check(&schema_id("MixerEvent"), &first).unwrap();
    c.cancel.cancel();
    assert!(tokio::time::timeout(Duration::from_secs(3), s.next()).await.unwrap().is_none());
}

#[tokio::test]
async fn registers_with_the_router() {
    let dir = std::env::temp_dir().join(format!("gd-audio-{}", std::process::id()));
    let mut r = Router::new(store(), AuditLog::new(dir.join("audit.jsonl")));
    r.register(gd_mod_audio::module()).unwrap();
}

#[test]
fn cube_root_volumes() {
    assert_eq!(pw::pct(1.0), 100.0);
    assert_eq!(pw::pct(0.125), 50.0);
    assert_eq!(pw::pct(0.0), 0.0);
    assert!(pw::mixer("not json").is_err());
}

/// Reads the i7's real mixer. Read-only: no volume is changed.
#[tokio::test]
#[ignore]
async fn live_mixer() {
    let m = AudioModule::new(Arc::new(gd_mod_audio::Commands));
    let v = m.call(&ctx(), "mixer", json!({})).await.unwrap();
    store().check(&schema_id("MixerResult"), &v).unwrap();
    eprintln!("{}", serde_json::to_string_pretty(&v).unwrap());
}

#[tokio::test]
async fn streams_are_listed_with_the_device_they_use() {
    let (m, _) = with(Fake::default());
    let v = m.call(&ctx(), "mixer", json!({})).await.unwrap();
    store().check(&schema_id("MixerResult"), &v).unwrap();
    let st = v["streams"].as_array().unwrap();
    assert_eq!(st.len(), 5);
    let play: Vec<_> = st.iter().filter(|s| s["kind"] == "playback").collect();
    assert_eq!(play.len(), 2);
    assert!(play.iter().all(|s| s["device"] == 135), "both play to the HDMI output: {play:?}");
    // recordings of the HDMI output's monitor: linked from 135
    assert!(st.iter().filter(|s| s["kind"] == "record").all(|s| s["device"] == 135));
}

#[tokio::test]
async fn one_stream_volume_and_mute() {
    let (m, f) = with(Fake::default());
    m.call(&ctx(), "stream_set", json!({ "id": 71, "volume_pct": 50, "muted": true })).await.unwrap();
    assert_eq!(*f.calls.lock().unwrap(), vec!["set-volume --limit 1.5 71 0.5000", "set-mute 71 1"]);
    let e = m.call(&ctx(), "stream_set", json!({ "id": 135, "muted": true })).await.unwrap_err();
    assert_eq!(e.code, error::NOT_FOUND, "a device isn't a stream");
    let e = m.call(&ctx(), "stream_set", json!({ "id": 71 })).await.unwrap_err();
    assert_eq!(e.code, error::INVALID_PARAMS);
}

#[tokio::test]
async fn moving_a_stream_uses_target_object_and_checks_direction() {
    let (m, f) = with(Fake { two_outputs: true, ..Default::default() });
    m.call(&ctx(), "move_stream", json!({ "id": 71, "device": 900 })).await.unwrap();
    assert_eq!(*f.calls.lock().unwrap(), vec!["pw-metadata 71 target.object alsa_output.usb-headset"]);
    // a playback stream can't go to an input, and a recording can't go to an output
    let e = m.call(&ctx(), "move_stream", json!({ "id": 71, "device": 901 })).await.unwrap_err();
    assert_eq!(e.code, error::NOT_FOUND);
    let e = m.call(&ctx(), "move_stream", json!({ "id": 98, "device": 900 })).await.unwrap_err();
    assert_eq!(e.code, error::NOT_FOUND);
    m.call(&ctx(), "move_stream", json!({ "id": 98, "device": 901 })).await.unwrap();
    let e = m.call(&ctx(), "move_stream", json!({ "id": 5555, "device": 900 })).await.unwrap_err();
    assert_eq!(e.code, error::NOT_FOUND, "an ended stream");
    assert_eq!(f.calls.lock().unwrap().len(), 2, "nothing ran for the refused moves");
}

#[test]
fn switching_and_moving_are_consequential() {
    let (m, _) = with(Fake::default());
    let risk = |n: &str| m.methods().iter().find(|s| s.name == n).unwrap().risk;
    assert_eq!(risk("set_default"), Risk::Consequential);
    assert_eq!(risk("move_stream"), Risk::Consequential);
    assert_eq!(risk("stream_set"), Risk::Benign);
    assert_eq!(risk("set_volume"), Risk::Benign);
}

// ---- levels: a fake meter that sends known samples
struct Tone(Vec<f32>);
#[async_trait]
impl gd_mod_audio::meter::Meter for Tone {
    async fn open(&self, node: &str, monitor: bool) -> Result<futures::stream::BoxStream<'static, Vec<u8>>, String> {
        assert!(monitor, "the i7's only device is an output: read via its monitor");
        assert_eq!(node, "alsa_output.pci-0000_01_00.1.hdmi-stereo");
        let bytes: Vec<u8> = self.0.iter().flat_map(|v| v.to_le_bytes()).collect();
        // split mid-sample to check partial samples carry over
        let (a, b) = bytes.split_at(6);
        Ok(futures::stream::iter(vec![a.to_vec(), b.to_vec()]).chain(futures::stream::pending()).boxed())
    }
}

#[test]
fn peaks_from_samples() {
    use gd_mod_audio::meter::{db, peak};
    let mut rest = Vec::new();
    let bytes: Vec<u8> = [0.1f32, -0.5, 0.25].iter().flat_map(|v| v.to_le_bytes()).collect();
    assert_eq!(peak(&mut rest, &bytes[..6]), 0.1, "one whole sample so far");
    assert_eq!(rest.len(), 2);
    assert_eq!(peak(&mut rest, &bytes[6..]), 0.5);
    assert!(rest.is_empty());
    assert_eq!(peak(&mut Vec::new(), &f32::NAN.to_le_bytes()), 0.0, "NaN is ignored");
    assert_eq!(peak(&mut Vec::new(), &3.0f32.to_le_bytes()), 1.0, "clipped at full scale");
    assert_eq!(db(0.0), -90.0);
    assert!((db(0.5) + 6.02).abs() < 0.01);
}

#[tokio::test]
async fn levels_topic_sends_real_peaks_then_null_when_quiet() {
    let m = AudioModule::new(Arc::new(Fake::default())).with_meter(Arc::new(Tone(vec![0.2, -0.8, 0.1])));
    let s = store();
    let mut st = m.subscribe(&ctx(), "levels", json!({ "interval_ms": 50 })).await.unwrap();
    let first = st.next().await.unwrap();
    s.check(&schema_id("LevelsEvent"), &first).unwrap();
    assert_eq!(first["levels"][0]["id"], 135);
    assert_eq!(first["levels"][0]["peak"], 0.8);
    // nothing more arrives: the next interval has no data, which is null, not a made-up 0
    let second = st.next().await.unwrap();
    assert_eq!(second["levels"][0]["peak"], Value::Null);
}

#[tokio::test]
async fn meter_streams_are_not_shown_as_apps() {
    let mut v: Vec<Value> = serde_json::from_str(&dump()).unwrap();
    v.push(json!({ "id": 777, "type": "PipeWire:Interface:Node",
        "info": { "state": "running", "props": { "media.class": "Stream/Input/Audio", "application.name": "glassdeck-meter", "node.name": "glassdeck-meter" }, "params": {} } }));
    let mx = pw::mixer(&serde_json::to_string(&v).unwrap()).unwrap();
    assert!(mx.streams.iter().all(|s| s.app != "glassdeck-meter"));
}

/// Reads real levels from this machine's PipeWire for 1 s. Read-only.
#[tokio::test]
#[ignore]
async fn live_levels() {
    let m = AudioModule::new(Arc::new(gd_mod_audio::Commands));
    let mx = m.call(&ctx(), "mixer", json!({})).await.unwrap();
    let ids: Vec<Value> = mx["outputs"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|d| d["node_name"] == "gd-test-sink")
        .map(|d| d["id"].clone())
        .collect();
    let mut st = m.subscribe(&ctx(), "levels", json!({ "interval_ms": 250, "ids": ids })).await.unwrap();
    for _ in 0..4 {
        eprintln!("{}", st.next().await.unwrap());
    }
}
