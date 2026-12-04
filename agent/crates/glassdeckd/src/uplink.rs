//! The uplink to the controller (docs/REGISTRY.md §1, §3): one pinned
//! connection from this agent to the N95, which carries `registry.checkin`
//! (here) and the hub's `hub.report` (the hub's pusher, on `client()`).
//!
//! - Pairing is a one-time owner step: `glassdeck controller pair <addr>`, the
//!   same code-and-words ceremony as a deck, with this agent's own key, so
//!   its identity at the controller is the fingerprint decks already pin.
//!   The result is `<state>/uplink.json`. Without that file there's no uplink.
//! - It never blocks startup: everything runs in a spawned task, and an
//!   unreachable controller only means retries with backoff and jitter.
//! - A check-in reads this PC through the router like any caller, with
//!   monitor.read only, and reports null for what it can't read.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::StreamExt;
use gd_client::{Client, Options, PairedHost};
use gd_core::{Caller, DeviceId, Router, SessionId};
use gd_net::Identity;
use serde_json::{Value, json};
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;

pub const CHECKIN_EVERY: Duration = Duration::from_secs(60);
const BACKOFF_MIN: Duration = Duration::from_secs(5);
const BACKOFF_MAX: Duration = Duration::from_secs(300);

pub fn file(state: &Path) -> PathBuf {
    state.join("uplink.json")
}

pub struct Uplink {
    client: Mutex<Option<Arc<Client>>>,
    up: watch::Sender<bool>,
    pub controller: PairedHost,
}

// client() and watch() are the hub pusher's way in (docs/REGISTRY.md §1); it lands next.
#[allow(dead_code)]
impl Uplink {
    /// The live pinned connection to the controller, or None while it's down.
    pub fn client(&self) -> Option<Arc<Client>> {
        self.client.lock().ok().and_then(|c| c.clone())
    }

    /// Ticks on every (re)connect; `borrow()` is true while connected.
    pub fn watch(&self) -> watch::Receiver<bool> {
        self.up.subscribe()
    }

    fn set(&self, c: Option<Arc<Client>>) {
        let up = c.is_some();
        if let Ok(mut g) = self.client.lock() {
            *g = c;
        }
        self.up.send_replace(up);
    }
}

/// Starts the uplink if this agent is paired with a controller. Returns at once.
pub fn start(state: &Path, identity: Identity, router: Arc<Router>, stop: CancellationToken) -> Option<Arc<Uplink>> {
    let text = std::fs::read_to_string(file(state)).ok()?;
    let controller: PairedHost = match serde_json::from_str(&text) {
        Ok(c) => c,
        Err(e) => {
            tracing::warn!(error = %e, "uplink.json isn't valid; no uplink");
            return None;
        }
    };
    let (up, _) = watch::channel(false);
    let u = Arc::new(Uplink { client: Mutex::new(None), up, controller });
    tokio::spawn(run(u.clone(), identity, router, stop));
    Some(u)
}

/// A little jitter (0..1 s) so a houseful of agents don't retry in step after a power cut.
fn jitter() -> Duration {
    let n = time::OffsetDateTime::now_utc().nanosecond();
    Duration::from_millis(u64::from(n % 1000))
}

pub fn next_backoff(cur: Duration) -> Duration {
    (cur * 2).clamp(BACKOFF_MIN, BACKOFF_MAX)
}

async fn run(u: Arc<Uplink>, identity: Identity, router: Arc<Router>, stop: CancellationToken) {
    let addr = u.controller.addr.clone();
    tracing::info!(controller = %u.controller.name, %addr, "uplink on");
    let mut backoff = BACKOFF_MIN;
    let mut warned = false;
    loop {
        let conn = tokio::select! {
            _ = stop.cancelled() => return,
            c = Client::connect(&u.controller, &identity, Options::default()) => c,
        };
        match conn {
            Ok(client) => {
                tracing::info!(%addr, "uplink connected");
                backoff = BACKOFF_MIN;
                warned = false;
                u.set(Some(client.clone()));
                let closed = client.closed();
                let mut tick = tokio::time::interval(CHECKIN_EVERY);
                loop {
                    tokio::select! {
                        _ = stop.cancelled() => { client.close(); u.set(None); return; }
                        _ = closed.cancelled() => break,
                        _ = tick.tick() => {
                            let report = gather(&router, &stop).await;
                            match client.call("registry.checkin", report).await {
                                Ok(r) => tracing::debug!(trust = %r["trust"], "checked in"),
                                Err(e) => { tracing::warn!(error = %e, "check-in failed"); break; }
                            }
                        }
                    }
                }
                u.set(None);
                client.close();
                tracing::info!(%addr, "uplink lost; reconnecting");
            }
            Err(e) => {
                // one warning per outage, then quiet retries
                if !warned {
                    tracing::warn!(error = %e, %addr, "can't reach the controller; will keep trying");
                    warned = true;
                }
            }
        }
        tokio::select! {
            _ = stop.cancelled() => return,
            _ = tokio::time::sleep(backoff + jitter()) => {}
        }
        backoff = next_backoff(backoff);
    }
}

fn caller() -> Caller {
    Caller {
        device: DeviceId("uplink".into()),
        name: "uplink".into(),
        scopes: BTreeSet::from(["monitor.read".to_string()]),
        session: SessionId(0),
    }
}

/// Reads this PC through the router and builds the check-in.
async fn gather(router: &Router, stop: &CancellationToken) -> Value {
    let info = router.call(&caller(), stop.child_token(), "system.info", json!({})).await.ok();
    let snap = router.call(&caller(), stop.child_token(), "net.snapshot", json!({})).await.ok();
    let tel =
        match router.subscribe(&caller(), stop.child_token(), "system.telemetry", json!({ "interval_ms": 1000 })).await
        {
            Ok(mut s) => tokio::time::timeout(Duration::from_secs(5), s.next()).await.ok().flatten(),
            Err(_) => None,
        };
    let dns = std::fs::read_to_string("/etc/resolv.conf").map(|t| nameservers(&t)).unwrap_or_default();
    build_checkin(info.as_ref(), snap.as_ref(), tel.as_ref(), &dns, env!("CARGO_PKG_VERSION"))
}

pub fn nameservers(resolv: &str) -> Vec<String> {
    resolv
        .lines()
        .filter_map(|l| l.trim().strip_prefix("nameserver"))
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .take(8)
        .collect()
}

fn v4_net(addr: &str, prefix: u32) -> Option<String> {
    let ip: std::net::Ipv4Addr = addr.parse().ok()?;
    if prefix > 32 {
        return None;
    }
    let mask = if prefix == 0 { 0 } else { u32::MAX << (32 - prefix) };
    Some(format!("{}/{prefix}", std::net::Ipv4Addr::from(u32::from(ip) & mask)))
}

/// The `registry.checkin` params from what the modules reported. Missing
/// readings stay null or empty: nothing is filled in.
pub fn build_checkin(
    info: Option<&Value>,
    snap: Option<&Value>,
    tel: Option<&Value>,
    dns: &[String],
    version: &str,
) -> Value {
    let hostname = info.and_then(|i| i["hostname"].as_str()).unwrap_or("unknown");
    let os = info
        .map(|i| format!("{} {}", i["os"]["name"].as_str().unwrap_or(""), i["os"]["version"].as_str().unwrap_or("")))
        .map(|s| s.trim().to_string())
        .unwrap_or_default();
    let empty = vec![];
    let ifs = snap.and_then(|s| s["interfaces"].as_array()).unwrap_or(&empty);
    let interfaces: Vec<Value> = ifs
        .iter()
        .filter(|i| matches!(i["kind"].as_str(), Some("ethernet" | "wifi" | "tailscale")))
        .take(16)
        .map(|i| {
            json!({
                "name": i["name"], "kind": i["kind"], "mac": i["mac"], "up": i["up"].as_bool().unwrap_or(false),
                "addrs": i["addrs"].as_array().unwrap_or(&empty).iter()
                    .filter_map(|a| Some(format!("{}/{}", a["addr"].as_str()?, a["prefix"].as_u64()?)))
                    .take(16).collect::<Vec<_>>(),
                // not read yet: shown as unavailable, never guessed
                "ssid": null, "signal_dbm": null, "speed_mbps": null,
            })
        })
        .collect();
    let gw = snap
        .and_then(|s| s["routes"].as_array())
        .and_then(|r| r.iter().find(|r| r["dst"] == "default" && r["gateway"].is_string()))
        .cloned();
    let subnet = gw.as_ref().and_then(|g| {
        let dev = g["dev"].as_str()?;
        let i = ifs.iter().find(|i| i["name"] == dev)?;
        i["addrs"].as_array()?.iter().find_map(|a| v4_net(a["addr"].as_str()?, a["prefix"].as_u64()? as u32))
    });
    let neighbours: Vec<Value> = snap
        .and_then(|s| s["neighbours"].as_array())
        .unwrap_or(&empty)
        .iter()
        .filter_map(|n| n["ip"].as_str())
        .filter(|ip| ip.parse::<std::net::Ipv4Addr>().is_ok())
        .take(256)
        .map(|ip| json!(ip))
        .collect();
    let mut services = vec![json!({ "name": "glassdeckd", "running": true })];
    // no Tailscale object means "can't tell" (not installed or unreadable), not
    // "down": leave it out rather than report a false failure
    if let Some(ts) = snap.map(|s| &s["tailscale"]).filter(|t| t.is_object()) {
        services.push(json!({ "name": "tailscaled", "running": ts["state"] == "Running" }));
    }
    let health = tel.map(|t| {
        let used = t.pointer("/memory/used_bytes").and_then(Value::as_f64);
        let total = t.pointer("/memory/total_bytes").and_then(Value::as_f64).filter(|t| *t > 0.0);
        json!({
            "cpu_pct": t.pointer("/cpu/util_pct").and_then(Value::as_f64).map(|v| v.clamp(0.0, 100.0)),
            "memory_pct": used.zip(total).map(|(u, t)| (100.0 * u / t).clamp(0.0, 100.0)),
            "uptime_s": t["uptime_s"].as_u64(),
        })
    });
    json!({
        "hostname": hostname, "os": os, "agent_version": version,
        "interfaces": interfaces,
        "gateway": gw.as_ref().map(|g| g["gateway"].clone()).unwrap_or(Value::Null),
        "subnet": subnet, "dns": dns, "services": services, "health": health,
        "neighbours": neighbours, "controller": false,
    })
}

/// `glassdeck controller pair <addr>`: the one-time owner step.
pub async fn pair(state: &Path, host_key: &Path, addr: &str, my_name: &str) -> Result<(), String> {
    use std::io::{BufRead, Write};
    let identity = Identity::load_or_create(host_key, my_name).map_err(|e| e.to_string())?;
    print!("On the controller, run `glassdeck pair` and type the 6-digit code it shows: ");
    let _ = std::io::stdout().flush();
    let mut code = String::new();
    std::io::stdin().lock().read_line(&mut code).map_err(|e| e.to_string())?;
    let host = gd_client::pair(addr, code.trim(), my_name, &identity, async |words: [String; 4]| {
        println!("Check these four words match the controller's: {}", words.join(" "));
        print!("Do they match? [y/N] ");
        let _ = std::io::stdout().flush();
        let mut yes = String::new();
        std::io::stdin().lock().read_line(&mut yes).is_ok() && yes.trim().eq_ignore_ascii_case("y")
    })
    .await
    .map_err(|e| e.to_string())?;
    let bytes = serde_json::to_vec_pretty(&host).map_err(|e| e.to_string())?;
    gd_net::fsutil::write_private(&file(state), &bytes).map_err(|e| e.to_string())?;
    println!("Paired with controller {} ({}). Restart the agent to start checking in.", host.name, host.addr);
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn mock_snap() -> Value {
        let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../dev/mock-net.json");
        serde_json::from_str(&std::fs::read_to_string(p).unwrap()).unwrap()
    }

    #[test]
    fn checkin_from_real_shaped_data_passes_the_schema() {
        let snap = mock_snap();
        let info = json!({ "hostname": "Archie-MS-7D46", "os": { "name": "Ubuntu", "version": "24.04" } });
        let tel = json!({ "cpu": { "util_pct": 12.5 }, "memory": { "used_bytes": 4.0, "total_bytes": 16.0 }, "uptime_s": 99 });
        let c = build_checkin(Some(&info), Some(&snap), Some(&tel), &["192.168.1.254".into()], "0.1.0");
        let mut s = gd_core::SchemaStore::new();
        s.add_bundle(&serde_json::from_str(gd_mod_registry::SCHEMAS).unwrap()).unwrap();
        s.check(&gd_mod_registry::schema_id("CheckinParams"), &c).unwrap();
        assert_eq!(c["hostname"], "Archie-MS-7D46");
        assert_eq!(c["gateway"], "192.168.1.254");
        assert_eq!(c["subnet"], "192.168.1.0/24");
        assert_eq!(c["health"]["memory_pct"], 25.0);
        assert!(c["interfaces"].as_array().unwrap().iter().all(|i| i["kind"] != "docker"));
        assert!(c["interfaces"][0]["ssid"].is_null(), "unread, so null");
        let mut bare = snap.clone();
        bare["tailscale"] = Value::Null;
        let c = build_checkin(Some(&info), Some(&bare), None, &[], "0.1.0");
        assert!(!c["services"].as_array().unwrap().iter().any(|s| s["name"] == "tailscaled"), "unknown isn't down");
    }

    #[test]
    fn nothing_read_means_nothing_invented() {
        let c = build_checkin(None, None, None, &[], "0.1.0");
        assert_eq!(c["interfaces"], json!([]));
        assert!(c["gateway"].is_null() && c["subnet"].is_null() && c["health"].is_null());
        assert_eq!(c["services"], json!([{ "name": "glassdeckd", "running": true }]));
    }

    #[test]
    fn resolv_and_backoff() {
        assert_eq!(nameservers("# x\nnameserver 127.0.0.53\nsearch lan\nnameserver ::1\n"), ["127.0.0.53", "::1"]);
        let mut b = BACKOFF_MIN;
        for _ in 0..20 {
            b = next_backoff(b);
        }
        assert_eq!(b, BACKOFF_MAX);
    }

    #[test]
    fn no_file_no_uplink() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!file(dir.path()).exists());
    }
}
