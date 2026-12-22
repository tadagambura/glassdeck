//! GlassDeck `system` module: host facts and live telemetry on Linux, read from
//! procfs, sysfs (hwmon), `df`, and NVML (or `nvidia-smi -q -x` without it).
//!
//! Schemas: `protocol/v1/system.schema.json` (written by `protocol/v1/gen_modules.py`).

mod nvml;
pub mod parse;
pub mod portable;
mod winwmi;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures::stream::{BoxStream, StreamExt};
use gd_core::{CallCtx, CapStatus, Capability, Host, MethodSpec, Module, Risk, RpcError, TopicSpec, async_trait};
use serde_json::{Value, json};

use parse::round1;

/// This module's schema bundle, for `SchemaStore::add_bundle`.
pub const SCHEMAS: &str = include_str!("../../../../protocol/v1/system.schema.json");

/// The module as glassdeckd registers it: reads the live host.
pub fn module() -> std::sync::Arc<dyn Module> {
    module_with(None)
}

/// The module with its config.json settings (`modules.system`):
///
/// ```json
/// { "fans": { "hwmon:nct6687:fan5": { "label": "CPU FAN", "note": "AIO: pump + 2 radiator fans" } } }
/// ```
///
/// Fan headers are wired per machine, and drivers name them wrongly or not at all
/// (the in-kernel nct6683 gives an MSI board's CPU_FAN no label, just "Fan 5"),
/// so the owner names them here.
pub fn module_with(cfg: Option<&Value>) -> std::sync::Arc<dyn Module> {
    // no procfs on Windows: read the same things through sysinfo (no fans there yet)
    #[cfg(windows)]
    let m: std::sync::Arc<dyn Module> = {
        let _ = cfg;
        std::sync::Arc::new(portable::PortableSystem::default())
    };
    #[cfg(not(windows))]
    let m: std::sync::Arc<dyn Module> = std::sync::Arc::new(SystemModule::default().with_fan_names(fan_names(cfg)));
    m
}

/// The owner's name for one fan header, and what is plugged into it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FanName {
    pub label: String,
    pub note: Option<String>,
}

/// `modules.system.fans` from config.json, by fan id. Entries without a label are skipped.
pub fn fan_names(cfg: Option<&Value>) -> BTreeMap<String, FanName> {
    let text = |v: &Value, k: &str| {
        v.get(k).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(String::from)
    };
    cfg.and_then(|c| c.get("fans"))
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        .filter_map(|(id, v)| Some((id.clone(), FanName { label: text(v, "label")?, note: text(v, "note") })))
        .collect()
}

/// Schema `$id` for one of this module's types, e.g. `schema_id("InfoResult")`.
pub fn schema_id(name: &str) -> String {
    format!("urn:glassdeck:v1:system:{name}")
}

static METHODS: &[MethodSpec] = &[MethodSpec {
    name: "info",
    scope: "monitor.read",
    risk: Risk::Read,
    params_schema: "urn:glassdeck:v1:system:InfoParams",
    result_schema: "urn:glassdeck:v1:system:InfoResult",
}];

static TOPICS: &[TopicSpec] = &[TopicSpec {
    name: "telemetry",
    scope: "monitor.read",
    schema: "urn:glassdeck:v1:system:TelemetryEvent",
    min_interval_ms: 1000,
}];

/// Where the module reads from. Tests point every path at a fixture.
#[derive(Debug, Clone)]
pub struct Sources {
    /// Prefix for `/proc`, `/sys` and `/etc`: `/` on a real host.
    pub root: PathBuf,
    /// `df` and its arguments. `None` leaves disk sizes null.
    pub df: Option<Vec<String>>,
    /// Read NVIDIA GPUs through NVML first. Tests turn it off to stay hermetic.
    pub nvml: bool,
    /// `nvidia-smi` and its arguments, when NVML isn't there. `None` with no
    /// NVML means no NVIDIA GPU is reported.
    pub nvidia_smi: Option<Vec<String>>,
}

impl Default for Sources {
    fn default() -> Self {
        let args = |v: &[&str]| Some(v.iter().map(|s| s.to_string()).collect());
        Self {
            root: PathBuf::from("/"),
            df: args(&[
                "df",
                "--output=source,fstype,target,size,avail",
                "-B1",
                "-x",
                "tmpfs",
                "-x",
                "devtmpfs",
                "-x",
                "squashfs",
                "-x",
                "overlay",
                "-x",
                "efivarfs",
            ]),
            nvml: true,
            nvidia_smi: args(&["nvidia-smi", "-q", "-x"]),
        }
    }
}

/// One reading of the counters that telemetry turns into rates.
#[derive(Debug, Clone)]
struct Sample {
    at: Instant,
    cpu: parse::CpuTimes,
    cores: Vec<parse::CpuTimes>,
    disks: BTreeMap<String, (u64, u64)>,
    net: BTreeMap<String, (u64, u64)>,
}

pub struct SystemModule {
    src: Sources,
    /// NVML, loaded at the first GPU read; None when it isn't there.
    nvml: tokio::sync::OnceCell<Option<Arc<nvml::NvmlGpus>>>,
    /// Desktop facts from the last probe, for `info`.
    desktop: Mutex<Option<Value>>,
    /// The owner's fan names, by fan id (`fan_names`).
    fan_names: BTreeMap<String, FanName>,
}

impl SystemModule {
    pub fn new(src: Sources) -> Self {
        Self { src, nvml: tokio::sync::OnceCell::new(), desktop: Mutex::new(None), fan_names: BTreeMap::new() }
    }

    /// Names fans the owner has named; the others keep the driver's label.
    pub fn with_fan_names(mut self, names: BTreeMap<String, FanName>) -> Self {
        self.fan_names = names;
        self
    }

    fn path(&self, rel: &str) -> PathBuf {
        self.src.root.join(rel)
    }

    async fn text(&self, rel: &str) -> Option<String> {
        tokio::fs::read_to_string(self.path(rel)).await.ok()
    }

    async fn sample(&self) -> Result<Sample, RpcError> {
        let stat = self.text("proc/stat").await.ok_or_else(|| RpcError::backend("Can't read /proc/stat."))?;
        let (cpu, cores) = parse::cpu_times(&stat);
        let disks = parse::disk_io(&self.text("proc/diskstats").await.unwrap_or_default())
            .into_iter()
            .map(|(n, r, w)| (n, (r, w)))
            .collect();
        let net = parse::interfaces(&self.text("proc/net/dev").await.unwrap_or_default(), &self.path("sys"))
            .into_iter()
            .map(|i| (i.name, (i.rx, i.tx)))
            .collect();
        Ok(Sample { at: Instant::now(), cpu, cores, disks, net })
    }

    async fn run(argv: &Option<Vec<String>>) -> Option<String> {
        let (cmd, args) = argv.as_ref()?.split_first()?;
        let out = tokio::time::timeout(
            Duration::from_secs(5),
            tokio::process::Command::new(cmd).args(args).kill_on_drop(true).output(),
        )
        .await
        .ok()?
        .ok()?;
        out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
    }

    async fn gpus(&self) -> Vec<parse::Gpu> {
        if self.src.nvml {
            let lib = self
                .nvml
                .get_or_init(|| async {
                    tokio::task::spawn_blocking(|| nvml::NvmlGpus::init().map(Arc::new)).await.ok().flatten()
                })
                .await
                .clone();
            if let Some(lib) = lib {
                let gpus = tokio::task::spawn_blocking(move || lib.read()).await.unwrap_or_default();
                if !gpus.is_empty() {
                    return gpus;
                }
            }
        }
        Self::run(&self.src.nvidia_smi).await.map(|x| parse::nvidia(&x)).unwrap_or_default()
    }

    /// One telemetry event. Rates come from `prev` to now; with no `prev` they're null.
    async fn telemetry(&self, prev: Option<&Sample>, now: &Sample) -> Value {
        let rate = |a: u64, b: u64, dt: f64| (dt > 0.0).then(|| round1(b.saturating_sub(a) as f64 / dt));
        let dt = prev.map_or(0.0, |p| now.at.duration_since(p.at).as_secs_f64());

        let (temps, fans) = parse::hwmon(&self.path("sys"));
        let cpuinfo = self.text("proc/cpuinfo").await.unwrap_or_default();
        let util = prev.map_or(0.0, |p| parse::util_pct(p.cpu, now.cpu));
        let per_core: Vec<f64> = match prev {
            Some(p) if p.cores.len() == now.cores.len() => {
                p.cores.iter().zip(&now.cores).map(|(a, b)| parse::util_pct(*a, *b)).collect()
            }
            _ => vec![0.0; now.cores.len()],
        };

        let mem = parse::memory(&self.text("proc/meminfo").await.unwrap_or_default());
        let mounts = parse::main_mounts(&Self::run(&self.src.df).await.map(|t| parse::df(&t)).unwrap_or_default());
        let disks: Vec<Value> = now
            .disks
            .iter()
            .map(|(name, (r, w))| {
                let p = prev.and_then(|p| p.disks.get(name));
                let m = mounts.get(name);
                let ctl = parse::controller_of(name);
                let temp = temps.iter().find(|t| t.device.as_deref() == Some(ctl)).map(|t| t.value_c);
                json!({
                    "name": name,
                    "mount": m.map(|m| m.target.clone()),
                    // not mounted: the disk's own size, with free space unknown
                    "total_bytes": m.map(|m| m.size).or_else(|| parse::disk_size(&self.path("sys"), name)),
                    "free_bytes": m.map(|m| m.avail),
                    "read_bps": p.and_then(|p| rate(p.0, *r, dt)),
                    "write_bps": p.and_then(|p| rate(p.1, *w, dt)),
                    "temp_c": temp,
                })
            })
            .collect();

        let ifaces = parse::interfaces(&self.text("proc/net/dev").await.unwrap_or_default(), &self.path("sys"));
        let net: Vec<Value> = ifaces
            .iter()
            .map(|i| {
                let p = prev.and_then(|p| p.net.get(&i.name));
                json!({
                    "iface": i.name,
                    "kind": i.kind,
                    "up": i.up,
                    "rx_bps": p.and_then(|p| rate(p.0, i.rx, dt)),
                    "tx_bps": p.and_then(|p| rate(p.1, i.tx, dt)),
                })
            })
            .collect();

        let gpus: Vec<Value> = self
            .gpus()
            .await
            .into_iter()
            .map(|g| {
                json!({
                    "name": g.name,
                    "util_pct": g.util_pct,
                    "temp_c": g.temp_c,
                    "fan_pct": g.fan_pct,
                    "power_w": g.power_w,
                    "mem_used_bytes": g.mem_used_bytes,
                    "mem_total_bytes": g.mem_total_bytes,
                })
            })
            .collect();

        json!({
            "cpu": {
                "util_pct": util,
                "per_core_pct": per_core,
                "temp_c": parse::cpu_temp(&temps),
                "freq_mhz": parse::cpu_mhz(&cpuinfo),
                "load_avg": parse::load_avg(&self.text("proc/loadavg").await.unwrap_or_default()),
            },
            "gpus": gpus,
            "memory": {
                "used_bytes": mem.used,
                "total_bytes": mem.total,
                "swap_used_bytes": mem.swap_used,
                "swap_total_bytes": mem.swap_total,
            },
            "disks": disks,
            "net": net,
            "temps": temps.iter().map(|t| json!({"id": t.id, "chip": t.chip, "label": t.label, "value_c": t.value_c})).collect::<Vec<_>>(),
            "fans": fans.iter().map(|f| {
                let named = self.fan_names.get(&f.id);
                json!({
                    "id": f.id,
                    "chip": f.chip,
                    "label": named.map_or(&f.label, |n| &n.label),
                    "note": named.and_then(|n| n.note.as_ref()),
                    "rpm": f.rpm,
                })
            }).collect::<Vec<_>>(),
            "uptime_s": parse::uptime_s(&self.text("proc/uptime").await.unwrap_or_default()),
        })
    }

    async fn info(&self) -> Result<Value, RpcError> {
        let cpu = parse::cpu_info(&self.text("proc/cpuinfo").await.unwrap_or_default());
        let (os_name, os_version) = parse::os_release(&self.text("etc/os-release").await.unwrap_or_default());
        let kernel = self.text("proc/sys/kernel/osrelease").await.unwrap_or_default().trim().to_string();
        let hostname = self.text("proc/sys/kernel/hostname").await.unwrap_or_default().trim().to_string();
        let mem = parse::memory(&self.text("proc/meminfo").await.unwrap_or_default());
        let uptime = parse::uptime_s(&self.text("proc/uptime").await.unwrap_or_default());
        let boot = time::OffsetDateTime::now_utc() - time::Duration::seconds(uptime as i64);
        let boot = boot
            .replace_nanosecond(0)
            .unwrap_or(boot)
            .format(&time::format_description::well_known::Rfc3339)
            .map_err(|e| RpcError::backend(format!("Can't format the boot time: {e}")))?;
        let gpus: Vec<Value> = self
            .gpus()
            .await
            .into_iter()
            .map(|g| json!({"name": g.name, "vendor": "nvidia", "driver": g.driver}))
            .collect();
        let desktop = self.desktop.lock().map(|d| d.clone()).unwrap_or(None).unwrap_or(Value::Null);
        Ok(json!({
            "hostname": if hostname.is_empty() { "linux".to_string() } else { hostname },
            "os": { "name": os_name, "version": os_version, "kernel": kernel },
            "desktop": desktop,
            "cpu": { "model": cpu.model, "cores": cpu.cores, "threads": cpu.threads },
            "gpus": gpus,
            "memory_total_bytes": mem.total,
            "boot_time": boot,
        }))
    }
}

impl Default for SystemModule {
    fn default() -> Self {
        Self::new(Sources::default())
    }
}

fn desktop_of(host: &Host) -> Option<Value> {
    let d = &host.facts.desktop;
    if d.kind == "none" {
        return None;
    }
    let session = match d.server.as_str() {
        "wayland" | "x11" => d.server.as_str(),
        _ => "other",
    };
    Some(json!({ "name": d.kind, "session": session }))
}

#[async_trait]
impl Module for SystemModule {
    fn id(&self) -> &'static str {
        "system"
    }

    async fn probe(&self, host: &Host) -> Vec<Capability> {
        if let Ok(mut d) = self.desktop.lock() {
            *d = desktop_of(host);
        }
        let mut out = Vec::new();
        let base = if self.text("proc/stat").await.is_some() {
            Capability::available("system.telemetry", 1, &["info", "telemetry"])
        } else {
            Capability::available("system.telemetry", 1, &[])
                .with_status(CapStatus::Unsupported, "/proc isn't readable.")
        };
        out.push(base);
        let (temps, fans) = parse::hwmon(&self.path("sys"));
        out.push(if temps.is_empty() && fans.is_empty() {
            Capability::available("system.sensors", 1, &[]).with_status(
                CapStatus::Degraded,
                "No hwmon sensors found. Is lm-sensors' driver for this board loaded?",
            )
        } else {
            Capability::available("system.sensors", 1, &[])
        });
        out.push(if self.gpus().await.is_empty() {
            Capability::available("system.gpu", 1, &[]).with_status(
                CapStatus::Degraded,
                "No NVIDIA GPU answered (NVML or nvidia-smi); GPU readings are left out.",
            )
        } else {
            Capability::available("system.gpu", 1, &[])
        });
        out
    }

    fn methods(&self) -> &'static [MethodSpec] {
        METHODS
    }

    fn topics(&self) -> &'static [TopicSpec] {
        TOPICS
    }

    async fn call(&self, _ctx: &CallCtx, method: &str, _params: Value) -> Result<Value, RpcError> {
        match method {
            "info" => self.info().await,
            _ => Err(RpcError::method_not_found()),
        }
    }

    async fn subscribe(
        &self,
        ctx: &CallCtx,
        topic: &str,
        params: Value,
    ) -> Result<BoxStream<'static, Value>, RpcError> {
        if topic != "telemetry" {
            return Err(RpcError::method_not_found());
        }
        let every = params.get("interval_ms").and_then(Value::as_u64).unwrap_or(1000).clamp(1000, 60_000);
        // telemetry doesn't use the desktop facts, so a fresh module is enough
        let me = SystemModule::new(self.src.clone()).with_fan_names(self.fan_names.clone());
        let cancel = ctx.cancel.clone();
        let first = me.sample().await?;
        let stream = futures::stream::unfold((me, first, true), move |(me, prev, first_tick)| {
            let cancel = cancel.clone();
            async move {
                // the first event comes quickly; after that, one per interval
                let wait = if first_tick { Duration::from_millis(500) } else { Duration::from_millis(every) };
                tokio::select! {
                    _ = cancel.cancelled() => return None,
                    _ = tokio::time::sleep(wait) => {}
                }
                let now = me.sample().await.ok()?;
                let ev = me.telemetry(Some(&prev), &now).await;
                Some((ev, (me, now, false)))
            }
        });
        Ok(stream.boxed())
    }
}

#[doc(hidden)]
pub mod testing {
    //! Lets tests build one event from two fixture samples without waiting.
    use super::*;

    pub async fn event_from(m: &SystemModule, secs_apart: f64) -> Result<Value, RpcError> {
        let now = m.sample().await?;
        let mut prev = now.clone();
        prev.at = now.at.checked_sub(Duration::from_secs_f64(secs_apart)).unwrap_or(now.at);
        Ok(m.telemetry(Some(&prev), &now).await)
    }
}
