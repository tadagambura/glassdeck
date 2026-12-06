//! Saved layouts and the keep/go-back trial, through the module's own calls,
//! against a fake Mutter on a private bus. Nothing here can reach the real one.
#![allow(clippy::unwrap_used)]

use std::collections::HashMap;

use zbus::OwnedVariant;

use super::*;

const A: &str = "1920x1080@60.000";

/// x, y, transform, primary, connector
type Screen = (i32, i32, u32, bool, String);

struct World {
    serial: u32,
    /// connector, product, serial number
    plugged: Vec<(String, String, String)>,
    screens: Vec<Screen>,
    /// the method of each change: 1 temporary, 2 persistent
    applied: Vec<u32>,
}

impl World {
    fn plug(&mut self, list: &[(&str, &str, &str)]) {
        self.serial += 1;
        self.plugged = list.iter().map(|m| (m.0.into(), m.1.into(), m.2.into())).collect();
    }
}

struct FakeMutter(Arc<Mutex<World>>);

type WireLogical = (i32, i32, f64, u32, bool, Vec<(String, String, HashMap<String, OwnedVariant>)>);

#[zbus::interface(name = "org.gnome.Mutter.DisplayConfig")]
impl FakeMutter {
    fn get_current_state(&self) -> layout::State {
        let w = self.0.lock().unwrap();
        let id = |c: &str| {
            let m = w.plugged.iter().find(|m| m.0 == c).unwrap();
            (m.0.clone(), "ACME".to_string(), m.1.clone(), m.2.clone())
        };
        let monitors = w
            .plugged
            .iter()
            .map(|m| {
                let on = w.screens.iter().any(|s| s.4 == m.0);
                let current = HashMap::from([("is-current".to_string(), OwnedVariant::from(on))]);
                (id(&m.0), vec![(A.to_string(), 1920, 1080, 60.0, 1.0, vec![1.0], current)], HashMap::new())
            })
            .collect();
        let logical = w
            .screens
            .iter()
            .map(|(x, y, t, primary, c)| (*x, *y, 1.0, *t, *primary, vec![id(c)], HashMap::new()))
            .collect();
        (w.serial, monitors, logical, HashMap::from([("layout-mode".to_string(), OwnedVariant::from(1u32))]))
    }

    fn apply_monitors_config(
        &self,
        serial: u32,
        method: u32,
        logical: Vec<WireLogical>,
        _props: HashMap<String, OwnedVariant>,
    ) -> zbus::fdo::Result<()> {
        let mut w = self.0.lock().unwrap();
        if serial != w.serial {
            return Err(zbus::fdo::Error::AccessDenied(
                "The requested configuration is based on stale information".into(),
            ));
        }
        // as the real one does (seen in a headless GNOME 50)
        if logical.iter().map(|l| l.0).min() != Some(0) || logical.iter().map(|l| l.1).min() != Some(0) {
            return Err(zbus::fdo::Error::InvalidArgs("Logical monitors positions are offset".into()));
        }
        w.serial += 1;
        w.applied.push(method);
        w.screens = logical.into_iter().map(|l| (l.0, l.1, l.3, l.4, l.5[0].0.clone())).collect();
        Ok(())
    }

    #[zbus(property)]
    fn apply_monitors_config_allowed(&self) -> bool {
        true
    }
}

struct Pc {
    m: DisplayModule,
    w: Arc<Mutex<World>>,
    schemas: gd_core::SchemaStore,
    dir: std::path::PathBuf,
    daemon: std::process::Child,
    _mutter: zbus::Connection,
}

impl Drop for Pc {
    fn drop(&mut self) {
        let _ = self.daemon.kill();
        let _ = self.daemon.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn desk() -> Vec<Screen> {
    vec![(0, 394, 0, true, "DP-1".into()), (1920, 0, 1, false, "HDMI-1".into())]
}

fn flat() -> Vec<Screen> {
    vec![(0, 0, 0, true, "DP-1".into()), (1920, 0, 0, false, "HDMI-1".into())]
}

const BOTH: &[(&str, &str, &str)] = &[("DP-1", "Wide", "1"), ("HDMI-1", "Tall", "2")];

/// A PC arranged like `desk()`, or `None` without dbus-daemon.
async fn pc() -> Option<Pc> {
    use std::io::BufRead;
    let Ok(mut daemon) = std::process::Command::new("dbus-daemon")
        .args(["--session", "--nofork", "--print-address=1"])
        .stdout(std::process::Stdio::piped())
        .spawn()
    else {
        eprintln!("dbus-daemon isn't installed; skipping");
        return None;
    };
    let mut addr = String::new();
    std::io::BufReader::new(daemon.stdout.take().unwrap()).read_line(&mut addr).unwrap();
    let mut world = World { serial: 1, plugged: vec![], screens: desk(), applied: vec![] };
    world.plug(BOTH);
    let w = Arc::new(Mutex::new(world));
    let mutter = zbus::connection::Builder::address(addr.trim())
        .name("org.gnome.Mutter.DisplayConfig")
        .serve_at("/org/gnome/Mutter/DisplayConfig", FakeMutter(w.clone()))
        .build()
        .await
        .unwrap();
    let client = zbus::connection::Builder::address(addr.trim()).build().await.unwrap();
    let dir = std::env::temp_dir().join(format!("gd-layouts-{}", hex::encode(rand::random::<[u8; 8]>())));
    let m = DisplayModule { profiles_path: Some(dir.join("glassdeck/layouts.json")), ..Default::default() };
    m.state.lock().unwrap().bus = Some(client);
    let mut schemas = gd_core::SchemaStore::new();
    schemas.add_bundle(&serde_json::from_str(SCHEMAS).unwrap()).unwrap();
    Some(Pc { m, w, schemas, dir, daemon, _mutter: mutter })
}

impl Pc {
    /// A call as the router makes it: params and result checked by the schemas.
    async fn call(&self, method: &str, params: Value) -> Result<Value, RpcError> {
        let spec = METHODS.iter().find(|s| s.name == method).unwrap();
        self.schemas.check(spec.params_schema, &params).unwrap();
        let r = self.m.call(&CallCtx::for_test(), method, params).await?;
        self.schemas.check(spec.result_schema, &r).unwrap();
        Ok(r)
    }
    async fn refused(&self, method: &str, params: Value) -> String {
        format!("{:?}", self.call(method, params).await.unwrap_err())
    }
    fn screens(&self) -> Vec<Screen> {
        let mut s = self.w.lock().unwrap().screens.clone();
        s.sort_by(|a, b| a.4.cmp(&b.4));
        s
    }
    fn set(&self, screens: Vec<Screen>) {
        let mut w = self.w.lock().unwrap();
        w.serial += 1;
        w.screens = screens;
    }
    /// Saves the desk as "Desk", then arranges the screens flat.
    async fn saved_then_flat(&self) {
        self.call("save_profile", json!({ "name": " Desk " })).await.unwrap();
        self.set(flat());
    }
}

/// Lets the trial's 15 s go by at once.
async fn time_runs_out() {
    tokio::time::sleep(Duration::from_millis(20)).await; // its timer is set
    tokio::time::pause();
    tokio::time::advance(layout::REVERT_AFTER + Duration::from_millis(10)).await;
    tokio::time::resume();
    tokio::time::sleep(Duration::from_millis(300)).await;
}

#[tokio::test]
async fn switching_goes_back_by_itself_unless_kept() {
    let Some(pc) = pc().await else { return };
    pc.saved_then_flat().await;
    let name = json!({ "name": "desk" });
    let r = pc.call("profiles", json!({})).await.unwrap();
    assert_eq!(r["profiles"], json!([{ "name": "Desk", "current": false, "missing": [] }]));

    let r = pc.call("apply_profile", name.clone()).await.unwrap();
    assert_eq!(r["revert_after_s"], 15);
    assert_eq!(pc.screens(), desk(), "the portrait screen and the offset main one are back");
    time_runs_out().await;
    assert_eq!(pc.screens(), flat(), "nobody kept it");
    assert_eq!(pc.w.lock().unwrap().applied, [1, 1], "both temporary: GNOME's own saved layout is untouched");
    assert!(pc.refused("keep", json!({})).await.contains("undone already"), "too late to keep it");

    pc.call("apply_profile", name.clone()).await.unwrap();
    pc.call("keep", json!({})).await.unwrap();
    time_runs_out().await;
    assert_eq!(pc.screens(), desk(), "kept");
    assert_eq!(pc.w.lock().unwrap().applied, [1, 1, 1, 2]);
    assert_eq!(pc.call("profiles", json!({})).await.unwrap()["profiles"][0]["current"], true);

    pc.set(flat());
    pc.call("apply_profile", name).await.unwrap();
    pc.call("revert", json!({})).await.unwrap();
    assert_eq!(pc.screens(), flat(), "undone at once");
}

#[tokio::test]
async fn a_restart_of_the_agent_goes_back_too() {
    let Some(pc) = pc().await else { return };
    pc.saved_then_flat().await;
    pc.call("apply_profile", json!({ "name": "Desk" })).await.unwrap();
    pc.m.release(ReleaseReason::LastSessionClosed).await;
    assert_eq!(pc.screens(), desk(), "a deck that drops out may come back in time to keep it");
    pc.m.release(ReleaseReason::Shutdown).await;
    assert_eq!(pc.screens(), flat());
}

#[tokio::test]
async fn one_change_at_a_time() {
    let Some(pc) = pc().await else { return };
    pc.saved_then_flat().await;
    let name = json!({ "name": "Desk" });
    let (a, b) = tokio::join!(pc.call("apply_profile", name.clone()), pc.call("apply_profile", name));
    assert!(a.is_ok() != b.is_ok(), "two decks at once: one wins");
    assert!(pc.refused("save_profile", json!({ "name": "Trial" })).await.contains("Keep or undo"));
    time_runs_out().await;
    assert_eq!(pc.screens(), flat(), "back to how it was before either");
}

#[tokio::test]
async fn a_missing_monitor_is_named_and_nothing_changes() {
    let Some(pc) = pc().await else { return };
    pc.saved_then_flat().await;
    let alone = vec![(0, 0, 0, true, "DP-1".to_string())];
    pc.w.lock().unwrap().plug(&BOTH[..1]);
    pc.set(alone.clone());
    let r = pc.call("profiles", json!({})).await.unwrap();
    assert_eq!(r["profiles"][0]["missing"], json!(["ACME Tall"]));
    assert!(pc.refused("apply_profile", json!({ "name": "Desk" })).await.contains("ACME Tall isn't connected"));
    // another monitor on that port isn't the one it was saved for
    pc.w.lock().unwrap().plug(&[BOTH[0], ("HDMI-1", "Telly", "9")]);
    assert!(pc.refused("apply_profile", json!({ "name": "Desk" })).await.contains("ACME Tall isn't connected"));
    assert_eq!(pc.screens(), alone);
    assert!(pc.w.lock().unwrap().applied.is_empty());
}

#[tokio::test]
async fn a_monitor_on_another_port_is_found_again() {
    let Some(pc) = pc().await else { return };
    pc.saved_then_flat().await;
    // the tall one took the wide one's port, which moved to a new one
    pc.w.lock().unwrap().plug(&[("DP-1", "Tall", "2"), ("DP-2", "Wide", "1")]);
    pc.set(vec![(0, 0, 0, true, "DP-1".into()), (1920, 0, 0, false, "DP-2".into())]);
    pc.call("apply_profile", json!({ "name": "Desk" })).await.unwrap();
    assert_eq!(pc.screens(), [(1920, 0, 1, false, "DP-1".into()), (0, 394, 0, true, "DP-2".into())]);
}

#[tokio::test]
async fn two_monitors_that_look_the_same_keep_their_places() {
    let Some(pc) = pc().await else { return };
    pc.w.lock().unwrap().plug(&[("DP-1", "Twin", ""), ("HDMI-1", "Twin", "")]);
    pc.saved_then_flat().await;
    pc.call("apply_profile", json!({ "name": "Desk" })).await.unwrap();
    assert_eq!(pc.screens(), desk());
}

/// With an Extra Display on the left, the real screens start at x 1920. GNOME
/// refuses that without the extra one, so a trial couldn't go back.
#[tokio::test]
async fn extra_display_never_gets_into_a_trial_or_a_saved_layout() {
    let Some(pc) = pc().await else { return };
    pc.w.lock().unwrap().plug(&[BOTH[0], BOTH[1], ("Meta-0", "Virtual", "0")]);
    let with_extra: Vec<Screen> = vec![
        (1920, 394, 0, true, "DP-1".into()),
        (3840, 0, 1, false, "HDMI-1".into()),
        (0, 394, 0, false, "Meta-0".into()),
    ];
    pc.set(with_extra.clone());
    let r = pc.call("save_profile", json!({ "name": "Desk" })).await.unwrap();
    assert_eq!(r["profiles"][0]["current"], true);
    assert!(pc.refused("apply_profile", json!({ "name": "Desk" })).await.contains("Close Extra Display"));
    let m = json!([{ "connector": "DP-1", "mode": A }]);
    let one = json!({ "logical": [{ "x": 0, "y": 0, "scale": 1.0, "primary": true, "monitors": m }] });
    assert!(pc.refused("arrange", one).await.contains("Close Extra Display"));
    assert_eq!(pc.screens(), with_extra);
    // gone again: the layout saved meanwhile is the plain desk
    pc.w.lock().unwrap().plug(BOTH);
    pc.set(flat());
    pc.call("apply_profile", json!({ "name": "Desk" })).await.unwrap();
    assert_eq!(pc.screens(), desk());
}

#[tokio::test]
async fn saving_replaces_by_name_and_has_a_limit() {
    let Some(pc) = pc().await else { return };
    pc.saved_then_flat().await;
    let r = pc.call("save_profile", json!({ "name": "DESK" })).await.unwrap();
    assert_eq!(r["profiles"], json!([{ "name": "DESK", "current": true, "missing": [] }]), "replaced, not added");
    assert!(pc.refused("save_profile", json!({ "name": "   " })).await.contains("Give it a name"));
    for i in 1..profiles::MAX_PROFILES {
        pc.call("save_profile", json!({ "name": format!("Nº {i}") })).await.unwrap();
    }
    assert!(pc.refused("save_profile", json!({ "name": "one more" })).await.contains("Delete one first"));
    let r = pc.call("delete_profile", json!({ "name": "nº 1" })).await.unwrap();
    assert_eq!(r["profiles"].as_array().unwrap().len(), profiles::MAX_PROFILES - 1);
    assert!(pc.refused("delete_profile", json!({ "name": "nº 1" })).await.contains("no saved layout"));
    assert!(pc.refused("apply_profile", json!({ "name": "nº 1" })).await.contains("no saved layout"));
}

#[tokio::test]
async fn a_damaged_file_is_never_written_over() {
    let Some(pc) = pc().await else { return };
    pc.saved_then_flat().await;
    let path = pc.m.profiles_path.clone().unwrap();
    std::fs::write(&path, "[{\"name\": \"Desk\", ").unwrap();
    for (method, p) in [("profiles", json!({})), ("save_profile", json!({ "name": "New" }))] {
        assert!(pc.refused(method, p).await.contains("damaged"));
    }
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "[{\"name\": \"Desk\", ");
}
