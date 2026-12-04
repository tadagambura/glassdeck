//! Reporting this PC's history to the hub over the uplink (agreed with the
//! registry work; docs/REGISTRY.md). Runs only on an agent paired with a
//! controller, so not on the hub's own PC, where the recorder writes locally.
//!
//! - Collects through the router like the recorder: `system.telemetry` every
//!   10 s (trimmed to the numbers the hub keeps) and `net.snapshot` every
//!   minute (queued only when it changed).
//! - Queues to `<state>/hub-outbox.jsonl`: at most 48 h and 64 MiB, the
//!   oldest dropped first, so the hub being off costs nothing but a delay.
//! - Flushes on every uplink (re)connect and every 60 s with `hub.report`,
//!   in batches of at most 120 entries and 4 MiB. Lines are dropped only once
//!   the hub has answered; a lost answer means a resend, which the hub skips.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::StreamExt;
use gd_core::Router;
use gd_mod_hub::now_ms;
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use crate::recorder::caller;
use crate::uplink::Uplink;

pub const KEEP_MS: i64 = 48 * 3600 * 1000;
pub const KEEP_BYTES: u64 = 64 * 1024 * 1024;
pub const BATCH: usize = 120;
pub const BATCH_BYTES: usize = 4 * 1024 * 1024;

pub fn file(state: &Path) -> PathBuf {
    state.join("hub-outbox.jsonl")
}

/// The on-disk queue. One JSON entry per line: `{ts, kind, data}`.
pub struct Outbox {
    path: PathBuf,
    lock: Mutex<()>,
}

impl Outbox {
    pub fn new(path: PathBuf) -> Self {
        Self { path, lock: Mutex::new(()) }
    }

    pub fn push(&self, ts: i64, kind: &str, data: &Value) -> std::io::Result<()> {
        use std::io::Write;
        let _g = self.lock.lock().map_err(|_| std::io::Error::other("outbox lock poisoned"))?;
        let mut f = std::fs::OpenOptions::new().create(true).append(true).open(&self.path)?;
        writeln!(f, "{}", json!({ "ts": ts, "kind": kind, "data": data }))
    }

    fn read(&self) -> Vec<String> {
        std::fs::read_to_string(&self.path).map(|s| s.lines().map(str::to_string).collect()).unwrap_or_default()
    }

    fn write(&self, lines: &[String]) -> std::io::Result<()> {
        let tmp = self.path.with_extension("jsonl.tmp");
        let mut body = lines.join("\n");
        if !body.is_empty() {
            body.push('\n');
        }
        std::fs::write(&tmp, body)?;
        std::fs::rename(&tmp, &self.path)
    }

    /// Drops what's older than 48 h, then the oldest until under 64 MiB.
    pub fn trim(&self, now: i64) -> std::io::Result<usize> {
        let _g = self.lock.lock().map_err(|_| std::io::Error::other("outbox lock poisoned"))?;
        let lines = self.read();
        let before = lines.len();
        let mut keep: Vec<String> = lines
            .into_iter()
            .filter(|l| {
                serde_json::from_str::<Value>(l)
                    .ok()
                    .and_then(|v| v["ts"].as_i64())
                    .is_some_and(|ts| ts >= now - KEEP_MS)
            })
            .collect();
        let mut size: u64 = keep.iter().map(|l| l.len() as u64 + 1).sum();
        let mut drop = 0;
        while size > KEEP_BYTES && drop < keep.len() {
            size -= keep[drop].len() as u64 + 1;
            drop += 1;
        }
        keep.drain(..drop);
        if keep.len() != before {
            self.write(&keep)?;
        }
        Ok(before - keep.len())
    }

    /// The next batch: whole lines from the front, ≤ BATCH entries and ≤ BATCH_BYTES.
    pub fn peek(&self) -> Vec<String> {
        let _g = self.lock.lock();
        let mut out = Vec::new();
        let mut bytes = 0;
        for l in self.read() {
            if out.len() == BATCH || (bytes + l.len() > BATCH_BYTES && !out.is_empty()) {
                break;
            }
            bytes += l.len();
            out.push(l);
        }
        out
    }

    /// Drops the first `n` lines, after the hub took them. Lines appended
    /// meanwhile stay.
    pub fn ack(&self, n: usize) -> std::io::Result<()> {
        let _g = self.lock.lock().map_err(|_| std::io::Error::other("outbox lock poisoned"))?;
        let lines = self.read();
        self.write(&lines[n.min(lines.len())..])
    }

    pub fn len(&self) -> usize {
        self.read().len()
    }
}

/// Where batches go. The real one is the uplink's client; tests record them.
#[gd_core::async_trait]
pub trait Sink: Send + Sync {
    async fn report(&self, batch: Vec<Value>) -> Result<(), String>;
}

#[gd_core::async_trait]
impl Sink for gd_client::Client {
    async fn report(&self, batch: Vec<Value>) -> Result<(), String> {
        self.call("hub.report", json!({ "batch": batch })).await.map(|_| ()).map_err(|e| e.to_string())
    }
}

/// Sends everything queued, a batch at a time, until empty or the hub fails.
/// Returns how many entries went.
pub async fn flush(outbox: &Outbox, sink: &dyn Sink) -> usize {
    let mut sent = 0;
    loop {
        let lines = outbox.peek();
        if lines.is_empty() {
            return sent;
        }
        let batch: Vec<Value> = lines.iter().filter_map(|l| serde_json::from_str(l).ok()).collect();
        if let Err(e) = sink.report(batch).await {
            tracing::debug!(error = %e, "hub report failed; kept for later");
            return sent;
        }
        if let Err(e) = outbox.ack(lines.len()) {
            tracing::warn!(error = %e, "couldn't trim the hub outbox");
            return sent;
        }
        sent += lines.len();
    }
}

/// The telemetry numbers the hub keeps (gd_mod_hub::telemetry_metrics), not
/// the whole reading: a day of these is small.
pub fn trim_telemetry(t: &Value) -> Value {
    let gpu = t.get("gpus").and_then(Value::as_array).and_then(|g| g.first()).cloned().unwrap_or(Value::Null);
    json!({
        "cpu": { "util_pct": t.pointer("/cpu/util_pct"), "temp_c": t.pointer("/cpu/temp_c") },
        "memory": { "used_bytes": t.pointer("/memory/used_bytes"), "total_bytes": t.pointer("/memory/total_bytes") },
        "gpus": if gpu.is_null() { json!([]) } else { json!([{ "util_pct": gpu.get("util_pct"), "temp_c": gpu.get("temp_c") }]) },
    })
}

pub async fn run(router: Arc<Router>, uplink: Arc<Uplink>, state: PathBuf, stop: CancellationToken) {
    let outbox = Arc::new(Outbox::new(file(&state)));
    let _ = outbox.trim(now_ms());
    tracing::info!(queued = outbox.len(), "hub pusher on");
    tokio::spawn(collect_telemetry(router.clone(), outbox.clone(), stop.clone()));
    let mut snap = tokio::time::interval(Duration::from_secs(60));
    let mut flush_tick = tokio::time::interval(Duration::from_secs(60));
    let mut up = uplink.watch();
    let mut last_snap: Option<Value> = None;
    loop {
        tokio::select! {
            _ = stop.cancelled() => return,
            _ = snap.tick() => {
                if let Ok(v) = router.call(&caller(), stop.child_token(), "net.snapshot", json!({})).await {
                    let items = serde_json::to_value(gd_mod_hub::store::snapshot_items(&v)).unwrap_or(Value::Null);
                    if last_snap.as_ref() != Some(&items) {
                        last_snap = Some(items);
                        if let Err(e) = outbox.push(now_ms(), "snapshot", &v) {
                            tracing::warn!(error = %e, "couldn't queue a snapshot for the hub");
                        }
                    }
                }
            }
            changed = up.changed() => {
                if changed.is_err() { return; } // the uplink is gone for good
                if *up.borrow() && let Some(c) = uplink.client() {
                    let n = flush(&outbox, c.as_ref()).await;
                    tracing::info!(sent = n, "hub: sent queued history on connect");
                }
            }
            _ = flush_tick.tick() => {
                let _ = outbox.trim(now_ms());
                if let Some(c) = uplink.client() {
                    flush(&outbox, c.as_ref()).await;
                }
            }
        }
    }
}

async fn collect_telemetry(router: Arc<Router>, outbox: Arc<Outbox>, stop: CancellationToken) {
    let Ok(mut s) =
        router.subscribe(&caller(), stop.child_token(), "system.telemetry", json!({ "interval_ms": 10_000 })).await
    else {
        tracing::info!("hub: system module is off; not reporting telemetry");
        return;
    };
    while let Some(t) = tokio::select! { _ = stop.cancelled() => None, v = s.next() => v } {
        if let Err(e) = outbox.push(now_ms(), "telemetry", &trim_telemetry(&t)) {
            tracing::warn!(error = %e, "couldn't queue telemetry for the hub");
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    struct Hub {
        up: Mutex<bool>,
        got: Mutex<Vec<Vec<Value>>>,
    }
    #[gd_core::async_trait]
    impl Sink for Hub {
        async fn report(&self, batch: Vec<Value>) -> Result<(), String> {
            if !*self.up.lock().unwrap() {
                return Err("unreachable".into());
            }
            self.got.lock().unwrap().push(batch);
            Ok(())
        }
    }

    fn hub(up: bool) -> Hub {
        Hub { up: Mutex::new(up), got: Mutex::new(Vec::new()) }
    }

    #[tokio::test]
    async fn queues_while_away_then_sends_in_batches() {
        let dir = tempfile::tempdir().unwrap();
        let ob = Outbox::new(file(dir.path()));
        for i in 0..250 {
            ob.push(1000 + i, "telemetry", &json!({ "cpu": { "util_pct": i } })).unwrap();
        }
        let h = hub(false);
        assert_eq!(flush(&ob, &h).await, 0);
        assert_eq!(ob.len(), 250, "nothing lost while the hub is away");
        *h.up.lock().unwrap() = true;
        assert_eq!(flush(&ob, &h).await, 250);
        let sizes: Vec<usize> = h.got.lock().unwrap().iter().map(Vec::len).collect();
        assert_eq!(sizes, vec![120, 120, 10]);
        assert_eq!(h.got.lock().unwrap()[0][0]["ts"], 1000, "oldest first");
        assert_eq!(ob.len(), 0);
    }

    #[test]
    fn ack_keeps_lines_added_meanwhile() {
        let dir = tempfile::tempdir().unwrap();
        let ob = Outbox::new(file(dir.path()));
        ob.push(1, "telemetry", &json!({})).unwrap();
        let batch = ob.peek();
        ob.push(2, "telemetry", &json!({})).unwrap();
        ob.ack(batch.len()).unwrap();
        assert_eq!(ob.peek().len(), 1);
        assert!(ob.peek()[0].contains("\"ts\":2"));
    }

    #[test]
    fn trims_by_age_and_size() {
        let dir = tempfile::tempdir().unwrap();
        let ob = Outbox::new(file(dir.path()));
        let now = 10 * KEEP_MS;
        ob.push(now - KEEP_MS - 1, "telemetry", &json!({})).unwrap();
        ob.push(now - 5, "telemetry", &json!({})).unwrap();
        assert_eq!(ob.trim(now).unwrap(), 1);
        assert_eq!(ob.len(), 1);
        assert_eq!(ob.trim(now).unwrap(), 0, "nothing more to drop");
        // a missing outbox is just empty
        let none = Outbox::new(dir.path().join("nope.jsonl"));
        assert_eq!((none.len(), none.peek().len()), (0, 0));
    }

    #[test]
    fn telemetry_is_trimmed_to_what_the_hub_keeps() {
        let t = json!({ "cpu": { "util_pct": 12.0, "temp_c": 40.0, "per_core": [1, 2, 3] }, "memory": { "used_bytes": 4, "total_bytes": 16, "swap": 9 },
                        "gpus": [{ "util_pct": 3.0, "temp_c": 45.0, "name": "RTX" }], "disks": [{ "x": 1 }] });
        let small = trim_telemetry(&t);
        assert_eq!(gd_mod_hub::telemetry_metrics(&small), gd_mod_hub::telemetry_metrics(&t));
        assert!(small.get("disks").is_none());
    }
}
