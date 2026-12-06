//! GlassDeck `net` module: what this host can see of the network, for the
//! Cyber Networking map (docs/CYBER.md).
//!
//! `net.snapshot` (Read, `monitor.read`) returns interfaces, routes, the
//! kernel's neighbour table, Tailscale's view of the tailnet and Docker's
//! networks and containers. Everything comes from fixed commands with fixed
//! arguments (`ip -j ...`, `tailscale status --json`) or fixed read-only GETs
//! on the Docker socket, never from deck input. The one exception is a name
//! lookup for a LAN address read from the neighbour table (`names`). A source that's missing
//! shows up in `notes`, never as made-up data. Schemas: `protocol/v1/net.schema.json`.

pub mod names;
pub mod wan;

use std::sync::Arc;
use std::time::Duration;

use futures::stream::BoxStream;
use gd_core::{CallCtx, CapStatus, Capability, Host, MethodSpec, Module, Risk, RpcError, TopicSpec, async_trait};
use serde_json::{Value, json};

pub const SCHEMAS: &str = include_str!("../../../../protocol/v1/net.schema.json");

pub fn schema_id(name: &str) -> String {
    format!("urn:glassdeck:v1:net:{name}")
}

static METHODS: &[MethodSpec] = &[
    MethodSpec {
        name: "wake",
        scope: "power.shutdown",
        risk: Risk::Consequential,
        params_schema: "urn:glassdeck:v1:net:HostParams",
        result_schema: "urn:glassdeck:v1:net:HostActionResult",
    },
    MethodSpec {
        name: "shutdown",
        scope: "power.shutdown",
        risk: Risk::Destructive,
        params_schema: "urn:glassdeck:v1:net:HostParams",
        result_schema: "urn:glassdeck:v1:net:HostActionResult",
    },
    MethodSpec {
        name: "snapshot",
        scope: "monitor.read",
        risk: Risk::Read,
        params_schema: "urn:glassdeck:v1:net:SnapshotParams",
        result_schema: "urn:glassdeck:v1:net:SnapshotResult",
    },
    MethodSpec {
        name: "connections",
        scope: "monitor.read",
        risk: Risk::Read,
        params_schema: "urn:glassdeck:v1:net:ConnectionsParams",
        result_schema: "urn:glassdeck:v1:net:ConnectionsResult",
    },
    MethodSpec {
        name: "wan",
        scope: "monitor.read",
        risk: Risk::Read,
        params_schema: "urn:glassdeck:v1:net:WanParams",
        result_schema: "urn:glassdeck:v1:net:WanResult",
    },
];

static TOPICS: &[TopicSpec] = &[TopicSpec {
    name: "wan",
    scope: "monitor.read",
    schema: "urn:glassdeck:v1:net:WanResult",
    min_interval_ms: 10_000,
}];

/// The kernel's socket tables, and which process owns each socket inode.
/// The real one reads /proc; tests give fixed text.
pub trait Sockets: Send + Sync {
    /// The text of /proc/net/<table>, for tcp, tcp6, udp and udp6.
    fn table(&self, table: &'static str) -> Result<String, String>;
    /// inode → (pid, process name), for the processes this user can see into.
    fn owners(&self) -> std::collections::HashMap<u64, (u32, String)>;
}

/// /proc on Linux.
pub struct Proc;

impl Sockets for Proc {
    fn table(&self, table: &'static str) -> Result<String, String> {
        std::fs::read_to_string(format!("/proc/net/{table}")).map_err(|e| e.to_string())
    }

    fn owners(&self) -> std::collections::HashMap<u64, (u32, String)> {
        let mut out = std::collections::HashMap::new();
        let Ok(dir) = std::fs::read_dir("/proc") else { return out };
        for e in dir.flatten() {
            let Some(pid) = e.file_name().to_str().and_then(|s| s.parse::<u32>().ok()) else { continue };
            // fds of other users' processes aren't readable: those sockets stay unowned
            let Ok(fds) = std::fs::read_dir(e.path().join("fd")) else { continue };
            let name = std::fs::read_to_string(e.path().join("comm")).unwrap_or_default().trim().to_string();
            for fd in fds.flatten() {
                if let Ok(link) = std::fs::read_link(fd.path())
                    && let Some(inode) = link
                        .to_str()
                        .and_then(|l| l.strip_prefix("socket:["))
                        .and_then(|l| l.strip_suffix(']'))
                        .and_then(|n| n.parse().ok())
                {
                    out.entry(inode).or_insert_with(|| (pid, name.clone()));
                }
            }
        }
        out
    }
}

const TCP_STATES: [&str; 12] = [
    "",
    "established",
    "syn_sent",
    "syn_recv",
    "fin_wait1",
    "fin_wait2",
    "time_wait",
    "close",
    "close_wait",
    "last_ack",
    "listen",
    "closing",
];

/// "0100007F:1F90" (or the 32-hex-digit IPv6 form) → ("127.0.0.1", 8080).
/// /proc prints each 32-bit word in host (little-endian) order.
pub fn proc_addr(s: &str) -> Option<(String, u16)> {
    let (h, p) = s.split_once(':')?;
    let port = u16::from_str_radix(p, 16).ok()?;
    let words: Vec<u32> =
        (0..h.len() / 8).map(|i| u32::from_str_radix(&h[i * 8..i * 8 + 8], 16)).collect::<Result<_, _>>().ok()?;
    let ip = match words.len() {
        1 => std::net::IpAddr::V4(std::net::Ipv4Addr::from(words[0].swap_bytes())),
        4 => {
            let mut b = [0u8; 16];
            for (i, w) in words.iter().enumerate() {
                b[i * 4..i * 4 + 4].copy_from_slice(&w.to_le_bytes());
            }
            let v6 = std::net::Ipv6Addr::from(b);
            match v6.to_ipv4_mapped() {
                Some(v4) => std::net::IpAddr::V4(v4),
                None => std::net::IpAddr::V6(v6),
            }
        }
        _ => return None,
    };
    Some((ip.to_string(), port))
}

/// One /proc/net table → connections. UDP has no states, so a bound socket
/// with no peer is "listen" and one with a peer "established".
pub fn parse_table(proto: &str, text: &str, owners: &std::collections::HashMap<u64, (u32, String)>) -> Vec<Value> {
    text.lines()
        .skip(1)
        .filter_map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            let (local, lport) = proc_addr(f.get(1)?)?;
            let (remote, rport) = proc_addr(f.get(2)?)?;
            let st = usize::from_str_radix(f.get(3)?, 16).ok()?;
            let inode: u64 = f.get(9)?.parse().ok()?;
            let state = if proto.starts_with("udp") {
                if rport == 0 { "listen" } else { "established" }
            } else {
                TCP_STATES.get(st).copied().unwrap_or("unknown")
            };
            let own = owners.get(&inode);
            Some(json!({
                "proto": if proto.starts_with("tcp") { "tcp" } else { "udp" },
                "local": local, "local_port": lport,
                "remote": if rport == 0 { Value::Null } else { json!(remote) },
                "remote_port": if rport == 0 { Value::Null } else { json!(rport) },
                "state": state,
                "pid": own.map(|o| o.0), "process": own.map(|o| o.1.clone()),
            }))
        })
        .collect()
}

/// Runs one of the fixed commands below and returns its stdout. Tests use fixtures.
#[async_trait]
pub trait Source: Send + Sync {
    async fn run(&self, argv: &'static [&'static str]) -> Result<String, String>;
    /// GET `path` from the Docker Engine API; the body on 200.
    async fn docker(&self, path: &'static str) -> Result<String, String>;
    /// Sends one ping to a known host of Tada's, so it lands in the neighbour
    /// table. Only ever called with an address from the agent's own config.
    async fn ping(&self, _ip: std::net::Ipv4Addr) -> Result<(), String> {
        Err("no pinger".into())
    }
}

/// A machine of Tada's the agent pings so the neighbour table has it:
/// `modules.net.known_hosts` = [{ "host": "archie-n95", "ip": "192.168.1.65" }].
/// Only private IPv4 addresses are accepted; nothing else is ever probed.
#[derive(Clone, Debug, PartialEq)]
pub struct Known {
    pub host: String,
    pub ip: std::net::Ipv4Addr,
    /// For Wake-on-LAN from this agent.
    pub mac: Option<[u8; 6]>,
    /// `ssh -i key user@ip poweroff`: the host restricts the key to a forced
    /// command that accepts only `poweroff` (like archie-remote-poweroff).
    pub shutdown: Option<(String, String)>,
}

fn parse_mac(t: &str) -> Option<[u8; 6]> {
    let b: Vec<u8> = t.split([':', '-']).filter_map(|x| u8::from_str_radix(x, 16).ok()).collect();
    <[u8; 6]>::try_from(b).ok().filter(|m| *m != [0; 6] && *m != [0xff; 6])
}

/// One magic packet (6 x 0xff, then the MAC 16 times).
pub fn magic_packet(mac: [u8; 6]) -> Vec<u8> {
    let mut p = vec![0xffu8; 6];
    for _ in 0..16 {
        p.extend_from_slice(&mac);
    }
    p
}

/// Reads `known_hosts` from the module's config. Bad or public entries are skipped.
pub fn known_hosts(cfg: Option<&Value>) -> Vec<Known> {
    cfg.and_then(|c| c.get("known_hosts"))
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|k| {
                    let host = s(k, "host").filter(|h| !h.is_empty() && h.len() <= 200)?;
                    let ip: std::net::Ipv4Addr = s(k, "ip")?.parse().ok()?;
                    let mac = s(k, "mac").and_then(|m| parse_mac(&m));
                    let shutdown = match (s(k, "shutdown_user"), s(k, "shutdown_key")) {
                        (Some(u), Some(key))
                            if u.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') =>
                        {
                            Some((u, key))
                        }
                        _ => None,
                    };
                    ip.is_private().then_some(Known { host, ip, mac, shutdown })
                })
                .take(32)
                .collect()
        })
        .unwrap_or_default()
}

/// `modules.net.scan_lan`: whether to sweep the LAN (approved by Tada).
pub fn scan_lan(cfg: Option<&Value>) -> bool {
    cfg.and_then(|c| c.get("scan_lan")).and_then(Value::as_bool).unwrap_or(false)
}

/// At most one LAN sweep every ten minutes.
pub const SCAN_EVERY: Duration = Duration::from_secs(600);

/// The /24 (or smaller) private IPv4 LAN behind the default route, from the
/// snapshot's own interfaces and routes: every host address but this PC's.
pub fn lan_targets(ifs: &[Value], rts: &[Value]) -> Vec<std::net::Ipv4Addr> {
    let Some(dev) = rts.iter().find(|r| r["dst"] == "default").and_then(|r| r["dev"].as_str()) else { return vec![] };
    let Some(i) = ifs.iter().find(|i| i["name"] == dev) else { return vec![] };
    for a in i["addrs"].as_array().into_iter().flatten() {
        let (Some(ip), Some(pre)) =
            (a["addr"].as_str().and_then(|x| x.parse::<std::net::Ipv4Addr>().ok()), a["prefix"].as_u64())
        else {
            continue;
        };
        if !ip.is_private() || !(24..=30).contains(&pre) {
            continue;
        }
        let mask = u32::MAX << (32 - pre);
        let net = u32::from(ip) & mask;
        return (net + 1..net + (!mask)).map(std::net::Ipv4Addr::from).filter(|x| *x != ip).collect();
    }
    vec![]
}

/// At most one round of known-host pings a minute.
pub const PROBE_EVERY: Duration = Duration::from_secs(60);

pub const DOCKER_NETWORKS: &str = "/networks";
pub const DOCKER_CONTAINERS: &str = "/containers/json?all=1";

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

    #[cfg(unix)]
    async fn docker(&self, path: &'static str) -> Result<String, String> {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let sock = std::env::var("DOCKER_HOST")
            .ok()
            .and_then(|h| h.strip_prefix("unix://").map(str::to_string))
            .unwrap_or_else(|| "/var/run/docker.sock".into());
        let io = async {
            let mut s = tokio::net::UnixStream::connect(&sock).await.map_err(|e| match e.kind() {
                std::io::ErrorKind::NotFound => "Docker isn't running here".to_string(),
                std::io::ErrorKind::PermissionDenied => "this user can't read the Docker socket".to_string(),
                _ => e.to_string(),
            })?;
            s.write_all(format!("GET {path} HTTP/1.0\r\nHost: docker\r\n\r\n").as_bytes())
                .await
                .map_err(|e| e.to_string())?;
            let mut buf = Vec::new();
            s.take(8 * 1024 * 1024).read_to_end(&mut buf).await.map_err(|e| e.to_string())?;
            Ok::<_, String>(buf)
        };
        let buf = tokio::time::timeout(std::time::Duration::from_secs(5), io)
            .await
            .map_err(|_| "Docker didn't answer".to_string())??;
        let text = String::from_utf8(buf).map_err(|e| e.to_string())?;
        let (head, body) = text.split_once("\r\n\r\n").ok_or("Docker sent a broken reply")?;
        if !head.starts_with("HTTP/1.0 200") && !head.starts_with("HTTP/1.1 200") {
            return Err(format!("Docker said {}", head.lines().next().unwrap_or("")));
        }
        Ok(body.to_string())
    }

    #[cfg(not(unix))]
    async fn docker(&self, _path: &'static str) -> Result<String, String> {
        Err("reading Docker isn't built for this OS yet".into())
    }

    async fn ping(&self, ip: std::net::Ipv4Addr) -> Result<(), String> {
        let a = ip.to_string();
        #[cfg(unix)]
        let args = ["-c", "1", "-W", "1", a.as_str()];
        #[cfg(not(unix))]
        let args = ["-n", "1", "-w", "1000", a.as_str()];
        let st = tokio::process::Command::new("ping")
            .args(args)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
        match tokio::time::timeout(Duration::from_secs(3), st).await {
            Ok(Ok(s)) if s.success() => Ok(()),
            Ok(Ok(_)) => Err(format!("{ip} didn't answer")),
            Ok(Err(e)) => Err(e.to_string()),
            Err(_) => Err(format!("{ip} timed out")),
        }
    }
}

pub fn module() -> Arc<dyn Module> {
    module_with(None)
}

/// The module with its `modules.net` config section (known hosts to ping).
pub fn module_with(cfg: Option<&Value>) -> Arc<dyn Module> {
    Arc::new(
        NetModule::new(Arc::new(Commands))
            .with_sockets(Arc::new(Proc))
            .with_known(known_hosts(cfg))
            .with_scan(scan_lan(cfg))
            .with_names(Arc::new(names::ReverseDns)),
    )
}

pub struct NetModule {
    src: Arc<dyn Source>,
    socks: Arc<dyn Sockets>,
    wan: Arc<dyn wan::Prober>,
    known: Vec<Known>,
    last_probe: std::sync::Mutex<Option<std::time::Instant>>,
    scan: bool,
    last_scan: std::sync::Mutex<Option<std::time::Instant>>,
    names: Option<names::Names>,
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

fn short(id: &str) -> String {
    id.chars().take(12).collect()
}

/// Docker's /networks and /containers/json → the map's view of Docker.
pub fn docker(networks: &str, containers: &str) -> Result<Value, String> {
    let n: Vec<Value> = serde_json::from_str(networks).map_err(|e| format!("docker networks: {e}"))?;
    let c: Vec<Value> = serde_json::from_str(containers).map_err(|e| format!("docker containers: {e}"))?;
    let nets: Vec<Value> = n
        .iter()
        .filter(|x| !matches!(s(x, "Driver").as_deref(), Some("null")))
        .filter_map(|x| {
            let cfg = x.pointer("/IPAM/Config").and_then(Value::as_array).cloned().unwrap_or_default();
            Some(json!({
                "id": short(&s(x, "Id")?), "name": s(x, "Name")?, "driver": s(x, "Driver").unwrap_or_default(),
                "subnets": cfg.iter().filter_map(|c| s(c, "Subnet")).collect::<Vec<_>>(),
                "gateway": cfg.iter().find_map(|c| s(c, "Gateway")),
            }))
        })
        .collect();
    let mut ctrs: Vec<Value> = c
        .iter()
        .filter_map(|x| {
            let name = x.get("Names").and_then(Value::as_array)?.first()?.as_str()?.trim_start_matches('/').to_string();
            let ports: Vec<Value> = x
                .get("Ports")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(|p| {
                            Some(json!({ "private": p.get("PrivatePort")?.as_u64()?, "public": p.get("PublicPort").and_then(Value::as_u64),
                                         "proto": s(p, "Type").unwrap_or_else(|| "tcp".into()), "ip": s(p, "IP") }))
                        })
                        .collect()
                })
                .unwrap_or_default();
            let networks: Vec<Value> = x
                .pointer("/NetworkSettings/Networks")
                .and_then(Value::as_object)
                .map(|m| m.iter().map(|(k, v)| json!({ "name": k, "ip": s(v, "IPAddress") })).collect())
                .unwrap_or_default();
            Some(json!({
                "id": short(&s(x, "Id")?), "name": name, "image": s(x, "Image").unwrap_or_default(),
                "state": s(x, "State").unwrap_or_default(), "status": s(x, "Status").unwrap_or_default(),
                "ports": ports, "networks": networks,
            }))
        })
        .collect();
    ctrs.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
    Ok(json!({ "networks": nets, "containers": ctrs }))
}

impl NetModule {
    /// With no socket source (until with_sockets), connections is unsupported.
    pub fn new(src: Arc<dyn Source>) -> Self {
        struct None_;
        impl Sockets for None_ {
            fn table(&self, _: &'static str) -> Result<String, String> {
                Err("no socket tables on this system".into())
            }
            fn owners(&self) -> std::collections::HashMap<u64, (u32, String)> {
                Default::default()
            }
        }
        Self {
            src,
            socks: Arc::new(None_),
            wan: Arc::new(wan::System),
            known: vec![],
            last_probe: Default::default(),
            scan: false,
            last_scan: Default::default(),
            names: None,
        }
    }

    pub fn with_sockets(mut self, socks: Arc<dyn Sockets>) -> Self {
        self.socks = socks;
        self
    }

    /// Looks up names for LAN neighbours. Without it they have none.
    pub fn with_names(mut self, r: Arc<dyn names::Resolver>) -> Self {
        self.names = Some(names::Names::new(r));
        self
    }

    pub fn with_scan(mut self, on: bool) -> Self {
        self.scan = on;
        self
    }

    /// Starts a ping of every address on the LAN, 32 at a time, at most once per SCAN_EVERY.
    async fn sweep(&self, ifs: &[Value], rts: &[Value]) {
        use futures::StreamExt;
        if !self.scan {
            return;
        }
        {
            let mut last = self.last_scan.lock().unwrap_or_else(|e| e.into_inner());
            if last.is_some_and(|t| t.elapsed() < SCAN_EVERY) {
                return;
            }
            *last = Some(std::time::Instant::now());
        }
        // in the background: the neighbour table fills for the next snapshot
        let ips = lan_targets(ifs, rts);
        let src = self.src.clone();
        tokio::spawn(async move {
            futures::stream::iter(ips)
                .for_each_concurrent(32, |ip| {
                    let src = src.clone();
                    async move {
                        let _ = src.ping(ip).await;
                    }
                })
                .await;
        });
    }

    /// Wake or shut down one of Tada's known hosts (config-defined only).
    async fn host_action(&self, what: &str, params: &Value) -> Result<Value, RpcError> {
        let name = params.get("host").and_then(Value::as_str).unwrap_or("");
        let k =
            self.known.iter().find(|k| k.host.eq_ignore_ascii_case(name)).ok_or_else(|| {
                RpcError::invalid_params("host", format!("{name} isn't one of this PC's known hosts"))
            })?;
        if what == "wake" {
            let mac = k.mac.ok_or_else(|| {
                RpcError::unsupported("net.wake", format!("No MAC for {} in this PC's config.", k.host))
            })?;
            let [a, b, c, _] = k.ip.octets();
            let p = magic_packet(mac);
            let sock = std::net::UdpSocket::bind((std::net::Ipv4Addr::UNSPECIFIED, 0))
                .map_err(|e| RpcError::backend(e.to_string()))?;
            sock.set_broadcast(true).map_err(|e| RpcError::backend(e.to_string()))?;
            let mut sent = 0;
            for _ in 0..3 {
                for to in [std::net::Ipv4Addr::BROADCAST, std::net::Ipv4Addr::new(a, b, c, 255)] {
                    sent += usize::from(sock.send_to(&p, (to, 9)).is_ok());
                }
            }
            if sent == 0 {
                return Err(RpcError::backend("couldn't send the wake packet"));
            }
            return Ok(
                json!({ "host": k.host, "done": true, "detail": format!("Wake packet sent from this PC to {}", k.host) }),
            );
        }
        let (user, key) = k.shutdown.clone().ok_or_else(|| {
            RpcError::unsupported("net.shutdown", format!("No shutdown key for {} in this PC's config.", k.host))
        })?;
        let out = tokio::process::Command::new("ssh")
            .args([
                "-i",
                &key,
                "-o",
                "BatchMode=yes",
                "-o",
                "ConnectTimeout=5",
                "-o",
                "IdentitiesOnly=yes",
                &format!("{user}@{}", k.ip),
                "poweroff",
            ])
            .stdin(std::process::Stdio::null())
            .kill_on_drop(true)
            .output();
        let out = tokio::time::timeout(Duration::from_secs(15), out)
            .await
            .map_err(|_| RpcError::backend(format!("{} didn't answer", k.host)))?
            .map_err(|e| RpcError::backend(e.to_string()))?;
        // the link drops as the host powers off, so 255 after connecting is normal
        let ok =
            out.status.success() || out.status.code() == Some(255) && out.stderr.windows(6).any(|w| w == b"closed");
        if !ok {
            return Err(RpcError::backend(format!(
                "{} refused: {}",
                k.host,
                String::from_utf8_lossy(&out.stderr).trim()
            )));
        }
        Ok(json!({ "host": k.host, "done": true, "detail": format!("{} is shutting down", k.host) }))
    }

    pub fn with_known(mut self, k: Vec<Known>) -> Self {
        self.known = k;
        self
    }

    /// Pings each known host once, at most once per PROBE_EVERY, so the
    /// neighbour table read after it has them. Answers aren't needed.
    async fn probe_known(&self) {
        if self.known.is_empty() {
            return;
        }
        {
            let mut last = self.last_probe.lock().unwrap_or_else(|e| e.into_inner());
            if last.is_some_and(|t| t.elapsed() < PROBE_EVERY) {
                return;
            }
            *last = Some(std::time::Instant::now());
        }
        futures::future::join_all(self.known.iter().map(|k| self.src.ping(k.ip))).await;
    }

    pub fn with_prober(mut self, p: Arc<dyn wan::Prober>) -> Self {
        self.wan = p;
        self
    }

    /// Every socket this host has, matched to its process where the agent's
    /// user can see it. Listening sockets come first, then by remote address.
    pub async fn connections(&self, params: &Value) -> Result<Value, RpcError> {
        let socks = self.socks.clone();
        let listening = params.get("listening").and_then(Value::as_bool).unwrap_or(true);
        let rows = tokio::task::spawn_blocking(move || {
            let owners = socks.owners();
            let mut rows = Vec::new();
            let mut read = 0;
            for t in ["tcp", "tcp6", "udp", "udp6"] {
                if let Ok(text) = socks.table(t) {
                    read += 1;
                    rows.extend(parse_table(t, &text, &owners));
                }
            }
            (read, rows)
        })
        .await
        .map_err(|e| RpcError::backend(e.to_string()))?;
        let (read, mut rows) = rows;
        if read == 0 {
            return Err(RpcError::unsupported("net.connections", "This PC has no socket tables to read (/proc/net)."));
        }
        rows.retain(|r| listening || r["state"] != "listen");
        rows.retain(|r| r["state"] != "close");
        rows.sort_by(|a, b| {
            (a["state"] != "listen", a["remote"].as_str().unwrap_or(""), a["local_port"].as_u64()).cmp(&(
                b["state"] != "listen",
                b["remote"].as_str().unwrap_or(""),
                b["local_port"].as_u64(),
            ))
        });
        let total = rows.len();
        let unowned = rows.iter().filter(|r| r["pid"].is_null()).count();
        rows.truncate(1000);
        Ok(json!({ "connections": rows, "total": total, "unowned": unowned }))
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
        self.probe_known().await;
        self.sweep(&ifs, &rts).await;
        let mut nbs = self.src.run(IP_NEIGH).await.and_then(|t| neighbours(&t)).unwrap_or_else(|e| {
            notes.push(format!("No neighbours: {e}"));
            vec![]
        });
        if let Some(names) = &self.names {
            let lan = ifs.iter().filter(|i| matches!(i["kind"].as_str(), Some("ethernet" | "wifi")));
            names.add(&mut nbs, &lan.filter_map(|i| s(i, "name")).collect());
        }
        let ts = match self.src.run(TS_STATUS).await.and_then(|t| tailscale(&t)) {
            Ok(t) => t,
            Err(e) => {
                notes.push(format!("Tailscale: {e}"));
                Value::Null
            }
        };
        let dk = match self.src.docker(DOCKER_NETWORKS).await {
            Ok(n) => match self.src.docker(DOCKER_CONTAINERS).await.and_then(|c| docker(&n, &c)) {
                Ok(d) => d,
                Err(e) => {
                    notes.push(format!("Docker: {e}"));
                    Value::Null
                }
            },
            Err(e) => {
                notes.push(format!("Docker: {e}"));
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
            json!({ "interfaces": ifs, "routes": rts, "neighbours": nbs, "tailscale": ts, "docker": dk, "notes": notes, "taken_at": at,
                "known": self.known.iter().map(|k| json!({ "host": k.host, "ip": k.ip.to_string(), "source": "agent config", "can_wake": k.mac.is_some(), "can_shutdown": k.shutdown.is_some() })).collect::<Vec<_>>() }),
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
        let conns = match self.socks.table("tcp") {
            Ok(_) => Capability::available("net.connections", 1, &["connections"]),
            Err(e) => Capability::available("net.connections", 1, &[])
                .with_status(CapStatus::Unsupported, format!("No socket tables: {e}")),
        };
        vec![
            conns,
            match self.src.run(IP_ADDR).await {
                Err(e) => Capability::available("net.snapshot", 1, &[])
                    .with_status(CapStatus::Unsupported, format!("Can't list interfaces: {e}")),
                Ok(_) => match self.src.run(TS_STATUS).await {
                    Ok(_) => c,
                    Err(e) => c.with_status(CapStatus::Degraded, format!("No Tailscale view: {e}")),
                },
            },
        ]
    }

    fn topics(&self) -> &'static [TopicSpec] {
        TOPICS
    }

    /// A full reading every interval_ms (default 30 s), the first at once.
    async fn subscribe(
        &self,
        ctx: &CallCtx,
        topic: &str,
        params: Value,
    ) -> Result<BoxStream<'static, Value>, RpcError> {
        if topic != "wan" {
            return Err(RpcError::method_not_found());
        }
        let every = Duration::from_millis(
            params.get("interval_ms").and_then(Value::as_u64).unwrap_or(30_000).clamp(10_000, 600_000),
        );
        let (pr, cancel) = (self.wan.clone(), ctx.cancel.clone());
        Ok(Box::pin(futures::stream::unfold(true, move |first| {
            let (pr, cancel) = (pr.clone(), cancel.clone());
            async move {
                if !first {
                    tokio::select! { _ = cancel.cancelled() => return None, _ = tokio::time::sleep(every) => {} }
                }
                Some((wan::reading(pr.as_ref(), now_ms()).await, false))
            }
        })))
    }

    fn methods(&self) -> &'static [MethodSpec] {
        METHODS
    }

    async fn call(&self, _ctx: &CallCtx, method: &str, _params: Value) -> Result<Value, RpcError> {
        match method {
            "snapshot" => self.snapshot().await,
            "connections" => self.connections(&_params).await,
            "wan" => Ok(wan::reading(self.wan.as_ref(), now_ms()).await),
            "wake" | "shutdown" => self.host_action(method, &_params).await,
            _ => Err(RpcError::method_not_found()),
        }
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}
