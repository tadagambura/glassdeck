//! A layout nobody kept always goes back: the module's own calls against a
//! fake Mutter on a private bus. Nothing here can reach the real one. Saved
//! layouts use the same fake PC (profile_tests.rs).
#![allow(clippy::unwrap_used)]

use std::collections::HashMap;

use zbus::OwnedVariant;

use super::*;

pub(super) const A: &str = "1920x1080@60.000";

/// x, y, transform, primary, connector
pub(super) type Screen = (i32, i32, u32, bool, String);

pub(super) struct World {
    serial: u32,
    /// connector, product, serial number
    plugged: Vec<(String, String, String)>,
    screens: Vec<Screen>,
    /// the method of each change: 1 temporary, 2 persistent
    pub(super) applied: Vec<u32>,
    /// how many of the next changes GNOME refuses
    refuse: u32,
    /// GNOME doesn't answer this call for now ("state" or "apply")
    hold: Option<&'static str>,
    /// such a call is waiting
    held: bool,
}

impl World {
    pub(super) fn plug(&mut self, list: &[(&str, &str, &str)]) {
        self.serial += 1;
        self.plugged = list.iter().map(|m| (m.0.into(), m.1.into(), m.2.into())).collect();
    }
}

/// One call at a time, in order, like the real one: while it's busy with one,
/// the next ones wait.
struct FakeMutter(Arc<Mutex<World>>, tokio::sync::Mutex<()>);

impl FakeMutter {
    async fn busy(&self, call: &str) {
        loop {
            {
                let mut w = self.0.lock().unwrap();
                if w.hold != Some(call) {
                    return;
                }
                w.held = true;
            }
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
    }
}

type WireLogical = (i32, i32, f64, u32, bool, Vec<(String, String, HashMap<String, OwnedVariant>)>);

#[zbus::interface(name = "org.gnome.Mutter.DisplayConfig")]
impl FakeMutter {
    async fn get_current_state(&self) -> layout::State {
        let _turn = self.1.lock().await;
        self.busy("state").await;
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

    async fn apply_monitors_config(
        &self,
        serial: u32,
        method: u32,
        logical: Vec<WireLogical>,
        _props: HashMap<String, OwnedVariant>,
    ) -> zbus::fdo::Result<()> {
        let _turn = self.1.lock().await;
        self.busy("apply").await;
        let mut w = self.0.lock().unwrap();
        if w.refuse > 0 || serial != w.serial {
            w.refuse = w.refuse.saturating_sub(1);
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

pub(super) struct Pc {
    pub(super) m: DisplayModule,
    pub(super) w: Arc<Mutex<World>>,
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

/// How the PC starts: the main screen, and an upright one on its right.
pub(super) fn desk() -> Vec<Screen> {
    vec![(0, 394, 0, true, "DP-1".into()), (1920, 0, 1, false, "HDMI-1".into())]
}

/// What the tests change it to: both flat.
pub(super) fn flat() -> Vec<Screen> {
    vec![(0, 0, 0, true, "DP-1".into()), (1920, 0, 0, false, "HDMI-1".into())]
}

fn flat_params() -> Value {
    let one = |x: i32, primary: bool, c: &str| json!({ "x": x, "y": 0, "scale": 1.0, "primary": primary, "monitors": [{ "connector": c, "mode": A }] });
    json!({ "logical": [one(0, true, "DP-1"), one(1920, false, "HDMI-1")] })
}

pub(super) const BOTH: &[(&str, &str, &str)] = &[("DP-1", "Wide", "1"), ("HDMI-1", "Tall", "2")];

/// A PC arranged like `desk()`, or `None` without dbus-daemon.
pub(super) async fn pc() -> Option<Pc> {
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
    let mut world =
        World { serial: 1, plugged: vec![], screens: desk(), applied: vec![], refuse: 0, hold: None, held: false };
    world.plug(BOTH);
    let w = Arc::new(Mutex::new(world));
    let mutter = zbus::connection::Builder::address(addr.trim())
        .name("org.gnome.Mutter.DisplayConfig")
        .serve_at("/org/gnome/Mutter/DisplayConfig", FakeMutter(w.clone(), Default::default()))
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
    pub(super) async fn call(&self, method: &str, params: Value) -> Result<Value, RpcError> {
        let spec = METHODS.iter().find(|s| s.name == method).unwrap();
        self.schemas.check(spec.params_schema, &params).unwrap();
        let r = self.m.call(&CallCtx::for_test(), method, params).await?;
        self.schemas.check(spec.result_schema, &r).unwrap();
        Ok(r)
    }
    pub(super) async fn refused(&self, method: &str, params: Value) -> String {
        self.call(method, params).await.unwrap_err().message
    }
    /// The deck drops out while GNOME is busy with `on`: the router then drops
    /// the call where it is. GNOME answers a moment later.
    pub(super) async fn dropped(&self, method: &str, params: Value, on: &'static str) {
        self.hold(on);
        tokio::select! {
            r = self.call(method, params) => panic!("finished first: {r:?}"),
            () = self.held() => {}
        }
        self.w.lock().unwrap().hold = None;
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    fn hold(&self, on: &'static str) {
        let mut w = self.w.lock().unwrap();
        w.hold = Some(on);
        w.held = false;
    }
    async fn held(&self) {
        while !self.w.lock().unwrap().held {
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
    }
    fn refuse(&self, n: u32) {
        self.w.lock().unwrap().refuse = n;
    }
    pub(super) fn screens(&self) -> Vec<Screen> {
        let mut s = self.w.lock().unwrap().screens.clone();
        s.sort_by(|a, b| a.4.cmp(&b.4));
        s
    }
    pub(super) fn set(&self, screens: Vec<Screen>) {
        let mut w = self.w.lock().unwrap();
        w.serial += 1;
        w.screens = screens;
    }
    /// Up to 3 s for the screens to be as in `want`.
    pub(super) async fn becomes(&self, want: Vec<Screen>) -> bool {
        for _ in 0..150 {
            if self.screens() == want {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        false
    }
    async fn try_flat(&self) {
        assert_eq!(self.call("arrange", flat_params()).await.unwrap()["revert_after_s"], 15);
        assert_eq!(self.screens(), flat());
    }
}

/// Lets the trial's 15 s go by at once.
pub(super) async fn time_runs_out() {
    tokio::time::sleep(Duration::from_millis(20)).await; // its timer is set
    tokio::time::pause();
    tokio::time::advance(layout::REVERT_AFTER + Duration::from_millis(10)).await;
    tokio::time::resume();
    tokio::time::sleep(Duration::from_millis(100)).await;
}

#[tokio::test]
async fn it_goes_back_by_itself_unless_kept() {
    let Some(pc) = pc().await else { return };
    pc.try_flat().await;
    time_runs_out().await;
    assert!(pc.becomes(desk()).await, "nobody kept it");
    assert_eq!(pc.w.lock().unwrap().applied, [1, 1], "both temporary: GNOME's own saved layout is untouched");
    assert!(pc.refused("keep", json!({})).await.contains("undone already"), "too late to keep it");

    pc.try_flat().await;
    pc.call("revert", json!({})).await.unwrap();
    assert_eq!(pc.screens(), desk(), "undone at once");

    pc.try_flat().await;
    pc.call("keep", json!({})).await.unwrap();
    time_runs_out().await;
    assert_eq!(pc.screens(), flat(), "kept");
    assert_eq!(pc.w.lock().unwrap().applied, [1, 1, 1, 1, 1, 2]);
}

#[tokio::test]
async fn a_deck_that_drops_out_during_the_switch() {
    let Some(pc) = pc().await else { return };
    pc.dropped("arrange", flat_params(), "apply").await;
    assert_eq!(pc.screens(), flat(), "GNOME had the order already");
    time_runs_out().await;
    assert!(pc.becomes(desk()).await, "nobody kept it");
}

#[tokio::test]
async fn a_deck_that_drops_out_during_undo() {
    let Some(pc) = pc().await else { return };
    pc.try_flat().await;
    pc.dropped("revert", json!({}), "state").await;
    time_runs_out().await;
    assert!(pc.becomes(desk()).await);
}

#[tokio::test]
async fn gnome_refuses_to_keep_it() {
    let Some(pc) = pc().await else { return };
    pc.try_flat().await;
    pc.refuse(1);
    assert!(pc.refused("keep", json!({})).await.contains("GNOME refused"));
    time_runs_out().await;
    assert!(pc.becomes(desk()).await, "it wasn't kept");
}

#[tokio::test]
async fn gnome_refuses_the_way_back_at_first() {
    let Some(pc) = pc().await else { return };
    pc.try_flat().await;
    pc.refuse(2);
    time_runs_out().await;
    assert!(pc.becomes(desk()).await, "by itself");
    pc.try_flat().await;
    pc.refuse(2);
    pc.call("revert", json!({})).await.unwrap();
    assert_eq!(pc.screens(), desk(), "with Undo");
}

#[tokio::test]
async fn an_undo_that_fails_says_so_and_the_countdown_still_goes_back() {
    let Some(pc) = pc().await else { return };
    pc.try_flat().await;
    pc.refuse(u32::MAX);
    assert!(pc.refused("revert", json!({})).await.contains("didn't change back"));
    assert_eq!(pc.call("monitors", json!({})).await.unwrap()["pending"], true);
    pc.refuse(0);
    time_runs_out().await;
    assert!(pc.becomes(desk()).await);
}

#[tokio::test]
async fn the_agent_stops_during_a_trial() {
    let Some(pc) = pc().await else { return };
    pc.try_flat().await;
    pc.m.release(ReleaseReason::LastSessionClosed).await;
    assert_eq!(pc.screens(), flat(), "a deck that drops out may come back in time to keep it");
    pc.m.release(ReleaseReason::Shutdown).await;
    assert_eq!(pc.screens(), desk());
    assert!(pc.call("arrange", flat_params()).await.is_err(), "and no new one starts");
}

#[tokio::test]
async fn the_agent_stops_during_the_switch() {
    let Some(pc) = pc().await else { return };
    pc.hold("apply");
    let stop = async {
        pc.held().await;
        let let_go = async {
            tokio::time::sleep(Duration::from_millis(50)).await;
            pc.w.lock().unwrap().hold = None;
        };
        tokio::join!(pc.m.release(ReleaseReason::Shutdown), let_go);
    };
    let _ = tokio::join!(pc.call("arrange", flat_params()), stop);
    assert_eq!(pc.screens(), desk());
}

#[tokio::test]
async fn two_decks_at_once() {
    let Some(pc) = pc().await else { return };
    let (a, b) = tokio::join!(pc.call("arrange", flat_params()), pc.call("arrange", flat_params()));
    assert!(a.is_ok() != b.is_ok(), "one wins");
    time_runs_out().await;
    assert!(pc.becomes(desk()).await, "back to how it was before either");
}

/// With an Extra Display on the left, the real screens start at x 1920. GNOME
/// refuses that without the extra one, so a trial couldn't go back.
#[tokio::test]
async fn no_trial_while_an_extra_display_is_on() {
    let Some(pc) = pc().await else { return };
    pc.w.lock().unwrap().plug(&[BOTH[0], BOTH[1], ("Meta-0", "Virtual", "0")]);
    let with_extra: Vec<Screen> = vec![
        (1920, 394, 0, true, "DP-1".into()),
        (3840, 0, 1, false, "HDMI-1".into()),
        (0, 394, 0, false, "Meta-0".into()),
    ];
    pc.set(with_extra.clone());
    assert!(pc.refused("arrange", flat_params()).await.contains("Close Extra Display"));
    assert_eq!(pc.screens(), with_extra);
}

#[tokio::test]
async fn no_trial_while_an_extra_display_is_starting() {
    let Some(pc) = pc().await else { return };
    let entry = Entry {
        device: "other".into(),
        width: 1920,
        height: 1080,
        since: String::new(),
        connected: AtomicBool::new(false),
        stop: CancellationToken::new(),
    };
    pc.m.displays.lock().unwrap().insert("x".into(), Arc::new(entry)); // GNOME doesn't list it yet
    assert!(pc.refused("arrange", flat_params()).await.contains("Close Extra Display"));
    assert_eq!(pc.screens(), desk());
}

/// GNOME freezes, and does what it was told once it wakes up.
#[tokio::test]
async fn gnome_freezes_during_the_switch() {
    let Some(pc) = pc().await else { return };
    pc.hold("apply");
    assert!(pc.refused("arrange", flat_params()).await.contains("didn't answer"));
    assert_eq!(pc.screens(), desk());
    pc.w.lock().unwrap().hold = None;
    assert!(pc.becomes(flat()).await, "the late order");
    time_runs_out().await;
    assert!(pc.becomes(desk()).await, "nobody kept it");
}

#[tokio::test]
async fn gnome_is_frozen_when_the_time_runs_out() {
    let Some(pc) = pc().await else { return };
    pc.try_flat().await;
    pc.hold("state");
    time_runs_out().await;
    tokio::time::sleep(Duration::from_secs(6)).await;
    assert_eq!(pc.screens(), flat());
    pc.w.lock().unwrap().hold = None;
    assert!(pc.becomes(desk()).await, "as soon as it answers");
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(pc.call("monitors", json!({})).await.unwrap()["pending"], false);
}

#[tokio::test]
async fn gnome_is_frozen_before_the_switch() {
    let Some(pc) = pc().await else { return };
    pc.hold("state");
    assert!(pc.refused("arrange", flat_params()).await.contains("didn't answer"));
    pc.w.lock().unwrap().hold = None;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(pc.w.lock().unwrap().applied.is_empty(), "a switch the deck gave up on doesn't happen later");
    pc.try_flat().await; // and the next one works
}
