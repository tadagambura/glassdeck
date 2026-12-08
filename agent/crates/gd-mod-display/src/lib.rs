//! GlassDeck `display` module: Extra Display (docs/DISPLAY.md).
//!
//! `display.start` creates a GNOME virtual monitor (Mutter RecordVirtual, no
//! dialog) and returns a stream path. When the deck opens it, the monitor's
//! frames are encoded to H.264 and sent as binary messages; the deck's input
//! comes back as JSON and is injected through Mutter RemoteDesktop.

pub mod abr;
pub mod brightness;
pub mod encoder;
pub mod h264;
pub mod input;
pub mod layout;
pub mod mutter;
#[cfg(all(test, unix))]
mod profile_tests;
pub mod profiles;
mod trial;
#[cfg(all(test, unix))]
mod trial_tests;

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures::StreamExt;
use gd_core::{
    CallCtx, CapStatus, Capability, Host, MethodSpec, Module, ReleaseReason, Risk, RpcError, StreamConn, async_trait,
};
use serde_json::{Value, json};
use tokio::io::AsyncReadExt;
use tokio::sync::Notify;
use tokio_util::sync::CancellationToken;

pub const SCHEMAS: &str = include_str!("../../../../protocol/v1/display.schema.json");

pub fn schema_id(name: &str) -> String {
    format!("urn:glassdeck:v1:display:{name}")
}

pub const CAPABILITY: &str = "display.virtual";
/// Displays › Monitors: the PC's real monitors and their arrangement.
pub const MONITORS: &str = "display.monitors";
/// Monitor brightness over DDC/CI.
pub const BRIGHTNESS: &str = "display.brightness";
/// Changing the PC's monitor layout. Not granted by default: Tada grants it.
const CONFIGURE: &str = "display.configure";
pub const SCOPE: &str = "display.extend";
/// Virtual displays at once on one PC.
pub const MAX_DISPLAYS: usize = 2;

static METHODS: &[MethodSpec] = &[
    MethodSpec {
        name: "start",
        scope: SCOPE,
        risk: Risk::Consequential,
        params_schema: "urn:glassdeck:v1:display:StartParams",
        result_schema: "urn:glassdeck:v1:display:StartResult",
    },
    MethodSpec {
        name: "stop",
        scope: SCOPE,
        risk: Risk::Benign,
        params_schema: "urn:glassdeck:v1:display:StopParams",
        result_schema: "urn:glassdeck:v1:display:Empty",
    },
    MethodSpec {
        name: "list",
        scope: SCOPE,
        risk: Risk::Read,
        params_schema: "urn:glassdeck:v1:display:ListParams",
        result_schema: "urn:glassdeck:v1:display:ListResult",
    },
    MethodSpec {
        name: "monitors",
        scope: "monitor.read",
        risk: Risk::Read,
        params_schema: "urn:glassdeck:v1:display:ListParams",
        result_schema: "urn:glassdeck:v1:display:MonitorsResult",
    },
    MethodSpec {
        name: "arrange",
        scope: CONFIGURE,
        risk: Risk::Consequential,
        params_schema: "urn:glassdeck:v1:display:ArrangeParams",
        result_schema: "urn:glassdeck:v1:display:ArrangeResult",
    },
    MethodSpec {
        name: "keep",
        scope: CONFIGURE,
        risk: Risk::Benign,
        params_schema: "urn:glassdeck:v1:display:ListParams",
        result_schema: "urn:glassdeck:v1:display:Empty",
    },
    MethodSpec {
        name: "revert",
        scope: CONFIGURE,
        risk: Risk::Benign,
        params_schema: "urn:glassdeck:v1:display:ListParams",
        result_schema: "urn:glassdeck:v1:display:Empty",
    },
    MethodSpec {
        name: "brightness",
        scope: "monitor.read",
        risk: Risk::Read,
        params_schema: "urn:glassdeck:v1:display:ListParams",
        result_schema: "urn:glassdeck:v1:display:BrightnessResult",
    },
    MethodSpec {
        name: "set_brightness",
        scope: CONFIGURE,
        risk: Risk::Benign,
        params_schema: "urn:glassdeck:v1:display:SetBrightnessParams",
        result_schema: "urn:glassdeck:v1:display:BrightnessResult",
    },
    MethodSpec {
        name: "profiles",
        scope: "monitor.read",
        risk: Risk::Read,
        params_schema: "urn:glassdeck:v1:display:ListParams",
        result_schema: "urn:glassdeck:v1:display:ProfilesResult",
    },
    MethodSpec {
        name: "save_profile",
        scope: CONFIGURE,
        risk: Risk::Benign,
        params_schema: "urn:glassdeck:v1:display:ProfileName",
        result_schema: "urn:glassdeck:v1:display:ProfilesResult",
    },
    MethodSpec {
        name: "apply_profile",
        scope: CONFIGURE,
        risk: Risk::Consequential,
        params_schema: "urn:glassdeck:v1:display:ProfileName",
        result_schema: "urn:glassdeck:v1:display:ArrangeResult",
    },
    MethodSpec {
        name: "delete_profile",
        scope: CONFIGURE,
        risk: Risk::Benign,
        params_schema: "urn:glassdeck:v1:display:ProfileName",
        result_schema: "urn:glassdeck:v1:display:ProfilesResult",
    },
];

/// Message types, host → deck (docs/DISPLAY.md §2).
pub mod msg {
    pub const CONFIG: u8 = 0x01;
    pub const KEY: u8 = 0x02;
    pub const DELTA: u8 = 0x03;
    pub const BYE: u8 = 0x05;
}

struct Entry {
    device: String,
    width: u32,
    height: u32,
    since: String,
    connected: AtomicBool,
    stop: CancellationToken,
}

#[derive(Default)]
struct State {
    bus: Option<zbus::Connection>,
    encoder: Option<Result<encoder::Kind, String>>,
    problem: Option<String>,
    monitors_problem: Option<String>,
    /// Connector → i2c bus for monitors that answer DDC/CI; Err = why none.
    ddc: Option<Result<std::collections::BTreeMap<String, u32>, String>>,
}

#[derive(Default)]
pub struct DisplayModule {
    state: Mutex<State>,
    trials: trial::Trials,
    /// Where saved layouts are kept; `None`: the usual place.
    profiles_path: Option<std::path::PathBuf>,
    /// Held while that file is read and written.
    saving: tokio::sync::Mutex<()>,
    displays: Arc<Mutex<HashMap<String, Arc<Entry>>>>,
}

pub fn module() -> Arc<dyn Module> {
    Arc::new(DisplayModule::default())
}

fn frame(kind: u8, ts_us: u64, payload: &[u8]) -> Vec<u8> {
    let mut v = Vec::with_capacity(9 + payload.len());
    v.push(kind);
    v.extend_from_slice(&ts_us.to_be_bytes());
    v.extend_from_slice(payload);
    v
}

fn json_msg(kind: u8, v: &Value) -> Vec<u8> {
    let mut out = vec![kind];
    out.extend_from_slice(v.to_string().as_bytes());
    out
}

impl DisplayModule {
    fn ddc(&self) -> Result<std::collections::BTreeMap<String, u32>, RpcError> {
        match self.state.lock().unwrap_or_else(|e| e.into_inner()).ddc.clone() {
            Some(Ok(m)) => Ok(m),
            Some(Err(why)) => Err(RpcError::unsupported(BRIGHTNESS, why)),
            None => Err(RpcError::unsupported(BRIGHTNESS, "Not checked yet.")),
        }
    }

    fn ddc_bus(&self, connector: &str) -> Result<u32, RpcError> {
        self.ddc()?.get(connector).copied().ok_or_else(|| {
            RpcError::invalid_params("/connector", "That screen doesn't take brightness over its cable.")
        })
    }

    /// Each DDC monitor's brightness in percent (one at a time: the bus is slow).
    async fn brightness(&self) -> Result<Value, RpcError> {
        let mut out = Vec::new();
        for (connector, bus) in self.ddc()? {
            out.push(match brightness::get(bus).await {
                Ok((cur, max)) if max > 0 => json!({ "connector": connector, "percent": (cur * 100 + max / 2) / max }),
                Ok(_) => json!({ "connector": connector, "problem": "The monitor reports no brightness range." }),
                Err(e) => json!({ "connector": connector, "problem": e }),
            });
        }
        Ok(json!({ "monitors": out }))
    }
    async fn dc(&self) -> Result<layout::DisplayConfig, RpcError> {
        let (bus, problem) = {
            let s = self.state.lock().unwrap_or_else(|e| e.into_inner());
            (s.bus.clone(), s.monitors_problem.clone())
        };
        if let Some(p) = problem {
            return Err(RpcError::unsupported(MONITORS, p));
        }
        let bus = bus.ok_or_else(|| RpcError::unsupported(MONITORS, "Monitor info needs a desktop session."))?;
        layout::DisplayConfig::new(&bus).await.map_err(|e| RpcError::backend(e.to_string()))
    }

    async fn monitors(&self) -> Result<Value, RpcError> {
        let dc = self.dc().await?;
        // first: it waits for a change that's under way
        let pending = self.trials.pending().await;
        let st = dc.state().await.map_err(|e| RpcError::backend(e.to_string()))?;
        let mut v = layout::describe(&st, dc.can_change().await);
        v["pending"] = json!(pending);
        Ok(v)
    }

    async fn arrange(&self, ctx: &CallCtx, p: &Value) -> Result<Value, RpcError> {
        let req: Vec<layout::ReqLogical> = serde_json::from_value(p["logical"].clone())
            .map_err(|e| RpcError::invalid_params("/logical", e.to_string()))?;
        self.try_layout(ctx, |_| Ok(req)).await
    }

    fn profiles(&self) -> Result<profiles::Store, RpcError> {
        self.profiles_path
            .clone()
            .or_else(profiles::Store::default_path)
            .map(profiles::Store::new)
            .ok_or_else(|| RpcError::unsupported(MONITORS, "This PC has no home folder to keep layouts in."))
    }

    /// The saved layouts: which one is on now, and which need a monitor that
    /// isn't connected.
    async fn list_profiles(&self) -> Result<Value, RpcError> {
        let all = self.profiles()?.load().map_err(RpcError::backend)?;
        let st = self.dc().await?.state().await.map_err(|e| RpcError::backend(e.to_string()))?;
        let now = layout::from_origin(layout::current_layout(&st));
        let list: Vec<Value> = all
            .iter()
            .map(|p| {
                let (current, missing) = match p.resolve(&st) {
                    Ok(r) => (layout::validate(&st, &r).is_ok_and(|l| layout::same(l, now.clone())), vec![]),
                    Err(missing) => (false, missing),
                };
                json!({ "name": p.name, "current": current, "missing": missing })
            })
            .collect();
        Ok(json!({ "profiles": list }))
    }

    async fn save_profile(&self, p: &Value) -> Result<Value, RpcError> {
        let name = profiles::clean_name(p["name"].as_str().unwrap_or_default())
            .ok_or_else(|| RpcError::invalid_params("/name", "Give it a name of up to 40 characters."))?;
        {
            // what's on trial isn't a layout anyone chose yet
            let _no_trial = self.trials.hold_off().await?;
            let st = self.dc().await?.state().await.map_err(|e| RpcError::backend(e.to_string()))?;
            let new = profiles::Profile::capture(name, &st);
            if new.logical.is_empty() {
                return Err(RpcError::backend("No monitor is on, so there's no layout to save."));
            }
            let _file = self.saving.lock().await;
            self.profiles()?.save(new).map_err(RpcError::backend)?;
        }
        self.list_profiles().await
    }

    async fn apply_profile(&self, ctx: &CallCtx, p: &Value) -> Result<Value, RpcError> {
        let prof = self
            .profiles()?
            .get(p["name"].as_str().unwrap_or_default())
            .map_err(RpcError::backend)?
            .ok_or_else(|| RpcError::not_found("There's no saved layout by that name."))?;
        self.try_layout(ctx, move |st| {
            prof.resolve(st).map_err(|missing| match missing.as_slice() {
                [one] => format!("{one} isn't connected, and “{}” needs it.", prof.name),
                many => format!("{} aren't connected, and “{}” needs them.", many.join(" and "), prof.name),
            })
        })
        .await
    }

    async fn delete_profile(&self, p: &Value) -> Result<Value, RpcError> {
        {
            let _file = self.saving.lock().await;
            if !self.profiles()?.delete(p["name"].as_str().unwrap_or_default()).map_err(RpcError::backend)? {
                return Err(RpcError::not_found("There's no saved layout by that name."));
            }
        }
        self.list_profiles().await
    }

    async fn try_layout(
        &self,
        ctx: &CallCtx,
        want: impl FnOnce(&layout::State) -> Result<Vec<layout::ReqLogical>, String> + Send + 'static,
    ) -> Result<Value, RpcError> {
        let dc = self.dc().await?;
        if !dc.can_change().await {
            return Err(RpcError::unsupported(MONITORS, "GNOME doesn't allow changing the monitor layout on this PC."));
        }
        let displays = self.displays.clone();
        let extra = move || !displays.lock().unwrap_or_else(|e| e.into_inner()).is_empty();
        self.trials.start(dc, ctx.device.0.clone(), extra, want).await?;
        Ok(json!({ "revert_after_s": layout::REVERT_AFTER.as_secs() }))
    }

    /// `keep`: make the trial layout permanent. `revert`: go back now.
    async fn settle(&self, ctx: &CallCtx, keep: bool) -> Result<Value, RpcError> {
        self.trials.settle(ctx.device.0.clone(), keep).await?;
        Ok(json!({}))
    }

    fn ready(&self) -> Result<(zbus::Connection, encoder::Kind), RpcError> {
        let s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(p) = &s.problem {
            return Err(RpcError::unsupported(CAPABILITY, p.clone()));
        }
        let bus =
            s.bus.clone().ok_or_else(|| RpcError::unsupported(CAPABILITY, "Extra Display needs a desktop session."))?;
        match &s.encoder {
            Some(Ok(k)) => Ok((bus, *k)),
            Some(Err(why)) => Err(RpcError::unsupported(CAPABILITY, why.clone())),
            None => Err(RpcError::unsupported(CAPABILITY, "Extra Display isn't set up yet.")),
        }
    }

    async fn start(&self, ctx: &CallCtx, p: &Value) -> Result<Value, RpcError> {
        let (bus, kind) = self.ready()?;
        let blobs = ctx.blobs.clone().ok_or_else(|| RpcError::unsupported(CAPABILITY, "No stream transport."))?;
        if let Some(codecs) = p.get("codecs").and_then(Value::as_array)
            && !codecs.iter().filter_map(Value::as_str).any(|c| c.starts_with("avc1"))
        {
            return Err(RpcError::unsupported(CAPABILITY, "This PC can only send H.264 video for now."));
        }
        // even sizes for 4:2:0, widths a multiple of 8 for tight rows
        let width = (p["width"].as_u64().unwrap_or(1920) as u32) & !7;
        let height = (p["height"].as_u64().unwrap_or(1080) as u32) & !1;
        let max_fps = p.get("max_fps").and_then(Value::as_u64).unwrap_or(60) as u32;
        let q = Quality {
            max_fps,
            max_kbps: p.get("max_kbps").and_then(Value::as_u64).map(|k| k.clamp(1_000, 50_000) as u32),
        };
        let device = ctx.device.0.clone();

        // one per deck (a new start replaces it), MAX_DISPLAYS per PC
        {
            let d = self.displays.lock().unwrap_or_else(|e| e.into_inner());
            for e in d.values().filter(|e| e.device == device) {
                e.stop.cancel();
            }
            if d.values().filter(|e| e.device != device).count() >= MAX_DISPLAYS {
                return Err(RpcError::backend("This PC already has two extra displays."));
            }
        }

        // a trial must not be what's remembered as the layout to go back to
        // when this display closes, and none may start before it's listed
        let no_trial = self.trials.hold_off().await?;
        let side: layout::Side =
            serde_json::from_value(p.get("side").cloned().unwrap_or(Value::Null)).unwrap_or_default();
        // the real screens as they are now: GNOME builds its own default layout
        // when the new monitor appears (losing rotations and positions), so we
        // put these back exactly, with the new one beside the main screen
        let keep = match layout::DisplayConfig::new(&bus).await {
            Ok(dc) => match dc.state().await {
                Ok(st) => Some((Arc::new(dc), layout::current_layout(&st))),
                Err(e) => {
                    tracing::warn!(%e, "couldn't read the monitor layout before Extra Display");
                    None
                }
            },
            Err(_) => None,
        };
        let vm = Arc::new(
            mutter::VirtualMonitor::start(&bus)
                .await
                .map_err(|e| RpcError::backend(format!("GNOME didn't create the display: {e}")))?,
        );
        let id = hex::encode(rand::random::<[u8; 6]>());
        let entry = Arc::new(Entry {
            device: device.clone(),
            width,
            height,
            since: gd_core::audit::now_rfc3339(),
            connected: AtomicBool::new(false),
            stop: CancellationToken::new(),
        });
        self.displays.lock().unwrap_or_else(|e| e.into_inner()).insert(id.clone(), entry.clone());
        drop(no_trial);

        let (e2, vm2, displays, id2) = (entry.clone(), vm.clone(), self.displays.clone(), id.clone());
        let handler: gd_core::StreamHandler = Box::new(move |conn: StreamConn| {
            Box::pin(async move {
                e2.connected.store(true, Ordering::SeqCst);
                // only once frames flow: changing the layout while the encoder
                // is still connecting to the new monitor ends the stream
                let live = CancellationToken::new();
                let moved = Arc::new(Notify::new());
                if let Some((dc, prev)) = keep.clone() {
                    let (moved, ended, bus) = (moved.clone(), e2.stop.clone(), bus.clone());
                    tokio::spawn(when_live(live.clone(), e2.stop.clone(), async move {
                        // listen first, so our own change is heard too
                        let changes = dc.changes().await;
                        place_virtual(dc.clone(), prev, side).await;
                        tokio::spawn(follow_pointer(bus, dc, ended.clone()));
                        match changes {
                            Ok(c) => tell_moves(c, moved, ended).await,
                            Err(e) => {
                                tracing::warn!(%e, "can't follow layout changes");
                                moved.notify_one();
                            }
                        }
                    }));
                }
                run(conn, &vm2, kind, width, height, q, &e2.stop, &live, &moved).await;
                e2.stop.cancel();
                vm2.stop().await;
                if let Some((dc, prev)) = keep {
                    restore_layout(&dc, &prev).await;
                }
                displays.lock().unwrap_or_else(|e| e.into_inner()).remove(&id2);
                tracing::info!(display = %id2, "extra display closed");
            })
        });
        let token = match blobs.stream(&ctx.device, handler) {
            Ok(t) => t,
            Err(e) => {
                vm.stop().await;
                self.displays.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
                return Err(e);
            }
        };

        // if the deck never connects, or stop comes first, take the monitor away
        let (e3, vm3, displays, id3) = (entry.clone(), vm.clone(), self.displays.clone(), id.clone());
        let ttl = Duration::from_secs(u64::from(token.expires_s) + 5);
        tokio::spawn(async move {
            tokio::select! {
                _ = e3.stop.cancelled() => {}
                _ = tokio::time::sleep(ttl) => {}
            }
            if !e3.connected.load(Ordering::SeqCst) {
                e3.stop.cancel();
                vm3.stop().await;
                displays.lock().unwrap_or_else(|e| e.into_inner()).remove(&id3);
            }
        });

        tracing::info!(display = %id, %width, %height, device = %device, "extra display created");
        // relative_pointer: this agent takes `move` (trackpad mode runs across all screens)
        Ok(
            json!({ "id": id, "stream": token, "width": width, "height": height, "codec": "avc1", "relative_pointer": true }),
        )
    }
}

/// Streams one display until the deck hangs up, the display is stopped or the
/// encoder dies, then lets go of any button, touch or key the deck still held.
#[allow(clippy::too_many_arguments)]
async fn run(
    conn: StreamConn,
    vm: &mutter::VirtualMonitor,
    kind: encoder::Kind,
    width: u32,
    height: u32,
    q: Quality,
    stop: &CancellationToken,
    live: &CancellationToken,
    moved: &Notify,
) {
    let mut input = input::Input::new(width, height);
    stream(conn, vm, &mut input, kind, width, height, q, stop, live, moved).await;
    input.release_all(vm).await;
}

/// Why this desktop can't have an Extra Display, in words for the deck's page,
/// or `None` on GNOME Wayland (where Mutter is still asked). Only GNOME's
/// Mutter can make a virtual monitor today; the others are reported honestly.
fn desktop_problem(kind: &str, server: &str) -> Option<&'static str> {
    Some(match (kind, server) {
        ("gnome", "wayland") => return None,
        ("gnome", _) => {
            "Extra Display needs GNOME on Wayland, and this PC is running GNOME on X11 (Xorg). \
             Log out and choose \"GNOME\" rather than \"GNOME on Xorg\" at the login screen."
        }
        ("kde", _) => {
            "Extra Display doesn't work on KDE Plasma yet. For now it needs GNOME on Wayland, \
             whose virtual monitors it uses."
        }
        ("sway", _) => {
            "Extra Display doesn't work on Sway yet. For now it needs GNOME on Wayland, \
             whose virtual monitors it uses."
        }
        ("windows", _) => {
            "Extra Display on Windows needs a virtual display driver, which this version doesn't have yet."
        }
        ("none", _) | (_, "none") => {
            "Extra Display needs a desktop session, and the agent isn't running inside one. Start it from your desktop login."
        }
        (_, "x11") => "Extra Display doesn't work on X11 desktops. It needs GNOME on Wayland.",
        _ => "Extra Display doesn't work on this desktop yet. It needs GNOME on Wayland.",
    })
}

const SETTLE_BEFORE_PLACING: Duration = Duration::from_secs(1);

/// What the deck asked for: a frame-rate cap and an optional bitrate cap
/// (a quality preset); the bitrate adapts below the cap.
#[derive(Debug, Clone, Copy)]
struct Quality {
    max_fps: u32,
    max_kbps: Option<u32>,
}

/// Runs `then` once the first frame has gone to the deck (`live`); never if
/// the display ends first. Returns whether it ran.
async fn when_live(
    live: CancellationToken,
    ended: CancellationToken,
    then: impl std::future::Future<Output = ()>,
) -> bool {
    tokio::select! {
        biased;
        () = ended.cancelled() => false,
        () = live.cancelled() => {
            // and a moment longer: a layout change in the stream's first
            // instants ended it; once video has flowed for a while it holds
            tokio::select! {
                biased;
                () = ended.cancelled() => return false,
                () = tokio::time::sleep(SETTLE_BEFORE_PLACING) => {}
            }
            then.await;
            true
        }
    }
}

/// Once GNOME shows the Extra Display monitor, lays the screens out again:
/// the real ones exactly as before, the new one on `side` of the main screen.
/// A temporary config, so GNOME's saved layouts are untouched.
async fn place_virtual(dc: Arc<layout::DisplayConfig>, prev: Vec<layout::ApplyLogical>, side: layout::Side) {
    for _ in 0..50 {
        tokio::time::sleep(Duration::from_millis(100)).await;
        let Ok(st) = dc.state().await else { continue };
        let Ok(want) = layout::with_virtual(&prev, &st, side) else { continue };
        match dc.apply(&want, false).await {
            Ok(()) => tracing::info!(?side, "extra display placed; other screens kept as they were"),
            Err(e) => tracing::warn!(%e, "couldn't place the extra display"),
        }
        return;
    }
    tracing::warn!("the extra display never showed up in GNOME's layout");
}

/// How long the layout must be quiet before the capture restarts: one change
/// can send several signals.
const LAYOUT_QUIET: Duration = Duration::from_millis(300);

/// Tells the stream when the screens were rearranged. After any layout change
/// Mutter (seen on 50.1) sends a virtual monitor's running capture nothing
/// more, neither windows nor the pointer, until the capture starts again.
async fn tell_moves<S: futures::Stream + Unpin>(mut changes: S, moved: Arc<Notify>, ended: CancellationToken) {
    loop {
        tokio::select! {
            () = ended.cancelled() => return,
            c = changes.next() => if c.is_none() { return },
        }
        while let Ok(c) = tokio::time::timeout(LAYOUT_QUIET, changes.next()).await {
            if c.is_none() {
                break;
            }
        }
        moved.notify_one();
    }
}

/// Keeps the pointer in the extra display's picture ([`mutter::PointerFollower`])
/// until it closes. A layout change can end the capture, so it starts again then.
async fn follow_pointer(bus: zbus::Connection, dc: Arc<layout::DisplayConfig>, ended: CancellationToken) {
    let moved = Arc::new(Notify::new());
    moved.notify_one(); // the first start
    match dc.changes().await {
        Ok(c) => drop(tokio::spawn(tell_moves(c, moved.clone(), ended.clone()))),
        Err(e) => tracing::warn!(%e, "can't follow layout changes for the pointer"),
    }
    let mut now: Option<mutter::PointerFollower> = None;
    loop {
        tokio::select! {
            () = ended.cancelled() => break,
            () = moved.notified() => {}
        }
        if let Some(f) = now.take() {
            f.stop().await;
        }
        let on = dc.state().await.map(|st| layout::virtual_connectors(&st)).unwrap_or_default();
        if on.is_empty() {
            continue;
        }
        match mutter::PointerFollower::start(&bus, &on).await {
            Ok(f) => {
                tracing::info!(?on, "extra display: the pointer is drawn into the picture");
                now = Some(f);
            }
            Err(e) => tracing::warn!(%e, "extra display: the pointer may lag, GNOME refused to draw it"),
        }
    }
    if let Some(f) = now {
        f.stop().await;
    }
}

/// After the Extra Display monitor is gone, makes sure the real screens are
/// exactly as before it started (GNOME normally restores its saved layout;
/// this covers the times it doesn't).
async fn restore_layout(dc: &layout::DisplayConfig, prev: &[layout::ApplyLogical]) {
    for _ in 0..30 {
        tokio::time::sleep(Duration::from_millis(100)).await;
        let Ok(st) = dc.state().await else { continue };
        if st.1.iter().any(|m| m.0.0.starts_with("Meta-")) {
            continue; // still going away
        }
        if layout::same_layout(&st, prev) {
            tracing::info!("screens are back as they were");
        } else {
            match dc.apply(prev, false).await {
                Ok(()) => tracing::info!("screens restored to how they were before Extra Display"),
                Err(e) => tracing::warn!(%e, "couldn't restore the screens"),
            }
        }
        return;
    }
}

/// Why this desktop has no monitor info, or `None` on GNOME (Wayland or X11:
/// Mutter's DisplayConfig serves both).
fn monitors_problem(kind: &str) -> Option<&'static str> {
    match kind {
        "gnome" => None,
        "kde" => Some("Monitor info and arrangement aren't on KDE Plasma yet. They need GNOME for now."),
        "sway" => Some("Monitor info and arrangement aren't on Sway yet. They need GNOME for now."),
        "windows" => Some("Monitor info and arrangement aren't on Windows yet."),
        "none" => Some("Monitor info needs a desktop session, and the agent isn't running inside one."),
        _ => Some("Monitor info and arrangement aren't on this desktop yet. They need GNOME for now."),
    }
}

/// The deck sends `stats` every 2 s. Silence this long means the link is
/// probably gone (Wi-Fi dropped mid-drag): let go of held input at once...
const RELEASE_AFTER: Duration = Duration::from_secs(5);
/// ...and end the stream, which removes the monitor, a little later.
const GONE_AFTER: Duration = Duration::from_secs(10);

#[derive(Debug, PartialEq)]
enum Liveness {
    Fine,
    Release,
    Gone,
}

fn liveness(silent: Duration) -> Liveness {
    if silent >= GONE_AFTER {
        Liveness::Gone
    } else if silent >= RELEASE_AFTER {
        Liveness::Release
    } else {
        Liveness::Fine
    }
}

#[allow(clippy::too_many_arguments)]
async fn stream(
    mut conn: StreamConn,
    vm: &mutter::VirtualMonitor,
    input: &mut input::Input,
    kind: encoder::Kind,
    width: u32,
    height: u32,
    q: Quality,
    stop: &CancellationToken,
    live: &CancellationToken,
    moved: &Notify,
) {
    let bye = |reason: &str| json_msg(msg::BYE, &json!({ "reason": reason }));
    let mut abr = abr::Abr::new(q.max_kbps);
    let mut enc = match encoder::Encoder::spawn(kind, vm.node, width, height, q.max_fps, abr.kbps()) {
        Ok(e) => e,
        Err(e) => {
            let _ = conn.out.send(bye(&format!("The PC couldn't start the video encoder: {e}"))).await;
            return;
        }
    };
    let t0 = Instant::now();
    let mut split = h264::AuSplitter::default();
    let mut configured: Option<String> = None;
    let mut need_key = true;
    let mut buf = vec![0u8; 256 * 1024];
    let mut heard = Instant::now();
    let mut sent = 0u64;
    let mut held = 0u64;
    let mut tick = tokio::time::interval(Duration::from_secs(1));
    let reason = loop {
        let mut aus = Vec::new();
        tokio::select! {
            _ = stop.cancelled() => break Some("The extra display was turned off on the PC."),
            _ = conn.closed.cancelled() => {
                tracing::info!("extra display stream: the connection closed");
                break None;
            }
            _ = tick.tick() => match liveness(heard.elapsed()) {
                Liveness::Fine => {}
                Liveness::Release => input.release_all(vm).await,
                Liveness::Gone => break Some("The deck stopped answering."),
            },
            _ = moved.notified() => match encoder::Encoder::spawn(kind, vm.node, width, height, q.max_fps, abr.kbps()) {
                Ok(e) => {
                    tracing::info!("extra display: the screens were rearranged, capture restarted");
                    enc = e;
                    split = h264::AuSplitter::default();
                    need_key = true;
                }
                Err(e) => tracing::warn!(%e, "couldn't restart the capture after the screens were rearranged"),
            },
            m = conn.input.recv() => match m {
                Some(text) => {
                    heard = Instant::now();
                    if let Some(r) = input.handle(vm, &text).await
                        && let Some(kbps) = abr.report(abr::Report { held, ..r }, Instant::now())
                    {
                            // a new encoder at the new rate; its first frame is a key frame
                            match encoder::Encoder::spawn(kind, vm.node, width, height, q.max_fps, kbps) {
                                Ok(e) => {
                                    tracing::info!(kbps, held, ?r, "extra display: new bitrate");
                                    enc = e;
                                    split = h264::AuSplitter::default();
                                    need_key = true;
                                }
                                Err(e) => tracing::warn!(%e, "couldn't restart the encoder at a new bitrate"),
                            }
                    }
                }
                None => {
                    tracing::info!("extra display stream: the deck's input ended");
                    break None;
                }
            },
            r = enc.out.read(&mut buf) => match r {
                Ok(0) | Err(_) => break Some("The video encoder stopped."),
                Ok(n) => aus = split.push(&buf[..n]),
            },
            // the encoder went quiet: what's pending is a whole frame
            _ = tokio::time::sleep(Duration::from_millis(3)), if split.pending() > 0 => aus.extend(split.flush()),
        }
        for au in aus {
            let key = h264::is_key(&au);
            if key {
                if let Some(codec) = h264::codec_string(&au).filter(|c| configured.as_ref() != Some(c)) {
                    let cfg = json!({ "codec": codec, "width": width, "height": height });
                    if conn.out.send(json_msg(msg::CONFIG, &cfg)).await.is_err() {
                        return;
                    }
                    configured = Some(codec);
                }
                need_key = false;
            } else if need_key || configured.is_none() {
                continue;
            }
            let m = frame(if key { msg::KEY } else { msg::DELTA }, t0.elapsed().as_micros() as u64, &au);
            match conn.out.try_send(m) {
                Ok(()) => {
                    sent += 1;
                    live.cancel();
                }
                // the deck is behind: drop frames until the next key frame
                Err(tokio::sync::mpsc::error::TrySendError::Full(_)) => {
                    held += 1;
                    need_key = true;
                }
                Err(tokio::sync::mpsc::error::TrySendError::Closed(_)) => {
                    tracing::info!("extra display stream: the connection's sender closed");
                    return;
                }
            }
        }
    };
    tracing::info!(frames = sent, held, seconds = t0.elapsed().as_secs(), "extra display: video sent");
    if let Some(r) = reason {
        tracing::info!(reason = r, "extra display stream ended");
        let _ = tokio::time::timeout(Duration::from_secs(1), conn.out.send(bye(r))).await;
    }
}

#[async_trait]
impl Module for DisplayModule {
    fn id(&self) -> &'static str {
        "display"
    }

    async fn probe(&self, host: &Host) -> Vec<Capability> {
        let cap = Capability::available(CAPABILITY, 1, &["start", "stop", "list"]);
        #[cfg(unix)]
        let bus = host.session_bus.clone();
        #[cfg(not(unix))]
        let bus: Option<zbus::Connection> = None; // desktop_problem() already says Windows isn't supported
        let problem = if let Some(p) = desktop_problem(&host.facts.desktop.kind, &host.facts.desktop.server) {
            Some(p.to_string())
        } else {
            match &bus {
                None => Some("Extra Display needs a desktop session.".to_string()),
                Some(b) => mutter::available(b).await.err(),
            }
        };
        let enc = if problem.is_none() { Some(encoder::detect().await) } else { None };
        let mon_problem = match (monitors_problem(&host.facts.desktop.kind), &bus) {
            (Some(p), _) => Some(p.to_string()),
            (None, None) => Some("Monitor info needs a desktop session.".to_string()),
            (None, Some(b)) => match layout::DisplayConfig::new(b).await {
                Ok(dc) => dc.state().await.err().map(|e| format!("GNOME didn't list the monitors: {e}")),
                Err(e) => Some(format!("GNOME's display settings aren't reachable: {e}")),
            },
        };
        let can_change = match (&mon_problem, &bus) {
            (None, Some(b)) => match layout::DisplayConfig::new(b).await {
                Ok(dc) => dc.can_change().await,
                Err(_) => false,
            },
            _ => false,
        };
        let ddc = if cfg!(unix) && host.facts.os == "linux" {
            match brightness::detect().await {
                Ok(m) if m.is_empty() => {
                    Err("None of the monitors answer brightness requests over their cable (DDC/CI). \
                    Some monitors have it switched off in their own menu."
                        .to_string())
                }
                Ok(m) => Ok(m),
                Err(e) => Err(format!("Brightness needs ddcutil: {e}")),
            }
        } else {
            Err("Monitor brightness isn't built for this PC yet.".to_string())
        };
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        s.ddc = Some(ddc.clone());
        s.bus = bus;
        s.problem = problem.clone();
        s.monitors_problem = mon_problem.clone();
        s.encoder = enc.clone();
        drop(s);
        let mon = Capability::available(
            MONITORS,
            1,
            &["monitors", "arrange", "keep", "revert", "profiles", "save_profile", "apply_profile", "delete_profile"],
        );
        let mon = match mon_problem {
            Some(p) => mon.with_status(CapStatus::Unsupported, p),
            None if !can_change => {
                mon.with_status(CapStatus::Degraded, "GNOME lets GlassDeck read the monitors but not rearrange them.")
            }
            None => mon,
        };
        let bri = Capability::available(BRIGHTNESS, 1, &["brightness", "set_brightness"]);
        let bri = match ddc {
            Ok(_) => bri,
            Err(why) => bri.with_status(CapStatus::Unsupported, why),
        };
        vec![
            mon,
            bri,
            match (problem, enc) {
                (Some(p), _) => cap.with_status(CapStatus::Unsupported, p),
                (None, Some(Err(why))) => cap.with_status(CapStatus::Unsupported, why),
                (None, Some(Ok(k))) if !k.hardware() => {
                    cap.with_status(CapStatus::Degraded, "No hardware video encoder: Extra Display uses the CPU.")
                }
                _ => cap,
            },
        ]
    }

    fn methods(&self) -> &'static [MethodSpec] {
        METHODS
    }

    async fn call(&self, ctx: &CallCtx, method: &str, params: Value) -> Result<Value, RpcError> {
        match method {
            "start" => self.start(ctx, &params).await,
            "monitors" => self.monitors().await,
            "brightness" => self.brightness().await,
            "set_brightness" => {
                let conn = params["connector"].as_str().unwrap_or_default().to_string();
                let pct = params["percent"]
                    .as_u64()
                    .filter(|v| *v <= 100)
                    .ok_or_else(|| RpcError::invalid_params("/percent", "0 to 100."))?;
                let bus = self.ddc_bus(&conn)?;
                let (_, max) = brightness::get(bus).await.map_err(RpcError::backend)?;
                let value = ((pct as u32 * max) + 50) / 100;
                brightness::set(bus, value).await.map_err(RpcError::backend)?;
                self.brightness().await
            }
            "arrange" => self.arrange(ctx, &params).await,
            "profiles" => self.list_profiles().await,
            "save_profile" => self.save_profile(&params).await,
            "apply_profile" => self.apply_profile(ctx, &params).await,
            "delete_profile" => self.delete_profile(&params).await,
            "keep" => self.settle(ctx, true).await,
            "revert" => self.settle(ctx, false).await,
            "stop" => {
                let id = params["id"].as_str().unwrap_or_default();
                let d = self.displays.lock().unwrap_or_else(|e| e.into_inner());
                match d.get(id).filter(|e| e.device == ctx.device.0) {
                    Some(e) => {
                        e.stop.cancel();
                        Ok(json!({}))
                    }
                    None => Err(RpcError::not_found("No such display.")),
                }
            }
            "list" => {
                let d = self.displays.lock().unwrap_or_else(|e| e.into_inner());
                let list: Vec<Value> = d
                    .iter()
                    .filter(|(_, e)| e.device == ctx.device.0)
                    .map(|(id, e)| {
                        json!({ "id": id, "width": e.width, "height": e.height, "since": e.since,
                                "connected": e.connected.load(Ordering::SeqCst) })
                    })
                    .collect();
                Ok(json!({ "displays": list }))
            }
            _ => Err(RpcError::method_not_found()),
        }
    }

    async fn release(&self, reason: ReleaseReason) {
        for e in self.displays.lock().unwrap_or_else(|e| e.into_inner()).values() {
            e.stop.cancel();
        }
        if matches!(reason, ReleaseReason::Shutdown) {
            self.trials.stop().await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The layout must not change before the first frame is out: doing it
    /// while the encoder connects ended every stream after 0.7 s (#80).
    #[tokio::test]
    async fn placement_waits_for_the_first_frame() {
        use std::sync::atomic::AtomicBool;
        let (live, ended) = (CancellationToken::new(), CancellationToken::new());
        let placed = Arc::new(AtomicBool::new(false));
        let p = placed.clone();
        let task = tokio::spawn(when_live(live.clone(), ended.clone(), async move { p.store(true, Ordering::SeqCst) }));
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(!placed.load(Ordering::SeqCst), "placed before any frame was sent");
        live.cancel();
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(!placed.load(Ordering::SeqCst), "placed right on the first frame, without settling");
        assert!(task.await.expect("placement task"));
        assert!(placed.load(Ordering::SeqCst));
        // a display that ends before its first frame never touches the layout
        let (live, ended) = (CancellationToken::new(), CancellationToken::new());
        let task = tokio::spawn(when_live(live, ended.clone(), async { panic!("placed after the end") }));
        ended.cancel();
        assert!(!task.await.expect("placement task"));
    }

    /// Several signals from one change restart the capture once; the next
    /// change restarts it again.
    #[tokio::test(start_paused = true)]
    async fn each_layout_change_restarts_the_capture_once() {
        let (tx, rx) = futures::channel::mpsc::unbounded::<()>();
        let (moved, ended) = (Arc::new(Notify::new()), CancellationToken::new());
        let task = tokio::spawn(tell_moves(rx, moved.clone(), ended.clone()));
        let waits = |d| tokio::time::timeout(Duration::from_millis(d), moved.notified());
        assert!(waits(5_000).await.is_err(), "restarted without a change");
        for _ in 0..2 {
            for _ in 0..3 {
                tx.unbounded_send(()).expect("signal");
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            assert!(waits(1_000).await.is_ok(), "a change was missed");
            assert!(waits(5_000).await.is_err(), "one change restarted it twice");
        }
        ended.cancel();
        task.await.expect("ends with the display");
    }

    #[test]
    fn every_desktop_gets_an_honest_reason() {
        assert_eq!(desktop_problem("gnome", "wayland"), None);
        for (kind, server, says) in [
            ("gnome", "x11", "GNOME on Xorg"),
            ("kde", "wayland", "KDE Plasma"),
            ("kde", "x11", "KDE Plasma"),
            ("sway", "wayland", "Sway"),
            ("other", "x11", "X11"),
            ("other", "wayland", "this desktop"),
            ("windows", "windows", "virtual display driver"),
            ("none", "none", "desktop session"),
            ("hyprland", "wayland", "this desktop"),
        ] {
            let p = desktop_problem(kind, server).unwrap_or_default();
            assert!(p.contains(says), "{kind}/{server}: {p}");
        }
    }

    #[test]
    fn monitors_work_on_gnome_only_for_now() {
        assert_eq!(monitors_problem("gnome"), None);
        for k in ["kde", "sway", "windows", "none", "other"] {
            assert!(monitors_problem(k).is_some(), "{k}");
        }
    }

    #[test]
    fn a_silent_deck_lets_go_then_ends() {
        let s = Duration::from_secs;
        assert_eq!(liveness(s(0)), Liveness::Fine);
        assert_eq!(liveness(s(4)), Liveness::Fine); // two missed stats are fine
        assert_eq!(liveness(s(5)), Liveness::Release);
        assert_eq!(liveness(s(9)), Liveness::Release);
        assert_eq!(liveness(s(10)), Liveness::Gone);
        assert!(RELEASE_AFTER < GONE_AFTER && GONE_AFTER < Duration::from_secs(15)); // beats the session idle timeout
    }
}
