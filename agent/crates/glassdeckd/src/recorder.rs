//! The hub's recorder (docs/CYBER.md step 6b): while the hub is on, it feeds
//! this PC's own telemetry (every 10 s) and network snapshot (every minute)
//! into the hub's history, and applies retention hourly. It reads through
//! the router like any caller, as an internal device with only monitor.read.
//! Other PCs report to the hub in step 7.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

use futures::StreamExt;
use gd_core::{Caller, DeviceId, Router, SessionId, error};
use gd_mod_hub::{HubModule, now_ms};
use serde_json::json;
use tokio_util::sync::CancellationToken;

pub const SNAPSHOT_EVERY: Duration = Duration::from_secs(60);
pub const TELEMETRY_EVERY_MS: u64 = 10_000;
pub const PRUNE_EVERY: Duration = Duration::from_secs(3600);

pub fn caller() -> Caller {
    Caller {
        device: DeviceId("hub-recorder".into()),
        name: "hub recorder".into(),
        scopes: BTreeSet::from(["monitor.read".to_string()]),
        session: SessionId(0),
    }
}

pub async fn run(router: Arc<Router>, hub: Arc<HubModule>, host: String, stop: CancellationToken) {
    tracing::info!(%host, "hub recorder on");
    tokio::spawn(telemetry(router.clone(), hub.clone(), host.clone(), stop.clone()));
    let mut snap = tokio::time::interval(SNAPSHOT_EVERY);
    let mut prune = tokio::time::interval(PRUNE_EVERY);
    let mut warned = false;
    loop {
        tokio::select! {
            _ = stop.cancelled() => return,
            _ = snap.tick() => {
                match router.call(&caller(), stop.child_token(), "net.snapshot", json!({})).await {
                    Ok(v) => {
                        let (hub, host) = (hub.clone(), host.clone());
                        match tokio::task::spawn_blocking(move || hub.ingest_snapshot(&host, now_ms(), &v)).await {
                            Ok(Ok(n)) if n > 0 => tracing::debug!(events = n, "hub: network changes recorded"),
                            Ok(Err(e)) => tracing::warn!(error = %e.message, "hub: couldn't record the snapshot"),
                            _ => {}
                        }
                    }
                    // the net module is switched off on this PC: nothing to record, ever
                    Err(e) if absent(e.code) => {
                        if !warned { warned = true; tracing::info!("hub: net module is off; not recording network history"); }
                    }
                    Err(e) if !warned => { warned = true; tracing::warn!(error = %e.message, "hub: no network snapshot to record"); }
                    Err(_) => {}
                }
            }
            _ = prune.tick() => {
                let hub = hub.clone();
                if let Ok(Err(e)) = tokio::task::spawn_blocking(move || hub.prune()).await {
                    tracing::warn!(error = %e.message, "hub: retention failed");
                }
            }
        }
    }
}

/// A module that isn't registered (switched off in config) answers this way.
fn absent(code: i32) -> bool {
    code == error::METHOD_NOT_FOUND
}

/// Returns when stopping, or at once when the system module is off.
pub async fn telemetry(router: Arc<Router>, hub: Arc<HubModule>, host: String, stop: CancellationToken) {
    loop {
        match router
            .subscribe(&caller(), stop.child_token(), "system.telemetry", json!({ "interval_ms": TELEMETRY_EVERY_MS }))
            .await
        {
            Ok(mut s) => {
                while let Some(t) = tokio::select! { _ = stop.cancelled() => None, v = s.next() => v } {
                    let (hub, host) = (hub.clone(), host.clone());
                    if let Ok(Err(e)) =
                        tokio::task::spawn_blocking(move || hub.ingest_telemetry(&host, now_ms(), &t)).await
                    {
                        tracing::warn!(error = %e.message, "hub: couldn't record telemetry");
                    }
                }
            }
            Err(e) if absent(e.code) => {
                tracing::info!("hub: system module is off; not recording telemetry history");
                return;
            }
            Err(e) => tracing::warn!(error = %e.message, "hub: no telemetry to record"),
        }
        // the stream ended or never started: try again later, unless stopping
        tokio::select! { _ = stop.cancelled() => return, _ = tokio::time::sleep(Duration::from_secs(60)) => {} }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use gd_core::{AuditLog, SchemaStore};

    /// With system and net switched off (not registered), the recorder doesn't
    /// spin: telemetry returns at once, and the snapshot loop just idles.
    #[tokio::test]
    async fn modules_switched_off_are_skipped_quietly() {
        let dir = tempfile::tempdir().unwrap();
        let router = Arc::new(Router::new(SchemaStore::new(), AuditLog::new(dir.path().join("audit.jsonl"))));
        let hub = gd_mod_hub::hub(dir.path().to_path_buf(), Some(&json!({ "enabled": true })));
        let stop = CancellationToken::new();
        let t = tokio::time::timeout(
            Duration::from_secs(2),
            telemetry(router.clone(), hub.clone(), "h".into(), stop.clone()),
        )
        .await;
        assert!(t.is_ok(), "telemetry gave up instead of retrying forever");
        let e = router.call(&caller(), stop.child_token(), "net.snapshot", json!({})).await.unwrap_err();
        assert!(absent(e.code), "an unregistered module reads as absent: {}", e.code);
    }
}
