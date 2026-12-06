#![allow(clippy::unwrap_used)]

//! The power module with a fake logind (nothing here can lock or power off the
//! machine), plus one #[ignore] test that only asks the real logind what it allows.

use std::sync::{Arc, Mutex};

use gd_core::*;
use gd_mod_power::{Backend, Kind, PowerModule, SCHEMAS, Session, at_the_pc, schema_id};
use serde_json::{Value, json};

#[derive(Default)]
struct Fake {
    calls: Mutex<Vec<String>>,
    refuse: bool,
    can: &'static str,
    session: Session,
}

#[async_trait]
impl Backend for Fake {
    async fn can(&self, what: &str) -> Result<String, String> {
        Ok(if what == "CanHibernate" { "na".into() } else { self.can.into() })
    }
    async fn lock(&self) -> Result<(), String> {
        self.calls.lock().unwrap().push("lock".into());
        Ok(())
    }
    async fn suspend(&self) -> Result<(), String> {
        if self.refuse {
            return Err("Operation inhibited (org.freedesktop.login1.BlockedByInhibitorLock)".into());
        }
        self.calls.lock().unwrap().push("suspend".into());
        Ok(())
    }
    async fn now(&self, kind: Kind) -> Result<(), String> {
        self.calls.lock().unwrap().push(format!("now {kind:?}"));
        Ok(())
    }
    async fn schedule(&self, kind: Kind, at_usec: u64) -> Result<(), String> {
        self.calls.lock().unwrap().push(format!("schedule {kind:?} {at_usec}"));
        Ok(())
    }
    async fn cancel(&self) -> Result<bool, String> {
        let had = self.calls.lock().unwrap().iter().any(|c| c.starts_with("schedule"));
        self.calls.lock().unwrap().push("cancel".into());
        Ok(had)
    }
    async fn session(&self) -> Result<Session, String> {
        if self.refuse { Err("no".into()) } else { Ok(self.session) }
    }
}

fn store() -> SchemaStore {
    let mut s = SchemaStore::new();
    s.add_bundle(&serde_json::from_str(SCHEMAS).unwrap()).unwrap();
    s
}

fn ctx() -> CallCtx {
    CallCtx::for_test()
}

fn host() -> Host {
    Host::without_buses(
        HostFacts {
            os: "linux".into(),
            os_version: None,
            hostname: "host".into(),
            desktop: DesktopFacts { kind: "gnome".into(), version: None, server: "wayland".into() },
        },
        Value::Null,
    )
}

fn with(fake: Fake) -> (PowerModule, Arc<Fake>) {
    let f = Arc::new(fake);
    (PowerModule::new(Some(f.clone())), f)
}

#[tokio::test]
async fn each_action_reaches_logind_once_and_matches_the_schema() {
    let (m, f) = with(Fake { can: "yes", ..Fake::default() });
    let s = store();
    for (method, params, call) in [
        ("lock", json!({}), "lock"),
        ("suspend", json!({}), "suspend"),
        ("reboot", json!({}), "now Reboot"),
        ("shutdown", json!({"delay_s": 0}), "now PowerOff"),
    ] {
        let v = m.call(&ctx(), method, params).await.unwrap();
        s.check(&schema_id("ScheduledResult"), &v).unwrap();
        assert_eq!(v["at"], Value::Null);
        assert_eq!(f.calls.lock().unwrap().last().unwrap(), call);
    }
    assert_eq!(f.calls.lock().unwrap().len(), 4);
}

#[tokio::test]
async fn a_delay_schedules_and_cancel_stops_it() {
    let (m, f) = with(Fake { can: "yes", ..Fake::default() });
    let s = store();
    let none = m.call(&ctx(), "cancel", json!({})).await.unwrap();
    s.check(&schema_id("CancelResult"), &none).unwrap();
    assert_eq!(none["cancelled"], false);

    let before = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_micros() as u64;
    let v = m.call(&ctx(), "shutdown", json!({"delay_s": 120})).await.unwrap();
    s.check(&schema_id("ScheduledResult"), &v).unwrap();
    assert_eq!(v["action"], "shutdown");
    assert!(v["at"].as_str().unwrap().ends_with('Z'));
    let call = f.calls.lock().unwrap().last().unwrap().clone();
    let usec: u64 = call.strip_prefix("schedule PowerOff ").unwrap().parse().unwrap();
    assert!((before + 119_000_000..before + 122_000_000).contains(&usec), "about two minutes out");

    let v = m.call(&ctx(), "cancel", json!({})).await.unwrap();
    assert_eq!(v["cancelled"], true);
}

#[tokio::test]
async fn logind_refusals_come_back_as_backend_errors() {
    let (m, f) = with(Fake { can: "yes", refuse: true, ..Fake::default() });
    let e = m.call(&ctx(), "suspend", json!({})).await.unwrap_err();
    assert_eq!(e.code, error::BACKEND);
    assert!(e.message.contains("refused to sleep") && e.message.contains("Inhibitor"), "{}", e.message);
    assert!(f.calls.lock().unwrap().is_empty());
}

#[tokio::test]
async fn session_says_who_is_logged_in_and_where_the_desktop_is_shared() {
    let s = store();
    for (session, want) in [
        (Session::default(), json!({"logged_in": false, "locked": false, "share_port": null})),
        (
            Session { local: true, locked: false, share_port: Some(3390) },
            json!({"logged_in": true, "locked": false, "share_port": 3390}),
        ),
        (
            Session { local: true, locked: true, share_port: None },
            json!({"logged_in": true, "locked": true, "share_port": null}),
        ),
        // a locked remote-login session isn't a locked PC
        (
            Session { local: false, locked: true, share_port: None },
            json!({"logged_in": false, "locked": false, "share_port": null}),
        ),
    ] {
        let (m, f) = with(Fake { can: "yes", session, ..Fake::default() });
        let v = m.call(&ctx(), "session", json!({})).await.unwrap();
        s.check(&schema_id("SessionResult"), &v).unwrap();
        assert_eq!(v, want);
        assert!(f.calls.lock().unwrap().is_empty(), "it only reads");
    }
    let (m, _) = with(Fake { can: "yes", refuse: true, ..Fake::default() });
    assert_eq!(m.call(&ctx(), "session", json!({})).await.unwrap_err().code, error::BACKEND);
}

#[test]
fn only_a_desktop_on_a_seat_is_at_the_pc() {
    assert!(at_the_pc("wayland", false, "seat0"));
    assert!(at_the_pc("x11", false, "seat0"));
    assert!(!at_the_pc("tty", false, "seat0"), "a text console");
    assert!(!at_the_pc("tty", true, ""), "SSH");
    assert!(!at_the_pc("wayland", true, ""), "remote login");
    assert!(!at_the_pc("wayland", false, ""), "remote login not marked as remote");
}

#[tokio::test]
async fn probe_follows_logind() {
    let (m, _) = with(Fake { can: "challenge", ..Fake::default() });
    let caps = m.probe(&host()).await;
    let by = |id: &str| caps.iter().find(|c| c.id == id).unwrap().clone();
    assert_eq!(by("power.lock").status, CapStatus::Available);
    assert_eq!(by("power.reboot").status, CapStatus::Degraded);
    assert_eq!(by("power.shutdown").operations, vec!["shutdown", "cancel"]);

    let (m, _) = with(Fake { can: "na", ..Fake::default() });
    let caps = m.probe(&host()).await;
    assert_eq!(caps.iter().find(|c| c.id == "power.suspend").unwrap().status, CapStatus::Unsupported);
}

#[tokio::test]
async fn no_system_bus_is_unsupported_not_a_panic() {
    let m = PowerModule::new(None);
    let caps = m.probe(&host()).await;
    assert!(caps.iter().all(|c| c.status == CapStatus::Unsupported));
    let e = m.call(&ctx(), "lock", json!({})).await.unwrap_err();
    assert_eq!(e.code, error::UNSUPPORTED);
}

#[tokio::test]
async fn registers_with_the_router() {
    let dir = std::env::temp_dir().join(format!("gd-power-{}", std::process::id()));
    let mut r = Router::new(store(), AuditLog::new(dir.join("audit.jsonl")));
    r.register(gd_mod_power::module()).unwrap();
}

/// Asks the i7's logind what it allows. Read-only: nothing is locked or powered off.
#[tokio::test]
#[ignore]
async fn live_logind_answers() {
    let bus = zbus::Connection::system().await.unwrap();
    let m = PowerModule::new(Some(Arc::new(gd_mod_power::Logind(bus, zbus::Connection::session().await.ok()))));
    let caps = m.probe(&host()).await;
    for c in &caps {
        eprintln!("{} {:?} {:?} {:?}", c.id, c.status, c.operations, c.note);
    }
    assert!(caps.iter().any(|c| c.id == "power.reboot" && c.status != CapStatus::Unsupported));
    let v = m.call(&ctx(), "session", json!({})).await.unwrap();
    store().check(&schema_id("SessionResult"), &v).unwrap();
    eprintln!("session {v}");
}
