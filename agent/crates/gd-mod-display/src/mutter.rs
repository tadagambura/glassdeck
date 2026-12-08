//! Mutter's private RemoteDesktop + ScreenCast D-Bus APIs (spike X1): a
//! virtual monitor with input, and no dialog. Mutter removes everything if
//! our D-Bus connection goes away.

use std::collections::HashMap;
use std::process::Stdio;
use std::time::Duration;

use futures::StreamExt;
use tokio::process::{Child, Command};
use zbus::Variant as Value;
use zbus::{Connection, OwnedObjectPath, Proxy};

const RD: &str = "org.gnome.Mutter.RemoteDesktop";
const SC: &str = "org.gnome.Mutter.ScreenCast";

/// Whether this desktop has the APIs (GNOME on Wayland, ScreenCast ≥ 4).
pub async fn available(bus: &Connection) -> Result<(), String> {
    let sc = Proxy::new(bus, SC, "/org/gnome/Mutter/ScreenCast", SC).await.map_err(|e| e.to_string())?;
    let v: i32 = sc.get_property("Version").await.map_err(|_| "Extra Display needs GNOME on Wayland.".to_string())?;
    if v < 4 {
        return Err(format!("Extra Display needs a newer GNOME (screen cast API {v}, need 4)."));
    }
    Proxy::new(bus, RD, "/org/gnome/Mutter/RemoteDesktop", RD).await.map_err(|e| e.to_string())?;
    Ok(())
}

pub struct VirtualMonitor {
    rd: Proxy<'static>,
    stream: String,
    pub node: u32,
}

impl VirtualMonitor {
    /// Starts a remote-desktop session with one virtual-monitor stream. The
    /// monitor appears when a PipeWire consumer negotiates its size.
    pub async fn start(bus: &Connection) -> zbus::Result<Self> {
        let rd_root = Proxy::new(bus, RD, "/org/gnome/Mutter/RemoteDesktop", RD).await?;
        let rd_path: OwnedObjectPath = rd_root.call("CreateSession", &()).await?;
        let rd = Proxy::new_owned(bus.clone(), RD, rd_path, format!("{RD}.Session")).await?;
        let session_id: String = rd.get_property("SessionId").await?;

        let sc_root = Proxy::new(bus, SC, "/org/gnome/Mutter/ScreenCast", SC).await?;
        let mut props: HashMap<&str, Value> = HashMap::new();
        props.insert("remote-desktop-session-id", Value::from(session_id.as_str()));
        let sc_path: OwnedObjectPath = sc_root.call("CreateSession", &(props,)).await?;
        let sc = Proxy::new_owned(bus.clone(), SC, sc_path, format!("{SC}.Session")).await?;

        let mut rec: HashMap<&str, Value> = HashMap::new();
        rec.insert("cursor-mode", Value::from(1u32)); // embedded in the video
        let stream_path: OwnedObjectPath = sc.call("RecordVirtual", &(rec,)).await?;
        let stream = Proxy::new_owned(bus.clone(), SC, stream_path.clone(), format!("{SC}.Stream")).await?;
        let mut added = stream.receive_signal("PipeWireStreamAdded").await?;

        let _: () = rd.call("Start", &()).await?;
        let node = match tokio::time::timeout(Duration::from_secs(5), added.next()).await {
            Ok(Some(msg)) => msg.body().deserialize::<(u32,)>()?.0,
            _ => {
                let _: Result<(), _> = rd.call("Stop", &()).await;
                return Err(zbus::Error::Failure("GNOME didn't start the virtual monitor's stream.".into()));
            }
        };
        Ok(Self { rd, stream: stream_path.as_str().to_string(), node })
    }

    pub async fn stop(&self) {
        let _: Result<(), _> = self.rd.call("Stop", &()).await;
    }

    pub async fn pointer(&self, x: f64, y: f64) {
        let r: Result<(), _> = self.rd.call("NotifyPointerMotionAbsolute", &(self.stream.as_str(), x, y)).await;
        if let Err(e) = r {
            tracing::debug!(error = %e, "pointer motion refused");
        }
    }

    /// Moves the real pointer by `dx, dy` logical pixels, like a mouse: it
    /// runs on across every screen GNOME has, not only the virtual one.
    pub async fn pointer_relative(&self, dx: f64, dy: f64) {
        let r: Result<(), _> = self.rd.call("NotifyPointerMotionRelative", &(dx, dy)).await;
        if let Err(e) = r {
            tracing::debug!(error = %e, "relative pointer motion refused");
        }
    }

    /// `button` is an evdev code (BTN_LEFT = 0x110).
    pub async fn button(&self, button: i32, down: bool) {
        let _: Result<(), _> = self.rd.call("NotifyPointerButton", &(button, down)).await;
    }

    pub async fn axis(&self, dx: f64, dy: f64) {
        // flags 1 = finish (a discrete gesture, not kinetic)
        let _: Result<(), _> = self.rd.call("NotifyPointerAxis", &(dx, dy, 1u32)).await;
    }

    pub async fn key(&self, keycode: u32, down: bool) {
        let _: Result<(), _> = self.rd.call("NotifyKeyboardKeycode", &(keycode, down)).await;
    }

    pub async fn touch_down(&self, slot: u32, x: f64, y: f64) {
        let _: Result<(), _> = self.rd.call("NotifyTouchDown", &(self.stream.as_str(), slot, x, y)).await;
    }

    pub async fn touch_motion(&self, slot: u32, x: f64, y: f64) {
        let _: Result<(), _> = self.rd.call("NotifyTouchMotion", &(self.stream.as_str(), slot, x, y)).await;
    }

    pub async fn touch_up(&self, slot: u32) {
        let _: Result<(), _> = self.rd.call("NotifyTouchUp", &(slot,)).await;
    }
}

/// Makes the PC's pointer part of a virtual monitor's picture while it's there.
///
/// On real monitors the graphics card draws the pointer, and Mutter (50.1) then
/// draws it nowhere else and paints nothing when it moves: on a virtual monitor
/// it only showed up when something else there changed. A monitor capture with
/// the pointer embedded makes Mutter draw the pointer itself for as long as it
/// is on the captured monitor. Nobody looks at this capture.
pub struct PointerFollower {
    session: Proxy<'static>,
    _readers: Vec<Child>,
}

impl PointerFollower {
    pub async fn start(bus: &Connection, connectors: &[String]) -> zbus::Result<Self> {
        let root = Proxy::new(bus, SC, "/org/gnome/Mutter/ScreenCast", SC).await?;
        let path: OwnedObjectPath = root.call("CreateSession", &(HashMap::<&str, Value>::new(),)).await?;
        let session = Proxy::new_owned(bus.clone(), SC, path, format!("{SC}.Session")).await?;
        let mut me = Self { session, _readers: Vec::new() };
        match me.read(bus, connectors).await {
            Ok(()) => Ok(me),
            Err(e) => {
                me.stop().await;
                Err(e)
            }
        }
    }

    async fn read(&mut self, bus: &Connection, connectors: &[String]) -> zbus::Result<()> {
        let mut added = Vec::new();
        for c in connectors {
            let props = HashMap::from([("cursor-mode", Value::from(1u32))]);
            let path: OwnedObjectPath = self.session.call("RecordMonitor", &(c.as_str(), props)).await?;
            let stream = Proxy::new_owned(bus.clone(), SC, path, format!("{SC}.Stream")).await?;
            added.push(stream.receive_signal("PipeWireStreamAdded").await?);
        }
        let _: () = self.session.call("Start", &()).await?;
        for mut a in added {
            let Ok(Some(msg)) = tokio::time::timeout(Duration::from_secs(5), a.next()).await else {
                return Err(zbus::Error::Failure("GNOME didn't start the capture.".into()));
            };
            let node = msg.body().deserialize::<(u32,)>()?.0;
            let reader = Command::new("gst-launch-1.0")
                .args(follower_args(node))
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .kill_on_drop(true)
                .spawn()
                .map_err(|e| zbus::Error::Failure(e.to_string()))?;
            self._readers.push(reader);
        }
        Ok(())
    }

    pub async fn stop(self) {
        let _: Result<(), _> = self.session.call("Stop", &()).await;
    }
}

/// It only has to be connected: one picture a second at most, thrown away.
fn follower_args(node: u32) -> Vec<String> {
    let path = format!("path={node}");
    ["-q", "pipewiresrc", &path, "!", "video/x-raw,max-framerate=1/1", "!", "fakesink", "sync=false"]
        .map(String::from)
        .to_vec()
}
