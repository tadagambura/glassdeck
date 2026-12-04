//! Live levels: real peaks read from PipeWire, never animated.
//!
//! For each device a `pw-cat --record` capture runs at 8 kHz f32 (an output
//! is read through its monitor), only while a deck is subscribed. Its
//! samples are reduced to the peak of each interval. The capture streams
//! are named `glassdeck-meter` and hidden from the mixer.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use futures::stream::{BoxStream, StreamExt};
use gd_core::async_trait;

pub const METER_APP: &str = "glassdeck-meter";
/// At most this many captures at once.
pub const MAX_METERS: usize = 8;

/// Where samples come from. The real one runs pw-cat; tests feed bytes.
#[async_trait]
pub trait Meter: Send + Sync {
    /// Raw f32 little-endian samples from a node, in whatever chunks arrive.
    /// `monitor` reads what an output is playing.
    async fn open(&self, node_name: &str, monitor: bool) -> Result<BoxStream<'static, Vec<u8>>, String>;
}

pub struct PwCat;

#[async_trait]
impl Meter for PwCat {
    async fn open(&self, node_name: &str, monitor: bool) -> Result<BoxStream<'static, Vec<u8>>, String> {
        use tokio::io::AsyncReadExt;
        let props = format!(
            "{{ application.name={METER_APP} node.name={METER_APP} stream.capture.sink={monitor} node.dont-reconnect=true }}"
        );
        let mut child = tokio::process::Command::new("pw-cat")
            .args(["--record", "--raw", "--format", "f32", "--rate", "8000", "--channels", "2", "--latency", "50ms"])
            .args(["--target", node_name, "-P", &props, "-"])
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| format!("can't run pw-cat: {e}"))?;
        let out = child.stdout.take().ok_or("pw-cat has no output")?;
        // the child lives as long as the stream: dropping the stream kills it
        let s = futures::stream::unfold((child, out), |(child, mut out)| async move {
            let mut buf = vec![0u8; 4096];
            match out.read(&mut buf).await {
                Ok(0) | Err(_) => None,
                Ok(n) => {
                    buf.truncate(n);
                    Some((buf, (child, out)))
                }
            }
        });
        Ok(s.boxed())
    }
}

/// The largest |sample| in whole f32 samples of `bytes`, carrying a partial
/// sample over in `rest`.
pub fn peak(rest: &mut Vec<u8>, bytes: &[u8]) -> f32 {
    rest.extend_from_slice(bytes);
    let whole = rest.len() / 4 * 4;
    let p = rest[..whole]
        .as_chunks::<4>()
        .0
        .iter()
        .map(|c| f32::from_le_bytes(*c).abs())
        .filter(|v| v.is_finite())
        .fold(0.0f32, f32::max);
    rest.drain(..whole);
    p.min(1.0)
}

/// Peak as dBFS, floored at -90.
pub fn db(p: f32) -> f64 {
    if p <= 0.0 { -90.0 } else { (20.0 * f64::from(p).log10()).max(-90.0) }
}

/// Running captures: each task folds its samples into the shared peak map,
/// and the whole set stops when dropped.
pub struct Captures {
    pub peaks: Arc<Mutex<HashMap<u32, f32>>>,
    tasks: Vec<tokio::task::JoinHandle<()>>,
}

impl Drop for Captures {
    fn drop(&mut self) {
        for t in &self.tasks {
            t.abort();
        }
    }
}

impl Captures {
    pub async fn start(meter: &dyn Meter, targets: &[(u32, String, bool)]) -> Self {
        let peaks = Arc::new(Mutex::new(HashMap::new()));
        let mut tasks = Vec::new();
        for (id, name, monitor) in targets.iter().take(MAX_METERS) {
            let Ok(mut s) = meter.open(name, *monitor).await else { continue };
            let (peaks, id) = (peaks.clone(), *id);
            tasks.push(tokio::spawn(async move {
                let mut rest = Vec::new();
                while let Some(chunk) = s.next().await {
                    let p = peak(&mut rest, &chunk);
                    if let Ok(mut m) = peaks.lock() {
                        let e: &mut f32 = m.entry(id).or_insert(0.0);
                        *e = e.max(p);
                    }
                }
            }));
        }
        Self { peaks, tasks }
    }

    /// The peaks since the last take, and resets them. A device whose capture
    /// sent nothing this interval reads null (no data), not zero.
    pub fn take(&self, ids: &[u32]) -> Vec<(u32, Option<f32>)> {
        let mut m = self.peaks.lock().map(|mut m| std::mem::take(&mut *m)).unwrap_or_default();
        ids.iter().map(|id| (*id, m.remove(id))).collect()
    }
}
