//! Turning `pw-dump` JSON into the mixer.

use std::collections::BTreeMap;

use serde_json::{Value, json};

#[derive(Debug, Clone, PartialEq)]
pub struct Device {
    pub id: u32,
    pub name: String,
    pub node_name: String,
    pub output: bool,
    pub default: bool,
    pub volume_pct: f64,
    pub muted: bool,
}

/// One app stream (a node of class Stream/Output/Audio or Stream/Input/Audio).
#[derive(Debug, Clone, PartialEq)]
pub struct Stream {
    pub id: u32,
    pub app: String,
    /// The device node it's linked to now (playback: the output it plays to;
    /// record: the input it records from), from the graph's links.
    pub device: Option<u32>,
    pub binary: Option<String>,
    pub icon_name: Option<String>,
    pub record: bool,
    pub volume_pct: f64,
    pub muted: bool,
    pub running: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Mixer {
    pub outputs: Vec<Device>,
    pub inputs: Vec<Device>,
    pub streams: Vec<Stream>,
}

/// PipeWire's linear volume as the percentage GNOME and wpctl show (cube root).
pub fn pct(linear: f64) -> f64 {
    ((linear.max(0.0).cbrt() * 100.0) * 10.0).round() / 10.0
}

fn s(v: &Value, k: &str) -> Option<String> {
    v.get(k).and_then(Value::as_str).map(str::to_string).filter(|x| !x.is_empty())
}

/// (volume %, muted) from a node's Props: the mean of channelVolumes.
fn volume(info: &Value) -> (f64, bool) {
    let props = info.pointer("/params/Props/0").unwrap_or(&Value::Null);
    let ch: Vec<f64> = props
        .get("channelVolumes")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_f64).collect())
        .unwrap_or_default();
    let lin = if ch.is_empty() {
        props.get("volume").and_then(Value::as_f64).unwrap_or(1.0)
    } else {
        ch.iter().sum::<f64>() / ch.len() as f64
    };
    (pct(lin).min(150.0), props.get("mute").and_then(Value::as_bool).unwrap_or(false))
}

/// The node names the `default` metadata picks for sink and source.
fn defaults(objs: &[Value]) -> (Option<String>, Option<String>) {
    let mut sink = None;
    let mut source = None;
    for o in objs {
        if o.get("type").and_then(Value::as_str) != Some("PipeWire:Interface:Metadata")
            || o.pointer("/props/metadata.name").and_then(Value::as_str) != Some("default")
        {
            continue;
        }
        for m in o.get("metadata").and_then(Value::as_array).into_iter().flatten() {
            let name = m.pointer("/value/name").and_then(Value::as_str).map(str::to_string);
            match m.get("key").and_then(Value::as_str) {
                Some("default.audio.sink") => sink = name,
                Some("default.audio.source") => source = name,
                _ => {}
            }
        }
    }
    (sink, source)
}

pub fn mixer(text: &str) -> Result<Mixer, String> {
    let objs: Vec<Value> = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let (def_sink, def_source) = defaults(&objs);
    // node → the nodes it's linked with, either way round
    let mut links: Vec<(u32, u32)> = Vec::new();
    for o in &objs {
        if o.get("type").and_then(Value::as_str) == Some("PipeWire:Interface:Link") {
            let n =
                |k: &str| o.pointer(&format!("/info/{k}")).and_then(Value::as_u64).and_then(|i| u32::try_from(i).ok());
            if let (Some(a), Some(b)) = (n("output-node-id"), n("input-node-id")) {
                links.push((a, b));
            }
        }
    }
    let mut m = Mixer::default();
    for o in &objs {
        if o.get("type").and_then(Value::as_str) != Some("PipeWire:Interface:Node") {
            continue;
        }
        let Some(id) = o.get("id").and_then(Value::as_u64).and_then(|i| u32::try_from(i).ok()) else { continue };
        let info = o.get("info").unwrap_or(&Value::Null);
        let p = info.get("props").unwrap_or(&Value::Null);
        let class = p.get("media.class").and_then(Value::as_str).unwrap_or("");
        let node_name = s(p, "node.name").unwrap_or_default();
        let (volume_pct, muted) = volume(info);
        match class {
            "Audio/Sink" | "Audio/Source" | "Audio/Duplex" => {
                let output = class != "Audio/Source";
                let name = s(p, "node.description").or_else(|| s(p, "node.nick")).unwrap_or_else(|| node_name.clone());
                let default = if output { &def_sink } else { &def_source };
                let d = Device {
                    id,
                    default: default.as_deref() == Some(node_name.as_str()),
                    name,
                    node_name,
                    output,
                    volume_pct,
                    muted,
                };
                if output { m.outputs.push(d) } else { m.inputs.push(d) }
            }
            "Stream/Output/Audio" | "Stream/Input/Audio" => {
                let Some(app) = s(p, "application.name").or_else(|| s(p, "node.name")) else { continue };
                if app == crate::meter::METER_APP {
                    continue; // our own level captures aren't the person's sound
                }
                let record = class == "Stream/Input/Audio";
                // playback streams feed a device; record streams are fed by one
                let device = links
                    .iter()
                    .find_map(|&(a, b)| if record { (b == id).then_some(a) } else { (a == id).then_some(b) });
                m.streams.push(Stream {
                    id,
                    app,
                    device,
                    binary: s(p, "application.process.binary"),
                    icon_name: s(p, "application.icon_name"),
                    record: class == "Stream/Input/Audio",
                    volume_pct,
                    muted,
                    running: info.get("state").and_then(Value::as_str) == Some("running"),
                });
            }
            _ => {}
        }
    }
    m.outputs.sort_by_key(|d| d.id);
    m.inputs.sort_by_key(|d| d.id);
    m.streams.sort_by_key(|s| s.id);
    // a stream linked to something that isn't a listed device (a monitor, a
    // filter) has no device as far as the mixer is concerned
    let devs: Vec<u32> = m.outputs.iter().chain(&m.inputs).map(|d| d.id).collect();
    for st in &mut m.streams {
        st.device = st.device.filter(|d| devs.contains(d));
    }
    Ok(m)
}

impl Mixer {
    /// The schema's MixerResult: devices as they are, streams merged per (app, kind).
    pub fn to_json(&self) -> Value {
        let dev = |d: &Device| {
            json!({
                "id": d.id,
                "name": d.name,
                "node_name": d.node_name,
                "kind": if d.output { "output" } else { "input" },
                "default": d.default,
                "volume_pct": d.volume_pct,
                "muted": d.muted,
            })
        };
        // one row per app and kind: loudest volume, muted only if every stream is
        let mut apps: BTreeMap<(bool, String), Vec<&Stream>> = BTreeMap::new();
        for st in &self.streams {
            apps.entry((st.record, st.app.clone())).or_default().push(st);
        }
        let apps: Vec<Value> = apps
            .into_iter()
            .map(|((record, app), v)| {
                json!({
                    "app": app,
                    "binary": v.iter().find_map(|s| s.binary.clone()),
                    "icon_name": v.iter().find_map(|s| s.icon_name.clone()),
                    "kind": if record { "record" } else { "playback" },
                    "streams": v.len(),
                    "volume_pct": v.iter().map(|s| s.volume_pct).fold(0.0, f64::max),
                    "muted": v.iter().all(|s| s.muted),
                    "active": v.iter().any(|s| s.running),
                })
            })
            .collect();
        let streams: Vec<Value> = self
            .streams
            .iter()
            .map(|s| {
                json!({
                    "id": s.id,
                    "app": s.app,
                    "binary": s.binary,
                    "icon_name": s.icon_name,
                    "kind": if s.record { "record" } else { "playback" },
                    "volume_pct": s.volume_pct,
                    "muted": s.muted,
                    "active": s.running,
                    "device": s.device,
                })
            })
            .collect();
        json!({
            "outputs": self.outputs.iter().map(dev).collect::<Vec<_>>(),
            "inputs": self.inputs.iter().map(dev).collect::<Vec<_>>(),
            "apps": apps,
            "streams": streams,
        })
    }
}
