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
    assert_eq!(m.probe(&host()).await[0].status, CapStatus::Degraded);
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
