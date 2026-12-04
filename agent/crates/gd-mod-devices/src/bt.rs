//! Bluetooth through BlueZ on the system bus: what's known and connected,
//! and connecting or disconnecting a paired device. Pairing is out of scope:
//! that's done once, on the PC, by its owner.
//!
//! A radio with no antennas (the i7's onboard one) still says it's powered;
//! the deck shows weak signal from the RSSI BlueZ reports, and nothing from
//! a device that hasn't been heard.

use std::collections::HashMap;

use serde_json::{Value, json};
use zbus::OwnedObjectPath;
use zbus::OwnedVariant;

#[derive(Debug, Clone, PartialEq)]
pub struct Adapter {
    pub id: String,
    pub name: String,
    pub powered: bool,
    pub discovering: bool,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Device {
    /// BlueZ's object path, e.g. /org/bluez/hci0/dev_AA_BB_…
    pub id: String,
    pub adapter: String,
    pub name: Option<String>,
    pub icon: Option<String>,
    pub paired: bool,
    pub connected: bool,
    pub trusted: bool,
    pub rssi: Option<i16>,
    pub battery_pct: Option<u8>,
}

impl Adapter {
    pub fn to_json(&self) -> Value {
        json!({ "id": self.id, "name": self.name, "powered": self.powered, "discovering": self.discovering })
    }
}

impl Device {
    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id, "adapter": self.adapter, "name": self.name, "icon": self.icon,
            "paired": self.paired, "connected": self.connected, "trusted": self.trusted,
            "rssi": self.rssi, "signal": signal(self.rssi), "battery_pct": self.battery_pct,
        })
    }
}

/// A plain-words signal from RSSI (dBm). None when the device wasn't heard.
pub fn signal(rssi: Option<i16>) -> Option<&'static str> {
    Some(match rssi? {
        r if r >= -60 => "good",
        r if r >= -75 => "fair",
        _ => "weak",
    })
}

/// What the module needs from BlueZ. The real one talks D-Bus; tests use a fake.
#[gd_core::async_trait]
pub trait Bluez: Send + Sync {
    async fn list(&self) -> Result<(Vec<Adapter>, Vec<Device>), String>;
    async fn connect(&self, id: &str) -> Result<(), String>;
    async fn disconnect(&self, id: &str) -> Result<(), String>;
}

type Props = HashMap<String, OwnedVariant>;
type Objects = HashMap<OwnedObjectPath, HashMap<String, Props>>;

fn b(p: &Props, k: &str) -> bool {
    p.get(k).and_then(|v| bool::try_from(v).ok()).unwrap_or(false)
}
fn s(p: &Props, k: &str) -> Option<String> {
    p.get(k).and_then(|v| <&str>::try_from(v).ok()).map(str::to_string)
}

pub struct SystemBluez(pub zbus::Connection);

impl SystemBluez {
    async fn device_call(&self, id: &str, method: &str) -> Result<(), String> {
        if !id.starts_with("/org/bluez/") {
            return Err("Not a Bluetooth device id.".into());
        }
        self.0.call_method(Some("org.bluez"), id, Some("org.bluez.Device1"), method, &()).await.map(|_| ()).map_err(
            |e| match e {
                zbus::Error::MethodError(_, Some(m), _) => m,
                e => e.to_string(),
            },
        )
    }
}

#[gd_core::async_trait]
impl Bluez for SystemBluez {
    async fn list(&self) -> Result<(Vec<Adapter>, Vec<Device>), String> {
        let reply = self
            .0
            .call_method(Some("org.bluez"), "/", Some("org.freedesktop.DBus.ObjectManager"), "GetManagedObjects", &())
            .await
            .map_err(|e| e.to_string())?;
        let objs: Objects = reply.body().deserialize().map_err(|e| e.to_string())?;
        let mut adapters = Vec::new();
        let mut devices = Vec::new();
        for (path, ifs) in &objs {
            if let Some(a) = ifs.get("org.bluez.Adapter1") {
                adapters.push(Adapter {
                    id: path.to_string(),
                    name: s(a, "Alias").or_else(|| s(a, "Name")).unwrap_or_default(),
                    powered: b(a, "Powered"),
                    discovering: b(a, "Discovering"),
                });
            }
            if let Some(d) = ifs.get("org.bluez.Device1") {
                devices.push(Device {
                    id: path.to_string(),
                    // a device lives under its adapter: /org/bluez/hci0/dev_…
                    adapter: path.rsplit_once('/').map(|(a, _)| a.to_string()).unwrap_or_default(),
                    name: s(d, "Alias").or_else(|| s(d, "Name")),
                    icon: s(d, "Icon"),
                    paired: b(d, "Paired"),
                    connected: b(d, "Connected"),
                    trusted: b(d, "Trusted"),
                    rssi: d.get("RSSI").and_then(|v| i16::try_from(v).ok()),
                    battery_pct: ifs
                        .get("org.bluez.Battery1")
                        .and_then(|p| p.get("Percentage"))
                        .and_then(|v| u8::try_from(v).ok()),
                });
            }
        }
        adapters.sort_by(|a, b| a.id.cmp(&b.id));
        devices
            .sort_by(|a, b| (!a.connected, !a.paired, &a.name, &a.id).cmp(&(!b.connected, !b.paired, &b.name, &b.id)));
        Ok((adapters, devices))
    }

    async fn connect(&self, id: &str) -> Result<(), String> {
        self.device_call(id, "Connect").await
    }

    async fn disconnect(&self, id: &str) -> Result<(), String> {
        self.device_call(id, "Disconnect").await
    }
}
