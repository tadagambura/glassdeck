//! GlassDeck `net` module: what this host can see of the network, for the
//! Cyber Networking map (docs/CYBER.md).
//!
//! `net.snapshot` (Read, `monitor.read`) returns interfaces, routes, the
//! kernel's neighbour table and Tailscale's view of the tailnet. Everything
//! comes from fixed commands with fixed arguments (`ip -j ...`,
//! `tailscale status --json`), never from deck input. A source that's missing
//! shows up in `notes`, never as made-up data. Schemas: `protocol/v1/net.schema.json`.

use std::sync::Arc;

use gd_core::{CallCtx, CapStatus, Capability, Host, MethodSpec, Module, Risk, RpcError, async_trait};
use serde_json::{Value, json};

pub const SCHEMAS: &str = include_str!("../../../../protocol/v1/net.schema.json");

pub fn schema_id(name: &str) -> String {
    format!("urn:glassdeck:v1:net:{name}")
}

static METHODS: &[MethodSpec] = &[MethodSpec {
    name: "snapshot",
    scope: "monitor.read",
    risk: Risk::Read,
    params_schema: "urn:glassdeck:v1:net:SnapshotParams",
    result_schema: "urn:glassdeck:v1:net:SnapshotResult",
}];

/// Runs one of the fixed commands below and returns its stdout. Tests use fixtures.
#[async_trait]
pub trait Source: Send + Sync {
    async fn run(&self, argv: &'static [&'static str]) -> Result<String, String>;
}

pub const IP_ADDR: &[&str] = &["ip", "-j", "addr", "show"];
pub const IP_ROUTE: &[&str] = &["ip", "-j", "route", "show"];
pub const IP_NEIGH: &[&str] = &["ip", "-j", "neigh", "show"];
pub const TS_STATUS: &[&str] = &["tailscale", "status", "--json"];

/// The real commands, run off the async threads.
pub struct Commands;

#[async_trait]
impl Source for Commands {
    async fn run(&self, argv: &'static [&'static str]) -> Result<String, String> {
        let out = tokio::task::spawn_blocking(move || std::process::Command::new(argv[0]).args(&argv[1..]).output())
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| {
                if e.kind() == std::io::ErrorKind::NotFound {
                    format!("{} isn't installed", argv[0])
                } else {
                    e.to_string()
                }
            })?;
        if !out.status.success() {
            let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
            return Err(if err.is_empty() { format!("{} failed", argv.join(" ")) } else { err });
        }
        String::from_utf8(out.stdout).map_err(|e| e.to_string())
    }
}

pub fn module() -> Arc<dyn Module> {
    Arc::new(NetModule::new(Arc::new(Commands)))
}

pub struct NetModule {
    src: Arc<dyn Source>,
}

fn kind(name: &str, link_type: &str) -> &'static str {
    if link_type == "loopback" || name == "lo" {
        "loopback"
    } else if name.starts_with("tailscale") {
        "tailscale"
    } else if name == "docker0" || name.starts_with("br-") {
        "docker"
    } else if name.starts_with("veth") {
        "veth"
    } else if name.starts_with("wl") {
        "wifi"
    } else if name.starts_with("en") || name.starts_with("eth") {
        "ethernet"
    } else if name.starts_with("virbr") || name.starts_with("br") {
        "bridge"
    } else {
        "other"
    }
}

fn s(v: &Value, k: &str) -> Option<String> {
    v.get(k).and_then(Value::as_str).filter(|x| !x.is_empty()).map(str::to_string)
}

fn strs(v: &Value, k: &str) -> Vec<String> {
    v.get(k)
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect())
        .unwrap_or_default()
}

/// `ip -j addr show` → interfaces.
pub fn interfaces(text: &str) -> Result<Vec<Value>, String> {
    let v: Vec<Value> = serde_json::from_str(text).map_err(|e| format!("ip addr: {e}"))?;
    Ok(v.iter()
        .filter_map(|i| {
            let name = s(i, "ifname")?;
            let lt = s(i, "link_type").unwrap_or_default();
            let flags = strs(i, "flags");
            let has = |f: &str| flags.iter().any(|x| x == f);
            let up = has("UP") && (has("LOWER_UP") || s(i, "operstate").as_deref() == Some("UP"));
            let mac = s(i, "address").filter(|m| m != "00:00:00:00:00:00" && lt == "ether");
            let addrs: Vec<Value> = i
                .get("addr_info")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(|x| {
                            let prefix = x.get("prefixlen").and_then(Value::as_u64).unwrap_or(0).min(128);
                            Some(json!({ "addr": s(x, "local")?, "prefix": prefix }))
                        })
                        .collect()
                })
                .unwrap_or_default();
            Some(json!({ "kind": kind(&name, &lt), "name": name, "up": up, "mac": mac, "addrs": addrs }))
        })
        .collect())
}

/// `ip -j route show` → routes.
pub fn routes(text: &str) -> Result<Vec<Value>, String> {
    let v: Vec<Value> = serde_json::from_str(text).map_err(|e| format!("ip route: {e}"))?;
    Ok(v.iter()
        .filter_map(|r| {
            Some(
                json!({ "dst": s(r, "dst")?, "gateway": s(r, "gateway"), "dev": s(r, "dev")?, "src": s(r, "prefsrc") }),
            )
        })
        .collect())
}

/// `ip -j neigh show` → neighbours. FAILED and INCOMPLETE entries never
/// answered, so they aren't evidence of a device and are left out, as are
/// link-local and multicast addresses.
pub fn neighbours(text: &str) -> Result<Vec<Value>, String> {
    let v: Vec<Value> = serde_json::from_str(text).map_err(|e| format!("ip neigh: {e}"))?;
    Ok(v.iter()
        .filter_map(|n| {
            let state: Vec<String> = strs(n, "state").iter().map(|x| x.to_lowercase()).collect();
            if state.iter().any(|x| x == "failed" || x == "incomplete") {
                return None;
            }
            let ip = s(n, "dst")?;
            if ip.starts_with("fe80:") || ip.starts_with("ff") {
                return None;
            }
            Some(json!({ "ip": ip, "mac": s(n, "lladdr"), "dev": s(n, "dev")?, "state": state.join(",") }))
        })
        .collect())
}

fn peer(p: &Value) -> Value {
    let direct = s(p, "CurAddr").is_some();
    let active = p.get("Active").and_then(Value::as_bool).unwrap_or(false);
    // Go's zero time means "never" (or "online now")
    let last = s(p, "LastSeen").filter(|t| !t.starts_with("0001-"));
    json!({
        "host": s(p, "HostName").unwrap_or_else(|| "?".into()),
        "dns": s(p, "DNSName").unwrap_or_default().trim_end_matches('.'),
        "os": s(p, "OS").unwrap_or_default(),
        "ips": strs(p, "TailscaleIPs"),
        "online": p.get("Online").and_then(Value::as_bool).unwrap_or(false),
        "path": if direct { "direct" } else if active { "relay" } else { "idle" },
        "relay": s(p, "Relay"),
        "last_seen": last,
    })
}

/// `tailscale status --json` → the tailnet as this host sees it.
pub fn tailscale(text: &str) -> Result<Value, String> {
    let v: Value = serde_json::from_str(text).map_err(|e| format!("tailscale status: {e}"))?;
    let me = v.get("Self").map(peer).ok_or("tailscale status has no Self")?;
    let mut peers: Vec<Value> =
        v.get("Peer").and_then(Value::as_object).map(|m| m.values().map(peer).collect()).unwrap_or_default();
    peers.sort_by(|a, b| a["host"].as_str().cmp(&b["host"].as_str()));
    Ok(json!({ "state": s(&v, "BackendState").unwrap_or_default(), "self": me, "peers": peers }))
}

impl NetModule {
    pub fn new(src: Arc<dyn Source>) -> Self {
        Self { src }
    }

    pub async fn snapshot(&self) -> Result<Value, RpcError> {
        let mut notes = Vec::new();
        let ifs = self
            .src
            .run(IP_ADDR)
            .await
            .and_then(|t| interfaces(&t))
            .map_err(|e| RpcError::backend(format!("Can't read this PC's network interfaces: {e}")))?;
        let rts = self.src.run(IP_ROUTE).await.and_then(|t| routes(&t)).unwrap_or_else(|e| {
            notes.push(format!("No routes: {e}"));
            vec![]
        });
        let nbs = self.src.run(IP_NEIGH).await.and_then(|t| neighbours(&t)).unwrap_or_else(|e| {
            notes.push(format!("No neighbours: {e}"));
            vec![]
        });
        let ts = match self.src.run(TS_STATUS).await.and_then(|t| tailscale(&t)) {
            Ok(t) => t,
            Err(e) => {
                notes.push(format!("Tailscale: {e}"));
                Value::Null
            }
        };
        let now = time::OffsetDateTime::now_utc();
        let at = now
            .replace_nanosecond(0)
            .unwrap_or(now)
            .format(&time::format_description::well_known::Rfc3339)
            .map_err(|e| RpcError::backend(e.to_string()))?;
        Ok(
            json!({ "interfaces": ifs, "routes": rts, "neighbours": nbs, "tailscale": ts, "notes": notes, "taken_at": at }),
        )
    }
}

#[async_trait]
impl Module for NetModule {
    fn id(&self) -> &'static str {
        "net"
    }

    async fn probe(&self, _host: &Host) -> Vec<Capability> {
        let c = Capability::available("net.snapshot", 1, &["snapshot"]);
        vec![match self.src.run(IP_ADDR).await {
            Err(e) => Capability::available("net.snapshot", 1, &[])
                .with_status(CapStatus::Unsupported, format!("Can't list interfaces: {e}")),
            Ok(_) => match self.src.run(TS_STATUS).await {
                Ok(_) => c,
                Err(e) => c.with_status(CapStatus::Degraded, format!("No Tailscale view: {e}")),
            },
        }]
    }

    fn methods(&self) -> &'static [MethodSpec] {
        METHODS
    }

    async fn call(&self, _ctx: &CallCtx, method: &str, _params: Value) -> Result<Value, RpcError> {
        match method {
            "snapshot" => self.snapshot().await,
            _ => Err(RpcError::method_not_found()),
        }
    }
}
