//! Pure parsers for procfs, sysfs, `df` and `nvidia-smi -q -x` output.
//! Everything here takes text or a root directory, so tests run on fixtures.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

pub(crate) fn round1(x: f64) -> f64 {
    (x * 10.0).round() / 10.0
}

fn read(path: &Path) -> Option<String> {
    fs::read_to_string(path).ok().map(|s| s.trim_end().to_string())
}

// ------------------------------------------------------------------ CPU

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CpuTimes {
    pub busy: u64,
    pub total: u64,
}

/// `/proc/stat`: the all-CPU line and one entry per logical CPU.
pub fn cpu_times(stat: &str) -> (CpuTimes, Vec<CpuTimes>) {
    let mut all = CpuTimes::default();
    let mut cores = Vec::new();
    for line in stat.lines() {
        let mut it = line.split_whitespace();
        let Some(name) = it.next() else { continue };
        if !name.starts_with("cpu") {
            continue;
        }
        // user nice system idle iowait irq softirq steal (guest time is already in user)
        let v: Vec<u64> = it.take(8).filter_map(|x| x.parse().ok()).collect();
        if v.len() < 4 {
            continue;
        }
        let idle = v[3] + v.get(4).copied().unwrap_or(0);
        let total: u64 = v.iter().sum();
        let t = CpuTimes { busy: total.saturating_sub(idle), total };
        if name == "cpu" {
            all = t;
        } else {
            cores.push(t);
        }
    }
    (all, cores)
}

/// Percentage of time busy between two samples.
pub fn util_pct(a: CpuTimes, b: CpuTimes) -> f64 {
    let dt = b.total.saturating_sub(a.total);
    if dt == 0 {
        return 0.0;
    }
    round1((b.busy.saturating_sub(a.busy) as f64 / dt as f64 * 100.0).clamp(0.0, 100.0))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CpuInfo {
    pub model: String,
    pub cores: u64,
    pub threads: u64,
}

/// `/proc/cpuinfo`: model name, physical cores and logical CPUs.
pub fn cpu_info(text: &str) -> CpuInfo {
    let mut model = String::new();
    let mut threads = 0u64;
    let mut cores = std::collections::BTreeSet::new();
    let mut phys = String::new();
    for line in text.lines() {
        let Some((k, v)) = line.split_once(':') else { continue };
        let (k, v) = (k.trim(), v.trim());
        match k {
            "processor" => threads += 1,
            "model name" if model.is_empty() => model = v.to_string(),
            "physical id" => phys = v.to_string(),
            "core id" => {
                cores.insert((phys.clone(), v.to_string()));
            }
            _ => {}
        }
    }
    let cores = if cores.is_empty() { threads } else { cores.len() as u64 };
    CpuInfo { model: if model.is_empty() { "Unknown CPU".into() } else { model }, cores, threads }
}

// --------------------------------------------------------------- memory

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Memory {
    pub used: u64,
    pub total: u64,
    pub swap_used: u64,
    pub swap_total: u64,
}

/// `/proc/meminfo`, in bytes. "Used" is total minus MemAvailable, as `free` shows it.
pub fn memory(text: &str) -> Memory {
    let kb: BTreeMap<&str, u64> = text
        .lines()
        .filter_map(|l| {
            let (k, v) = l.split_once(':')?;
            Some((k, v.split_whitespace().next()?.parse::<u64>().ok()? * 1024))
        })
        .collect();
    let g = |k: &str| kb.get(k).copied().unwrap_or(0);
    let available = kb.get("MemAvailable").copied().unwrap_or_else(|| g("MemFree") + g("Buffers") + g("Cached"));
    Memory {
        used: g("MemTotal").saturating_sub(available),
        total: g("MemTotal"),
        swap_used: g("SwapTotal").saturating_sub(g("SwapFree")),
        swap_total: g("SwapTotal"),
    }
}

pub fn load_avg(text: &str) -> [f64; 3] {
    let mut v = text.split_whitespace().map(|x| x.parse::<f64>().unwrap_or(0.0));
    [v.next().unwrap_or(0.0), v.next().unwrap_or(0.0), v.next().unwrap_or(0.0)]
}

pub fn uptime_s(text: &str) -> u64 {
    text.split_whitespace().next().and_then(|x| x.parse::<f64>().ok()).map_or(0, |x| x as u64)
}

// ---------------------------------------------------------------- hwmon

#[derive(Debug, Clone, PartialEq)]
pub struct Temp {
    pub id: String,
    pub chip: String,
    pub label: String,
    pub value_c: f64,
    /// The hwmon's device, e.g. "nvme0", for matching sensors to disks.
    pub device: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fan {
    pub id: String,
    pub chip: String,
    pub label: String,
    pub rpm: u64,
}

fn numbered(dir: &Path, prefix: &str) -> Vec<(u32, String)> {
    let mut out: Vec<(u32, String)> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            let n = name.strip_prefix(prefix)?.parse::<u32>().ok()?;
            Some((n, name))
        })
        .collect();
    out.sort();
    out
}

/// Nuvoton board chips (nct6687 and family) report exactly 0 for a temperature
/// input with nothing wired to it. Any other value, however low, is a reading.
fn unconnected(chip: &str, raw_millic: i64) -> bool {
    raw_millic == 0 && chip.starts_with("nct6")
}

/// The name for an input its driver gives no `_label`: "Fan 3" for fan3.
/// The in-kernel nct6683 driver labels none of its fans.
fn unlabelled(kind: &str, n: &str) -> String {
    let mut c = kind.chars();
    c.next().map_or_else(String::new, |f| format!("{}{} {n}", f.to_ascii_uppercase(), c.as_str()))
}

/// A whole disk's size from `<sys>/block/<name>/size`, which counts 512-byte
/// sectors whatever the disk's own sector size. An empty card reader (0) is None.
pub fn disk_size(sys: &Path, name: &str) -> Option<u64> {
    read(&sys.join("block").join(name).join("size"))?.parse::<u64>().ok()?.checked_mul(512).filter(|b| *b > 0)
}

/// Every temperature and fan under `<sys>/class/hwmon`. Sensor ids are
/// `hwmon:<chip>:<temp3>`, with `#2`, `#3` added to a chip name seen again,
/// so they stay the same when the kernel renumbers hwmonN at boot. `<chip>` is
/// the device's `name`, not its driver: the in-kernel nct6683 driver names an
/// NCT6687D chip `nct6687`. Read only: voltages and PWM are not read, and
/// nothing here is ever written.
pub fn hwmon(sys: &Path) -> (Vec<Temp>, Vec<Fan>) {
    let base = sys.join("class/hwmon");
    let mut chips_seen: BTreeMap<String, u32> = BTreeMap::new();
    let (mut temps, mut fans) = (Vec::new(), Vec::new());
    for (_, dir) in numbered(&base, "hwmon") {
        let dir = base.join(dir);
        let Some(chip) = read(&dir.join("name")) else { continue };
        let k = chips_seen.entry(chip.clone()).or_insert(0);
        *k += 1;
        let key = if *k == 1 { chip.clone() } else { format!("{chip}#{k}") };
        let device =
            fs::read_link(dir.join("device")).ok().and_then(|p| Some(p.file_name()?.to_string_lossy().to_string()));
        let mut inputs: Vec<(String, u32, String)> = fs::read_dir(&dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                let f = e.file_name().to_string_lossy().to_string();
                let stem = f.strip_suffix("_input")?.to_string();
                let kind = stem.trim_end_matches(|c: char| c.is_ascii_digit()).to_string();
                let n = stem[kind.len()..].parse::<u32>().ok()?;
                Some((kind, n, stem))
            })
            .collect();
        inputs.sort();
        for (kind, _, stem) in inputs {
            // unreadable inputs (EIO) are skipped, never reported as 0
            let Some(raw) = read(&dir.join(format!("{stem}_input"))).and_then(|v| v.parse::<i64>().ok()) else {
                continue;
            };
            if kind == "temp" && unconnected(&chip, raw) {
                continue;
            }
            let label = read(&dir.join(format!("{stem}_label")))
                .filter(|l| !l.is_empty())
                .unwrap_or_else(|| unlabelled(&kind, &stem[kind.len()..]));
            let id = format!("hwmon:{key}:{stem}");
            match kind.as_str() {
                "temp" => temps.push(Temp {
                    id,
                    chip: chip.clone(),
                    label,
                    value_c: round1(raw as f64 / 1000.0),
                    device: device.clone(),
                }),
                "fan" => fans.push(Fan { id, chip: chip.clone(), label, rpm: raw.max(0) as u64 }),
                _ => {}
            }
        }
    }
    (temps, fans)
}

/// The CPU's own temperature: Intel package, then AMD Tctl/Tdie, then the hottest core.
pub fn cpu_temp(temps: &[Temp]) -> Option<f64> {
    let find = |chip: &str, label: &str| temps.iter().find(|t| t.chip == chip && t.label.starts_with(label));
    find("coretemp", "Package")
        .or_else(|| find("k10temp", "Tctl"))
        .or_else(|| find("k10temp", "Tdie"))
        .map(|t| t.value_c)
        .or_else(|| {
            temps
                .iter()
                .filter(|t| t.chip == "coretemp" || t.chip == "k10temp" || t.chip == "zenpower")
                .map(|t| t.value_c)
                .reduce(f64::max)
        })
}

// -------------------------------------------------------------- network

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Iface {
    pub name: String,
    pub kind: &'static str,
    pub up: bool,
    pub rx: u64,
    pub tx: u64,
}

/// `/proc/net/dev` joined with `<sys>/class/net`. Loopback and container
/// plumbing (veth, docker, br-, virbr) are left out; VPNs like tailscale stay.
pub fn interfaces(net_dev: &str, sys: &Path) -> Vec<Iface> {
    let mut out = Vec::new();
    for line in net_dev.lines().skip(2) {
        let Some((name, rest)) = line.split_once(':') else { continue };
        let name = name.trim();
        if name == "lo" || ["veth", "docker", "br-", "virbr"].iter().any(|p| name.starts_with(p)) {
            continue;
        }
        let dir = sys.join("class/net").join(name);
        let Some(state) = read(&dir.join("operstate")) else { continue };
        let v: Vec<u64> = rest.split_whitespace().filter_map(|x| x.parse().ok()).collect();
        if v.len() < 9 {
            continue;
        }
        let kind = if dir.join("wireless").exists() {
            "wifi"
        } else if fs::symlink_metadata(dir.join("device")).is_ok() {
            "ethernet"
        } else {
            "virtual"
        };
        out.push(Iface { name: name.to_string(), kind, up: state == "up" || state == "unknown", rx: v[0], tx: v[8] });
    }
    out
}

// ---------------------------------------------------------------- disks

/// Whole disks from `/proc/diskstats`: (name, bytes read, bytes written).
pub fn disk_io(diskstats: &str) -> Vec<(String, u64, u64)> {
    diskstats
        .lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            let name = *f.get(2)?;
            whole_disk(name).then_some(())?;
            Some((name.to_string(), f.get(5)?.parse::<u64>().ok()? * 512, f.get(9)?.parse::<u64>().ok()? * 512))
        })
        .collect()
}

fn whole_disk(name: &str) -> bool {
    let after = |p: &str| name.strip_prefix(p).is_some_and(|r| !r.is_empty());
    if let Some(r) = name.strip_prefix("nvme") {
        // nvme0n1, not nvme0n1p2
        return r.contains('n') && !r.contains('p');
    }
    if let Some(r) = name.strip_prefix("mmcblk") {
        return !r.contains('p') && !r.is_empty();
    }
    (after("sd") || after("vd") || after("hd")) && name[2..].chars().all(|c| c.is_ascii_lowercase())
}

/// The disk a partition is on: nvme0n1p2 → nvme0n1, sda1 → sda.
pub fn disk_of(dev: &str) -> String {
    let name = dev.rsplit('/').next().unwrap_or(dev);
    if name.starts_with("nvme") || name.starts_with("mmcblk") {
        match name.rfind('p') {
            Some(i) if name[i + 1..].chars().all(|c| c.is_ascii_digit()) && i + 1 < name.len() => name[..i].to_string(),
            _ => name.to_string(),
        }
    } else {
        name.trim_end_matches(|c: char| c.is_ascii_digit()).to_string()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mount {
    pub source: String,
    pub target: String,
    pub size: u64,
    pub avail: u64,
}

/// `df --output=source,fstype,target,size,avail -B1`: real block devices only.
pub fn df(text: &str) -> Vec<Mount> {
    text.lines()
        .skip(1)
        .filter_map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            if f.len() < 5 || !f[0].starts_with("/dev/") {
                return None;
            }
            // a mount point with spaces splits into more fields: size and avail are the last two
            let n = f.len();
            Some(Mount {
                source: f[0].to_string(),
                target: f[2..n - 2].join(" "),
                size: f[n - 2].parse().ok()?,
                avail: f[n - 1].parse().ok()?,
            })
        })
        .collect()
}

/// One mount per disk: `/` if it's on that disk, otherwise the biggest.
pub fn main_mounts(mounts: &[Mount]) -> BTreeMap<String, Mount> {
    let mut out: BTreeMap<String, Mount> = BTreeMap::new();
    for m in mounts {
        let disk = disk_of(&m.source);
        let better = match out.get(&disk) {
            None => true,
            Some(cur) => cur.target != "/" && (m.target == "/" || m.size > cur.size),
        };
        if better {
            out.insert(disk, m.clone());
        }
    }
    out
}

// ------------------------------------------------------------------ GPU

#[derive(Debug, Clone, PartialEq)]
pub struct Gpu {
    pub name: String,
    pub driver: Option<String>,
    pub util_pct: Option<f64>,
    pub temp_c: Option<f64>,
    pub fan_pct: Option<f64>,
    pub power_w: Option<f64>,
    pub mem_used_bytes: Option<u64>,
    pub mem_total_bytes: Option<u64>,
}

fn tag<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    let open = format!("<{name}>");
    let start = text.find(&open)? + open.len();
    let end = text[start..].find(&format!("</{name}>"))? + start;
    Some(text[start..end].trim())
}

fn num(text: Option<&str>) -> Option<f64> {
    let t = text?;
    let end = t.find(|c: char| !(c.is_ascii_digit() || c == '.')).unwrap_or(t.len());
    t[..end].parse().ok()
}

/// `nvidia-smi -q -x`. Values the driver reports as "N/A" become None.
pub fn nvidia(xml: &str) -> Vec<Gpu> {
    let driver = tag(xml, "driver_version").map(str::to_string);
    xml.split("<gpu id=")
        .skip(1)
        .map(|block| {
            let mib = |s: Option<&str>| num(s).map(|v| (v * 1_048_576.0) as u64);
            let fb = tag(block, "fb_memory_usage").unwrap_or("");
            let power = tag(block, "gpu_power_readings").unwrap_or(block);
            Gpu {
                name: tag(block, "product_name").unwrap_or("NVIDIA GPU").to_string(),
                driver: driver.clone(),
                util_pct: num(tag(block, "gpu_util")),
                temp_c: num(tag(block, "gpu_temp")),
                fan_pct: num(tag(block, "fan_speed")),
                power_w: num(tag(power, "instant_power_draw")).or_else(|| num(tag(power, "power_draw"))),
                mem_used_bytes: mib(tag(fb, "used")),
                mem_total_bytes: mib(tag(fb, "total")),
            }
        })
        .collect()
}

// ------------------------------------------------------------------- OS

/// `/etc/os-release`: (name, version).
pub fn os_release(text: &str) -> (String, String) {
    let mut kv = BTreeMap::new();
    for l in text.lines() {
        if let Some((k, v)) = l.split_once('=') {
            kv.insert(k.trim(), v.trim().trim_matches('"'));
        }
    }
    let name = kv.get("NAME").copied().unwrap_or("Linux").to_string();
    let version = kv.get("VERSION").or_else(|| kv.get("VERSION_ID")).copied().unwrap_or("").to_string();
    (name, version)
}

/// Mean of the `cpu MHz` lines in `/proc/cpuinfo` (the current clock, per CPU).
pub fn cpu_mhz(text: &str) -> Option<f64> {
    let v: Vec<f64> = text
        .lines()
        .filter_map(|l| {
            let (k, v) = l.split_once(':')?;
            (k.trim() == "cpu MHz").then(|| v.trim().parse().ok()).flatten()
        })
        .collect();
    (!v.is_empty()).then(|| v.iter().sum::<f64>() / v.len() as f64).map(|x| x.round())
}

/// The device a disk's hwmon sensor hangs off: nvme0n1 → nvme0. Other disks map to themselves.
pub fn controller_of(disk: &str) -> &str {
    match disk.strip_prefix("nvme").and_then(|r| r.find('n')) {
        Some(i) => &disk[..4 + i],
        None => disk,
    }
}
