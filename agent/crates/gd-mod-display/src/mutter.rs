//! Mutter's private RemoteDesktop + ScreenCast D-Bus APIs (spike X1): a
//! virtual monitor with input, and no dialog. Mutter removes everything if
//! our D-Bus connection goes away.

use std::collections::HashMap;
use std::time::Duration;

use futures::StreamExt;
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
