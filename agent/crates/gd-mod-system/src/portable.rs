//! The system module where there is no procfs (Windows): the same methods,
//! topic and JSON shapes, read through the `sysinfo` crate. It builds on every
//! platform, so the Linux tests check its output against the schema too.

use std::sync::Arc;
use std::time::{Duration, Instant};

use futures::stream::{BoxStream, StreamExt};
use gd_core::{CallCtx, CapStatus, Capability, Host, MethodSpec, Module, RpcError, TopicSpec, async_trait};
use serde_json::{Value, json};
use sysinfo::{Components, Disks, Networks, System};
use tokio::sync::Mutex;

use crate::parse::round1;
use crate::winwmi;

/// Thermal zones and GPUs from WMI (Windows); none elsewhere.
fn wmi_latest() -> (Vec<winwmi::Zone>, Vec<winwmi::Gpu>) {
    #[cfg(windows)]
    return winwmi::latest();
    #[cfg(not(windows))]
    (vec![], vec![])
}

/// As `wmi_latest`, but the first time waits (a few seconds at most) for
/// WMI's first answers, so the capabilities are right from the start.
async fn wmi_ready() -> (Vec<winwmi::Zone>, Vec<winwmi::Gpu>) {
    #[cfg(windows)]
    return winwmi::wait_ready(Duration::from_secs(8)).await;
    #[cfg(not(windows))]
    (vec![], vec![])
}

/// Readings that need the previous sample (rates).
struct Probe {
    sys: System,
    disks: Disks,
    nets: Networks,
    comps: Components,
    at: Instant,
}

impl Probe {
    fn new() -> Self {
        let mut sys = System::new();
        sys.refresh_cpu_all();
        sys.refresh_memory();
        Self {
            sys,
            disks: Disks::new_with_refreshed_list(),
            nets: Networks::new_with_refreshed_list(),
            comps: Components::new_with_refreshed_list(),
            at: Instant::now(),
        }
    }

    /// One TelemetryEvent. Rates are over the time since the last call.
    fn sample(&mut self) -> Value {
        let secs = self.at.elapsed().as_secs_f64().max(0.001);
        self.at = Instant::now();
        self.sys.refresh_cpu_all();
        self.sys.refresh_memory();
        self.disks.refresh(true);
        self.nets.refresh(true);
        self.comps.refresh(true);

        let cpus = self.sys.cpus();
        let per_core: Vec<f64> = cpus.iter().map(|c| round1(f64::from(c.cpu_usage()))).collect();
        let freq = cpus.first().map(|c| c.frequency() as f64).filter(|f| *f > 0.0);
        let load = System::load_average();
        let load_avg: Vec<f64> =
            if cfg!(windows) { vec![] } else { vec![round1(load.one), round1(load.five), round1(load.fifteen)] };

        let (zones, gpus) = wmi_latest();
        let mut temps: Vec<Value> = self
            .comps
            .iter()
            .filter_map(|c| {
                let t = c.temperature()?;
                t.is_finite().then(|| {
                    json!({"id": format!("sysinfo:{}", c.label()), "chip": "sysinfo", "label": c.label(), "value_c": round1(f64::from(t))})
                })
            })
            .collect();
        temps
            .extend(zones.iter().map(|(id, label, c)| json!({"id": id, "chip": "acpi", "label": label, "value_c": c})));
        let cpu_temp = self
            .comps
            .iter()
            .find(|c| {
                let l = c.label().to_ascii_lowercase();
                l.contains("cpu") || l.contains("package") || l.contains("tctl")
            })
            .and_then(|c| c.temperature())
            .map(|t| round1(f64::from(t)))
            .or_else(|| winwmi::cpu_zone(&zones));
        let gpus: Vec<Value> = gpus
            .into_iter()
            .map(|g| {
                json!({
                    "name": g.name,
                    "util_pct": g.util_pct,
                    "temp_c": null,
                    "fan_pct": null,
                    "power_w": null,
                    "mem_used_bytes": g.mem_used_bytes,
                    "mem_total_bytes": null,
                })
            })
            .collect();

        let disks: Vec<Value> = self
            .disks
            .iter()
            .map(|d| {
                let u = d.usage();
                json!({
                    "name": d.name().to_string_lossy(),
                    "mount": d.mount_point().to_string_lossy(),
                    "total_bytes": d.total_space(),
                    "free_bytes": d.available_space(),
                    "read_bps": round1(u.read_bytes as f64 / secs),
                    "write_bps": round1(u.written_bytes as f64 / secs),
                    "temp_c": null,
                })
            })
            .collect();

        let net: Vec<Value> = self
            .nets
            .iter()
            .filter(|(name, _)| !is_loopback(name))
            .map(|(name, n)| {
                json!({
                    "iface": name,
                    "kind": net_kind(name),
                    "up": n.total_received() + n.total_transmitted() > 0,
                    "rx_bps": round1(n.received() as f64 / secs),
                    "tx_bps": round1(n.transmitted() as f64 / secs),
                })
            })
            .collect();

        json!({
            "cpu": {
                "util_pct": round1(f64::from(self.sys.global_cpu_usage())),
                "per_core_pct": per_core,
                "temp_c": cpu_temp,
                "freq_mhz": freq,
                "load_avg": load_avg,
            },
            "gpus": gpus,
            "memory": {
                "used_bytes": self.sys.used_memory(),
                "total_bytes": self.sys.total_memory(),
                "swap_used_bytes": self.sys.used_swap(),
                "swap_total_bytes": self.sys.total_swap(),
            },
            "disks": disks,
            "net": net,
            "temps": temps,
            "fans": [],
            "uptime_s": System::uptime(),
        })
    }
}

fn is_loopback(name: &str) -> bool {
    let l = name.to_ascii_lowercase();
    l == "lo" || l.contains("loopback")
}

fn net_kind(name: &str) -> &'static str {
    let l = name.to_ascii_lowercase();
    if l.contains("wi-fi") || l.contains("wifi") || l.contains("wlan") || l.starts_with("wl") || l.contains("wireless")
    {
        "wifi"
    } else if l.contains("ethernet") || l.starts_with("en") || l.starts_with("eth") {
        "ethernet"
    } else if l.contains("tailscale")
        || l.contains("vethernet")
        || l.contains("virtual")
        || l.starts_with("veth")
        || l.starts_with("docker")
        || l.starts_with("br-")
    {
        "virtual"
    } else {
        "other"
    }
}

/// The system module on hosts without procfs.
pub struct PortableSystem {
    probe: Arc<Mutex<Probe>>,
}

impl Default for PortableSystem {
    fn default() -> Self {
        Self { probe: Arc::new(Mutex::new(Probe::new())) }
    }
}

impl PortableSystem {
    async fn info(&self) -> Result<Value, RpcError> {
        let (_, gpus) = wmi_ready().await;
        let p = self.probe.lock().await;
        let cpus = p.sys.cpus();
        let model = cpus.first().map(|c| c.brand().trim().to_string()).unwrap_or_default();
        let threads = cpus.len();
        let cores = System::physical_core_count().unwrap_or(threads);
        let boot = time::OffsetDateTime::from_unix_timestamp(System::boot_time() as i64)
            .map_err(|e| RpcError::backend(format!("Bad boot time: {e}")))?
            .format(&time::format_description::well_known::Rfc3339)
            .map_err(|e| RpcError::backend(format!("Can't format the boot time: {e}")))?;
        let os = System::name().unwrap_or_else(|| std::env::consts::OS.to_string());
        Ok(json!({
            "hostname": System::host_name().filter(|h| !h.is_empty()).unwrap_or_else(|| std::env::consts::OS.to_string()),
            "os": { "name": os, "version": System::os_version().unwrap_or_default(), "kernel": System::kernel_version().unwrap_or_default() },
            "desktop": null,
            "cpu": { "model": model, "cores": cores, "threads": threads },
            "gpus": gpus.iter().map(|g| json!({"name": g.name, "vendor": g.vendor, "driver": g.driver})).collect::<Vec<_>>(),
            "memory_total_bytes": p.sys.total_memory(),
            "boot_time": boot,
        }))
    }
}

#[async_trait]
impl Module for PortableSystem {
    fn id(&self) -> &'static str {
        "system"
    }

    async fn probe(&self, _host: &Host) -> Vec<Capability> {
        let (zones, gpus) = wmi_ready().await;
        let p = self.probe.lock().await;
        let sensors = if !zones.is_empty() || p.comps.iter().any(|c| c.temperature().is_some()) {
            Capability::available("system.sensors", 1, &[])
        } else {
            Capability::available("system.sensors", 1, &[])
                .with_status(CapStatus::Degraded, "This PC doesn't share its temperature sensors with GlassDeck.")
        };
        vec![
            Capability::available("system.telemetry", 1, &["info", "telemetry"]),
            sensors,
            if gpus.iter().any(|g| g.util_pct.is_some()) {
                Capability::available("system.gpu", 1, &[])
            } else if gpus.is_empty() {
                Capability::available("system.gpu", 1, &[]).with_status(
                    CapStatus::Degraded,
                    "Windows didn't list a graphics card, so GPU readings are left out.",
                )
            } else if gpus.len() > 1 {
                Capability::available("system.gpu", 1, &[]).with_status(
                    CapStatus::Degraded,
                    "This PC has more than one graphics card and Windows doesn't say which reading is which, so GPU use is left out.",
                )
            } else {
                Capability::available("system.gpu", 1, &[]).with_status(
                    CapStatus::Degraded,
                    "Windows doesn't share this graphics card's use, so it's left out.",
                )
            },
        ]
    }

    fn methods(&self) -> &'static [MethodSpec] {
        crate::METHODS
    }

    fn topics(&self) -> &'static [TopicSpec] {
        crate::TOPICS
    }

    async fn call(&self, _ctx: &CallCtx, method: &str, _params: Value) -> Result<Value, RpcError> {
        match method {
            "info" => self.info().await,
            _ => Err(RpcError::method_not_found()),
        }
    }

    async fn subscribe(
        &self,
        _ctx: &CallCtx,
        topic: &str,
        params: Value,
    ) -> Result<BoxStream<'static, Value>, RpcError> {
        if topic != "telemetry" {
            return Err(RpcError::method_not_found());
        }
        let every = params.get("interval_ms").and_then(Value::as_u64).unwrap_or(1000).clamp(1000, 60_000);
        // each subscriber has its own probe, so rates are over its own interval
        let probe = Probe::new();
        Ok(futures::stream::unfold((probe, true), move |(mut p, first)| async move {
            // the first reading waits a moment so CPU use has something to compare with
            tokio::time::sleep(if first { Duration::from_millis(250) } else { Duration::from_millis(every) }).await;
            let v = p.sample();
            Some((v, (p, false)))
        })
        .boxed())
    }
}
