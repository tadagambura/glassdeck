//! Device & Peripheral Studio (brief 5.9), the agent side. An optional module:
//! glassdeckd registers it, and config can switch it off (`modules.devices`).
//!
//! - `devices.usb` (Read, scope `monitor.read`): what's plugged in, from
//!   `/sys/bus/usb/devices`. Root hubs are left out. Each device says what it
//!   is from its interfaces: keyboard and mouse from the HID boot protocol,
//!   controller from the Xbox interface class, plus audio, storage, camera,
//!   bluetooth (a radio), hub, and hid for anything else HID.
//!
//! Bluetooth and batteries come in later parts.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gd_core::{CallCtx, CapStatus, Capability, Host, MethodSpec, Module, Risk, RpcError, async_trait};
use serde_json::{Value, json};

pub const SCHEMAS: &str = include_str!("../../../../protocol/v1/devices.schema.json");

pub fn schema_id(name: &str) -> String {
    format!("urn:glassdeck:v1:devices:{name}")
}

pub fn module() -> Arc<dyn Module> {
    Arc::new(DevicesModule::new("/sys/bus/usb/devices"))
}

static METHODS: [MethodSpec; 1] = [MethodSpec {
    name: "usb",
    scope: "monitor.read",
    risk: Risk::Read,
    params_schema: "urn:glassdeck:v1:devices:UsbParams",
    result_schema: "urn:glassdeck:v1:devices:UsbResult",
}];

pub struct DevicesModule {
    usb_root: PathBuf,
}

impl DevicesModule {
    pub fn new(usb_root: impl Into<PathBuf>) -> Self {
        Self { usb_root: usb_root.into() }
    }
}

fn read(dir: &Path, name: &str) -> Option<String> {
    std::fs::read_to_string(dir.join(name)).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

fn hex(dir: &Path, name: &str) -> Option<u8> {
    read(dir, name).and_then(|s| u8::from_str_radix(&s, 16).ok())
}

/// What a device is, from its interfaces' (class, subclass, protocol).
pub fn kinds(ifaces: &[(u8, u8, u8)]) -> Vec<&'static str> {
    let mut k: Vec<&'static str> = Vec::new();
    for &(class, sub, proto) in ifaces {
        let kind = match (class, sub, proto) {
            (0x03, 0x01, 0x01) => "keyboard",
            (0x03, 0x01, 0x02) => "mouse",
            (0x03, _, _) => "hid",
            (0xff, 0x5d | 0x47, _) => "controller", // Xbox 360 / One
            (0x01, _, _) => "audio",
            (0x08, _, _) => "storage",
            (0x0e, _, _) => "camera",
            (0xe0, 0x01, 0x01) => "bluetooth",
            (0x09, _, _) => "hub",
            _ => continue,
        };
        if !k.contains(&kind) {
            k.push(kind);
        }
    }
    // "hid" only when nothing more specific was found
    if k.len() > 1 {
        k.retain(|x| *x != "hid");
    }
    k
}

/// Every USB device under `root` (a /sys/bus/usb/devices), sorted by port.
pub fn usb_devices(root: &Path) -> Vec<Value> {
    let Ok(entries) = std::fs::read_dir(root) else { return Vec::new() };
    let mut names: Vec<String> = entries.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    let mut out = Vec::new();
    for name in &names {
        // devices are "1-9.3"; interfaces have a ':'; root hubs are "usbN"
        if name.contains(':') || name.starts_with("usb") {
            continue;
        }
        let d = root.join(name);
        let (Some(vendor), Some(product_id)) = (read(&d, "idVendor"), read(&d, "idProduct")) else { continue };
        let ifaces: Vec<(u8, u8, u8)> = names
            .iter()
            .filter(|n| n.strip_prefix(name.as_str()).is_some_and(|r| r.starts_with(':')))
            .filter_map(|n| {
                let i = root.join(n);
                Some((hex(&i, "bInterfaceClass")?, hex(&i, "bInterfaceSubClass")?, hex(&i, "bInterfaceProtocol")?))
            })
            .collect();
        out.push(json!({
            "id": name,
            "vendor_id": vendor,
            "product_id": product_id,
            "manufacturer": read(&d, "manufacturer"),
            "product": read(&d, "product"),
            "speed_mbps": read(&d, "speed").and_then(|s| s.parse::<f64>().ok()),
            "kinds": kinds(&ifaces),
        }));
    }
    out
}

#[async_trait]
impl Module for DevicesModule {
    fn id(&self) -> &'static str {
        "devices"
    }

    async fn probe(&self, _host: &Host) -> Vec<Capability> {
        let usb = Capability::available("devices.usb", 1, &["usb"]);
        vec![if self.usb_root.is_dir() {
            usb
        } else {
            usb.with_status(CapStatus::Unsupported, "This PC has no USB devices listed in /sys.")
        }]
    }

    fn methods(&self) -> &'static [MethodSpec] {
        &METHODS
    }

    async fn call(&self, _ctx: &CallCtx, method: &str, _params: Value) -> Result<Value, RpcError> {
        match method {
            "usb" => Ok(json!({ "devices": usb_devices(&self.usb_root) })),
            _ => Err(RpcError::method_not_found()),
        }
    }
}
