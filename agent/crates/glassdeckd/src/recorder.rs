//! The hub's recorder (docs/CYBER.md step 6b): while the hub is on, it feeds
//! this PC's own telemetry (every 10 s) and network snapshot (every minute)
//! into the hub's history, and applies retention hourly. It reads through
//! the router like any caller, as an internal device with only monitor.read.
//! Other PCs report to the hub in step 7.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

use futures::StreamExt;
use gd_core::{Caller, DeviceId, Router, SessionId};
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

async fn telemetry(router: Arc<Router>, hub: Arc<HubModule>, host: String, stop: CancellationToken) {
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
            Err(e) => tracing::warn!(error = %e.message, "hub: no telemetry to record"),
        }
        // the stream ended or never started: try again later, unless stopping
        tokio::select! { _ = stop.cancelled() => return, _ = tokio::time::sleep(Duration::from_secs(60)) => {} }
    }
}
