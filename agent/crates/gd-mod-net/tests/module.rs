#![allow(clippy::unwrap_used)]

//! The net module against output captured on the i7 (tests/fixtures, with
//! MACs, public addresses and the tailnet name replaced), plus one #[ignore]
//! test that reads this machine.

use std::sync::Arc;

use gd_core::*;
use gd_mod_net::*;
use serde_json::{Value, json};

const ADDR: &str = include_str!("fixtures/ip-addr.json");
const ROUTE: &str = include_str!("fixtures/ip-route.json");
const NEIGH: &str = include_str!("fixtures/ip-neigh.json");
const TS: &str = include_str!("fixtures/tailscale.json");
const DNETS: &str = include_str!("fixtures/docker-networks.json");
const DCTRS: &str = include_str!("fixtures/docker-containers.json");

struct Fixed {
    tailscale: bool,
}

#[async_trait]
impl Source for Fixed {
    async fn run(&self, argv: &'static [&'static str]) -> Result<String, String> {
        Ok(match argv {
            a if a == IP_ADDR => ADDR,
            a if a == IP_ROUTE => ROUTE,
            a if a == IP_NEIGH => NEIGH,
            a if a == TS_STATUS && self.tailscale => TS,
            _ => return Err("tailscale isn't installed".into()),
        }
        .to_string())
    }
    async fn docker(&self, path: &'static str) -> Result<String, String> {
        Ok(match path {
            DOCKER_NETWORKS => DNETS,
            DOCKER_CONTAINERS => DCTRS,
            _ => return Err("unexpected path".into()),
        }
        .to_string())
    }
}

fn store() -> SchemaStore {
    let mut s = SchemaStore::new();
    s.add_bundle(&serde_json::from_str(SCHEMAS).unwrap()).unwrap();
    s
}

fn host() -> Host {
    Host::without_buses(
        HostFacts {
            os: "linux".into(),
            os_version: None,
            hostname: "i7".into(),
            desktop: DesktopFacts { kind: "gnome".into(), version: None, server: "wayland".into() },
        },
        Value::Null,
    )
}

#[tokio::test]
async fn snapshot_from_the_i7_matches_the_schema() {
    let m = NetModule::new(Arc::new(Fixed { tailscale: true }));
    let v = m.call(&CallCtx::for_test(), "snapshot", json!({})).await.unwrap();
    store().check(&schema_id("SnapshotResult"), &v).unwrap();
    let by = |n: &str| v["interfaces"].as_array().unwrap().iter().find(|i| i["name"] == n).unwrap().clone();
    assert_eq!((by("eno1")["kind"].as_str(), by("eno1")["up"].as_bool()), (Some("ethernet"), Some(true)));
    assert!(by("eno1")["addrs"].as_array().unwrap().iter().any(|a| a["addr"] == "192.168.1.219" && a["prefix"] == 24));
    assert_eq!(
        (by("wlp3s0")["kind"].as_str(), by("wlp3s0")["up"].as_bool()),
        (Some("wifi"), Some(false)),
        "no carrier"
    );
    assert_eq!(by("lo")["kind"], "loopback");
    assert_eq!(by("lo")["mac"], Value::Null);
    assert_eq!(by("tailscale0")["kind"], "tailscale");
    assert_eq!(by("docker0")["kind"], "docker");
    let gw = v["routes"].as_array().unwrap().iter().find(|r| r["dst"] == "default").unwrap();
    assert_eq!((gw["gateway"].as_str(), gw["dev"].as_str()), (Some("192.168.1.254"), Some("eno1")));
    assert!(v["neighbours"].as_array().unwrap().iter().any(|n| n["ip"] == "192.168.1.254" && n["dev"] == "eno1"));
    assert_eq!(v["tailscale"]["self"]["host"], "Archie-MS-7D46");
    assert!(v["tailscale"]["peers"].as_array().unwrap().iter().any(|p| p["host"] == "archie-n95"));
    assert_eq!(v["notes"], json!([]));
    let d = &v["docker"];
    let nets: Vec<_> = d["networks"].as_array().unwrap().iter().map(|n| n["name"].as_str().unwrap()).collect();
    assert!(nets.contains(&"app-network") && nets.contains(&"bridge") && !nets.contains(&"none"), "{nets:?}");
    let api = d["containers"].as_array().unwrap().iter().find(|c| c["name"] == "app-api").unwrap();
    assert_eq!(api["state"], "running");
    assert_eq!(api["networks"][0]["name"], "app-network");
    assert!(api["networks"][0]["ip"].as_str().unwrap().starts_with("172.19."));
    assert_eq!(api["id"].as_str().unwrap().len(), 12);
}

#[tokio::test]
async fn docker_missing_is_a_note() {
    struct NoDocker;
    #[async_trait]
    impl Source for NoDocker {
        async fn run(&self, argv: &'static [&'static str]) -> Result<String, String> {
            Fixed { tailscale: true }.run(argv).await
        }
        async fn docker(&self, _: &'static str) -> Result<String, String> {
            Err("Docker isn't running here".into())
        }
    }
    let m = NetModule::new(Arc::new(NoDocker));
    let v = m.call(&CallCtx::for_test(), "snapshot", json!({})).await.unwrap();
    store().check(&schema_id("SnapshotResult"), &v).unwrap();
    assert_eq!(v["docker"], Value::Null);
    assert_eq!(v["notes"], json!(["Docker: Docker isn't running here"]));
}

#[tokio::test]
async fn no_tailscale_is_a_note_not_a_failure() {
    let m = NetModule::new(Arc::new(Fixed { tailscale: false }));
    let v = m.call(&CallCtx::for_test(), "snapshot", json!({})).await.unwrap();
    store().check(&schema_id("SnapshotResult"), &v).unwrap();
    assert_eq!(v["tailscale"], Value::Null);
    assert!(v["notes"][0].as_str().unwrap().contains("isn't installed"));
    let caps = m.probe(&host()).await;
    assert_eq!(caps.iter().find(|c| c.id == "net.snapshot").unwrap().status, CapStatus::Degraded);
    assert_eq!(
        caps.iter().find(|c| c.id == "net.connections").unwrap().status,
        CapStatus::Unsupported,
        "no socket source given"
    );
}

#[test]
fn neighbours_skip_failed_and_link_local() {
    let n = neighbours(
        r#"[{"dst":"192.168.1.9","dev":"eno1","state":["FAILED"]},
            {"dst":"192.168.1.10","dev":"eno1","state":["INCOMPLETE"]},
            {"dst":"fe80::1","dev":"eno1","lladdr":"02:00:00:00:00:09","state":["STALE"]},
            {"dst":"192.168.1.11","dev":"eno1","lladdr":"02:00:00:00:00:0b","state":["REACHABLE"]}]"#,
    )
    .unwrap();
    assert_eq!(
        n,
        vec![json!({ "ip": "192.168.1.11", "mac": "02:00:00:00:00:0b", "dev": "eno1", "state": "reachable" })]
    );
}

#[test]
fn tailscale_paths() {
    let t = tailscale(
        r#"{"BackendState":"Running","Self":{"HostName":"me","Online":true},"Peer":{
            "a":{"HostName":"direct","CurAddr":"198.51.100.1:41641","Active":true,"Online":true},
            "b":{"HostName":"relayed","CurAddr":"","Active":true,"Relay":"lhr","Online":true},
            "c":{"HostName":"quiet","CurAddr":"","Active":false,"Online":false,"LastSeen":"2026-12-01T10:00:00Z"}}}"#,
    )
    .unwrap();
    let path = |h: &str| t["peers"].as_array().unwrap().iter().find(|p| p["host"] == h).unwrap().clone();
    assert_eq!(path("direct")["path"], "direct");
    assert_eq!((path("relayed")["path"].as_str(), path("relayed")["relay"].as_str()), (Some("relay"), Some("lhr")));
    assert_eq!(path("quiet")["path"], "idle");
    assert_eq!(path("quiet")["last_seen"], "2026-12-01T10:00:00Z");
    assert!(tailscale("{}").is_err());
}

#[tokio::test]
async fn bad_output_is_an_error_not_a_panic() {
    struct Junk;
    #[async_trait]
    impl Source for Junk {
        async fn run(&self, _: &'static [&'static str]) -> Result<String, String> {
            Ok("not json".into())
        }
        async fn docker(&self, _: &'static str) -> Result<String, String> {
            Ok("not json".into())
        }
    }
    let m = NetModule::new(Arc::new(Junk));
    let e = m.call(&CallCtx::for_test(), "snapshot", json!({})).await.unwrap_err();
    assert_eq!(e.code, error::BACKEND);
}

/// Reads this machine's real network. Read-only.
#[tokio::test]
#[ignore]
async fn live_snapshot() {
    let m = NetModule::new(Arc::new(Commands));
    let v = m.call(&CallCtx::for_test(), "snapshot", json!({})).await.unwrap();
    store().check(&schema_id("SnapshotResult"), &v).unwrap();
    eprintln!(
        "{} interfaces, {} neighbours, tailscale {}, {} containers, notes {}",
        v["interfaces"].as_array().unwrap().len(),
        v["neighbours"].as_array().unwrap().len(),
        v["tailscale"]["state"],
        v["docker"]["containers"].as_array().map_or(0, Vec::len),
        v["notes"]
    );
}

// Lines in the kernel's exact format. Addresses are documentation ranges, not captured traffic.
const TCP: &str = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode
   0: 0100007F:1F90 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 111 1 0000000000000000 100 0 0 10 0
   1: DB01A8C0:D6A2 076433C6:01BB 01 00000000:00000000 00:00000000 00000000  1000        0 222 1 0000000000000000 20 4 30 10 -1
   2: DB01A8C0:D6A4 076433C6:01BB 06 00000000:00000000 00:00000000 00000000     0        0 0 1 0000000000000000 20 4 30 10 -1
   3: DB01A8C0:0016 E001A8C0:C350 01 00000000:00000000 00:00000000 00000000     0        0 333 1 0000000000000000 20 4 30 10 -1
";
const TCP6: &str = "  sl  local_address                         remote_address                        st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode
   0: 0000000000000000FFFF0000DB01A8C0:1F90 0000000000000000FFFF0000E001A8C0:C351 01 00000000:00000000 00:00000000 00000000  1000        0 444 1 0000000000000000 20 4 30 10 -1
   1: B80D0120000000000000000001000000:0050 00000000000000000000000000000000:0000 0A 00000000:00000000 00:00000000 00000000     0        0 555 1 0000000000000000 100 0 0 10 0
";
const UDP: &str = "   sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode ref pointer drops
  10: 00000000:14E9 00000000:0000 07 00000000:00000000 00:00000000 00000000  1000        0 666 2 0000000000000000 0
";

struct Socks;
impl Sockets for Socks {
    fn table(&self, t: &'static str) -> Result<String, String> {
        Ok(match t {
            "tcp" => TCP,
            "tcp6" => TCP6,
            "udp" => UDP,
            _ => "  sl  local_address\n",
        }
        .to_string())
    }
    fn owners(&self) -> std::collections::HashMap<u64, (u32, String)> {
        [
            (111, (4242, "glassdeck".to_string())),
            (222, (1200, "firefox".to_string())),
            (444, (4242, "glassdeck".to_string())),
            (666, (900, "avahi".to_string())),
        ]
        .into_iter()
        .collect()
    }
}

#[test]
fn proc_addresses_decode() {
    assert_eq!(proc_addr("0100007F:1F90"), Some(("127.0.0.1".into(), 8080)));
    assert_eq!(proc_addr("DB01A8C0:0016"), Some(("192.168.1.219".into(), 22)));
    assert_eq!(proc_addr("0000000000000000FFFF0000DB01A8C0:1F90"), Some(("192.168.1.219".into(), 8080)), "v4-mapped");
    assert_eq!(proc_addr("B80D0120000000000000000001000000:0050"), Some(("2001:db8::1".into(), 80)));
    assert_eq!(proc_addr("zz:1"), None);
}

#[tokio::test]
async fn connections_match_processes_and_skip_closed() {
    let m = NetModule::new(Arc::new(Fixed { tailscale: true })).with_sockets(Arc::new(Socks));
    let v = m.call(&CallCtx::for_test(), "connections", json!({})).await.unwrap();
    store().check(&schema_id("ConnectionsResult"), &v).unwrap();
    let rows = v["connections"].as_array().unwrap();
    assert_eq!(v["total"], 7, "{rows:#?}");
    assert!(rows.iter().any(|r| r["state"] == "time_wait"));
    assert_eq!(rows[0]["state"], "listen", "listening sockets first");
    let ff = rows.iter().find(|r| r["process"] == "firefox").unwrap();
    assert_eq!(
        (ff["remote"].as_str(), ff["remote_port"].as_u64(), ff["state"].as_str()),
        (Some("198.51.100.7"), Some(443), Some("established"))
    );
    let ssh = rows.iter().find(|r| r["local_port"] == 22).unwrap();
    assert_eq!(
        (ssh["pid"].clone(), ssh["remote"].as_str()),
        (Value::Null, Some("192.168.1.224")),
        "another user's socket is unowned"
    );
    assert_eq!(v["unowned"], 3);
    let udp = rows.iter().find(|r| r["proto"] == "udp").unwrap();
    assert_eq!(
        (udp["state"].as_str(), udp["local_port"].as_u64(), udp["remote"].clone()),
        (Some("listen"), Some(5353), Value::Null)
    );

    let v = m.call(&CallCtx::for_test(), "connections", json!({ "listening": false })).await.unwrap();
    assert!(v["connections"].as_array().unwrap().iter().all(|r| r["state"] != "listen"));
}

#[tokio::test]
async fn no_socket_tables_is_unsupported() {
    let m = NetModule::new(Arc::new(Fixed { tailscale: true }));
    let e = m.call(&CallCtx::for_test(), "connections", json!({})).await.unwrap_err();
    assert_eq!(e.code, error::UNSUPPORTED);
}

/// Reads this machine's real sockets. Read-only.
#[tokio::test]
#[ignore]
async fn live_connections() {
    let m = NetModule::new(Arc::new(Commands)).with_sockets(Arc::new(Proc));
    let v = m.call(&CallCtx::for_test(), "connections", json!({})).await.unwrap();
    store().check(&schema_id("ConnectionsResult"), &v).unwrap();
    eprintln!("{} sockets, {} unowned", v["total"], v["unowned"]);
    assert!(v["total"].as_u64().unwrap() > 0);
}

#[test]
fn known_hosts_take_only_private_ipv4() {
    let cfg = json!({ "known_hosts": [
        { "host": "archie-n95", "ip": "192.168.1.65" },
        { "host": "public", "ip": "8.8.8.8" },
        { "host": "junk", "ip": "192.168.1.65; rm -rf /" },
        { "host": "", "ip": "10.0.0.2" },
        { "ip": "10.0.0.3" }
    ]});
    let k = known_hosts(Some(&cfg));
    assert_eq!(
        k,
        vec![Known { host: "archie-n95".into(), ip: "192.168.1.65".parse().unwrap(), mac: None, shutdown: None }]
    );
    assert!(known_hosts(None).is_empty());
}

#[tokio::test]
async fn known_hosts_are_pinged_at_most_once_a_minute_and_reported() {
    use std::sync::Mutex;
    struct Pinged(Mutex<Vec<std::net::Ipv4Addr>>);
    #[async_trait]
    impl Source for Pinged {
        async fn run(&self, argv: &'static [&'static str]) -> Result<String, String> {
            Fixed { tailscale: true }.run(argv).await
        }
        async fn docker(&self, path: &'static str) -> Result<String, String> {
            Fixed { tailscale: true }.docker(path).await
        }
        async fn ping(&self, ip: std::net::Ipv4Addr) -> Result<(), String> {
            self.0.lock().unwrap().push(ip);
            Ok(())
        }
    }
    let src = Arc::new(Pinged(Mutex::new(vec![])));
    let k = known_hosts(Some(&json!({ "known_hosts": [{ "host": "archie-n95", "ip": "192.168.1.65" }] })));
    let m = NetModule::new(src.clone()).with_known(k);
    let v = m.call(&CallCtx::for_test(), "snapshot", json!({})).await.unwrap();
    store().check(&schema_id("SnapshotResult"), &v).unwrap();
    assert_eq!(
        v["known"],
        json!([{ "host": "archie-n95", "ip": "192.168.1.65", "source": "agent config", "can_wake": false, "can_shutdown": false }])
    );
    m.call(&CallCtx::for_test(), "snapshot", json!({})).await.unwrap();
    assert_eq!(src.0.lock().unwrap().len(), 1, "rate-limited");
}

#[test]
fn lan_targets_are_the_default_routes_private_subnet() {
    let ifs = vec![json!({ "name": "eno1", "addrs": [{ "addr": "192.168.1.219", "prefix": 24 }] })];
    let rts = vec![json!({ "dst": "default", "dev": "eno1", "gateway": "192.168.1.254" })];
    let t = lan_targets(&ifs, &rts);
    assert_eq!(t.len(), 253);
    assert!(!t.contains(&"192.168.1.219".parse().unwrap()) && t.contains(&"192.168.1.65".parse().unwrap()));
    let wide = vec![json!({ "name": "eno1", "addrs": [{ "addr": "10.0.0.5", "prefix": 16 }] })];
    assert!(lan_targets(&wide, &rts).is_empty(), "never sweeps more than a /24");
    let public = vec![json!({ "name": "eno1", "addrs": [{ "addr": "81.2.3.4", "prefix": 24 }] })];
    assert!(lan_targets(&public, &rts).is_empty());
    assert!(!scan_lan(None) && scan_lan(Some(&json!({ "scan_lan": true }))));
}

#[test]
fn known_hosts_read_mac_and_shutdown_key() {
    let k = known_hosts(Some(&json!({ "known_hosts": [
        { "host": "archie-ms-7d46", "ip": "192.168.1.219", "mac": "b0:f2:f6:00:00:01", "shutdown_user": "tada", "shutdown_key": "/home/tada/.ssh/archie_poweroff" },
        { "host": "bad", "ip": "192.168.1.2", "mac": "zz", "shutdown_user": "x; rm", "shutdown_key": "/k" }
    ]})));
    assert_eq!(k[0].mac, Some([0xb0, 0xf2, 0xf6, 0, 0, 1]));
    assert_eq!(k[0].shutdown, Some(("tada".into(), "/home/tada/.ssh/archie_poweroff".into())));
    assert_eq!((k[1].mac, k[1].shutdown.clone()), (None, None));
    assert_eq!(magic_packet([1, 2, 3, 4, 5, 6]).len(), 102);
}

#[tokio::test]
async fn host_actions_only_for_known_hosts() {
    let m = NetModule::new(Arc::new(Fixed { tailscale: true }))
        .with_known(known_hosts(Some(&json!({ "known_hosts": [{ "host": "inspiron", "ip": "192.168.1.126" }] }))));
    assert!(m.call(&CallCtx::for_test(), "shutdown", json!({ "host": "stranger" })).await.is_err());
    let e = m.call(&CallCtx::for_test(), "wake", json!({ "host": "inspiron" })).await.unwrap_err();
    assert!(format!("{e:?}").contains("No MAC"));
}
