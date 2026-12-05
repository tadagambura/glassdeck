//! GlassDeck `process` module: the process list and ending a process, on Linux.
//!
//! - `process.list` and topic `process.list`: every process with CPU share (of
//!   the whole machine, 0–100), resident memory, threads, user, the desktop app
//!   it belongs to (from its systemd scope) and whether `end` would refuse it.
//! - `process.end {pid, start_ticks}`: SIGTERM, then SIGKILL after 5 s. The
//!   start time must match, so a pid the kernel has since reused is never hit.
//!
//! Schemas: `protocol/v1/process.schema.json` (written by `protocol/v1/gen_modules.py`).

pub mod portable;
pub mod proc;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use futures::stream::{BoxStream, StreamExt};
use gd_core::{CallCtx, Capability, Host, MethodSpec, Module, Risk, RpcError, TopicSpec, async_trait, error};
use serde_json::{Value, json};

/// This module's schema bundle, for `SchemaStore::add_bundle`.
pub const SCHEMAS: &str = include_str!("../../../../protocol/v1/process.schema.json");

/// Schema `$id` for one of this module's types, e.g. `schema_id("ListResult")`.
pub fn schema_id(name: &str) -> String {
    format!("urn:glassdeck:v1:process:{name}")
}

/// The module as glassdeckd registers it: the live host's `/proc`.
pub fn module() -> std::sync::Arc<dyn Module> {
    // no procfs on Windows: the same list through sysinfo
    #[cfg(windows)]
    return std::sync::Arc::new(portable::PortableProcess::default());
    #[cfg(not(windows))]
    std::sync::Arc::new(ProcessModule::default())
}

static METHODS: &[MethodSpec] = &[
    MethodSpec {
        name: "list",
        scope: "monitor.read",
        risk: Risk::Read,
        params_schema: "urn:glassdeck:v1:process:ListParams",
        result_schema: "urn:glassdeck:v1:process:ListResult",
    },
    MethodSpec {
        name: "end",
        scope: "process.kill",
        risk: Risk::Consequential,
        params_schema: "urn:glassdeck:v1:process:EndParams",
        result_schema: "urn:glassdeck:v1:process:EndResult",
    },
];

static TOPICS: &[TopicSpec] = &[TopicSpec {
    name: "list",
    scope: "monitor.read",
    schema: "urn:glassdeck:v1:process:ListEvent",
    min_interval_ms: 1000,
}];

/// How long `end` waits after SIGTERM before SIGKILL, and after SIGKILL before giving up.
const TERM_GRACE: Duration = Duration::from_secs(5);
const KILL_GRACE: Duration = Duration::from_secs(2);

#[derive(Debug, Clone)]
pub struct Sources {
    /// Prefix for `/proc` and `/etc/passwd`: `/` on a real host.
    pub root: PathBuf,
    /// The agent's own uid and pid: only that user's processes can be ended,
    /// and never the agent itself.
    pub own_uid: u32,
    pub own_pid: u32,
}

impl Default for Sources {
    fn default() -> Self {
        let own_uid = std::fs::read_to_string("/proc/self/status").ok().and_then(|s| proc::uid(&s)).unwrap_or(u32::MAX);
        Self { root: PathBuf::from("/"), own_uid, own_pid: std::process::id() }
    }
}

/// CPU ticks per (pid, start) at one moment, for turning totals into a share.
#[derive(Debug, Clone, Default)]
struct Snapshot {
    at: Option<Instant>,
    total: u64,
    ticks: HashMap<(u32, u64), u64>,
}

pub struct ProcessModule {
    src: Sources,
    last: Mutex<Snapshot>,
}

impl Default for ProcessModule {
    fn default() -> Self {
        Self::new(Sources::default())
    }
}

#[derive(Clone, Copy)]
enum Sort {
    Cpu,
    Memory,
    Name,
}

fn sort_of(params: &Value) -> Sort {
    match params.get("sort").and_then(Value::as_str) {
        Some("memory") => Sort::Memory,
        Some("name") => Sort::Name,
        _ => Sort::Cpu,
    }
}

fn limit_of(params: &Value) -> usize {
    params.get("limit").and_then(Value::as_u64).unwrap_or(100).clamp(1, 500) as usize
}

impl ProcessModule {
    pub fn new(src: Sources) -> Self {
        Self { src, last: Mutex::new(Snapshot::default()) }
    }

    fn proc_dir(&self) -> PathBuf {
        self.src.root.join("proc")
    }

    /// The list, with CPU shares measured against `prev` (none: all zero).
    fn build(&self, prev: &Snapshot, sort: Sort, limit: usize) -> (Value, Snapshot) {
        let procs = proc::all(&self.proc_dir());
        let total = proc::total_ticks(&std::fs::read_to_string(self.proc_dir().join("stat")).unwrap_or_default());
        let users = proc::users(&std::fs::read_to_string(self.src.root.join("etc/passwd")).unwrap_or_default());
        let page = 4096u64;
        let dt = total.saturating_sub(prev.total);

        let mut rows: Vec<(f64, u64, String, Value)> = procs
            .iter()
            // kernel threads aren't things a person can act on
            .filter(|p| p.ppid != 2 && p.pid != 2)
            .map(|p| {
                let cpu = match prev.ticks.get(&(p.pid, p.start_ticks)) {
                    Some(before) if dt > 0 => {
                        ((p.cpu_ticks.saturating_sub(*before)) as f64 / dt as f64 * 1000.0).round() / 10.0
                    }
                    _ => 0.0,
                };
                let mem = p.rss_pages * page;
                let user = users.get(&p.uid).cloned().unwrap_or_else(|| p.uid.to_string());
                let name = if p.name.is_empty() { format!("pid {}", p.pid) } else { p.name.clone() };
                let row = json!({
                    "pid": p.pid,
                    "start_ticks": p.start_ticks,
                    "name": name,
                    "user": user,
                    "cpu_pct": cpu.min(100.0),
                    "mem_bytes": mem,
                    "threads": p.threads,
                    "app_id": proc::app_id(&p.cgroup),
                    "protected": proc::protected(p, self.src.own_uid, self.src.own_pid),
                });
                (cpu, mem, name.to_lowercase(), row)
            })
            .collect();
        let count = rows.len();
        match sort {
            Sort::Cpu => rows.sort_by(|a, b| b.0.total_cmp(&a.0).then(b.1.cmp(&a.1))),
            Sort::Memory => rows.sort_by_key(|r| std::cmp::Reverse(r.1)),
            Sort::Name => rows.sort_by(|a, b| a.2.cmp(&b.2)),
        }
        rows.truncate(limit);
        let snap = Snapshot {
            at: Some(Instant::now()),
            total,
            ticks: procs.iter().map(|p| ((p.pid, p.start_ticks), p.cpu_ticks)).collect(),
        };
        (json!({ "processes": rows.into_iter().map(|r| r.3).collect::<Vec<_>>(), "total": count }), snap)
    }

    async fn list(&self, params: &Value) -> Value {
        let prev = self.last.lock().map(|s| s.clone()).unwrap_or_default();
        // a share needs two readings; if the last one is missing or stale, take a fresh pair
        let prev = match prev.at {
            Some(t) if t.elapsed() < Duration::from_secs(10) => prev,
            _ => {
                let (_, first) = self.build(&Snapshot::default(), Sort::Cpu, 1);
                tokio::time::sleep(Duration::from_millis(300)).await;
                first
            }
        };
        let (v, snap) = self.build(&prev, sort_of(params), limit_of(params));
        if let Ok(mut l) = self.last.lock() {
            *l = snap;
        }
        v
    }

    /// Still the same process: present, not a zombie, same start time.
    fn alive(&self, pid: u32, start: u64) -> bool {
        proc::read_proc(&self.proc_dir(), pid)
            .is_some_and(|p| p.start_ticks == start && p.state != 'Z' && p.state != 'X')
    }

    async fn wait_gone(&self, ctx: &CallCtx, pid: u32, start: u64, within: Duration) -> Result<bool, RpcError> {
        let until = Instant::now() + within;
        while Instant::now() < until {
            if !self.alive(pid, start) {
                return Ok(true);
            }
            tokio::select! {
                biased;
                _ = ctx.cancel.cancelled() => return Err(RpcError::backend("The deck disconnected.")),
                _ = tokio::time::sleep(Duration::from_millis(100)) => {}
            }
        }
        Ok(!self.alive(pid, start))
    }

    async fn end(&self, ctx: &CallCtx, params: &Value) -> Result<Value, RpcError> {
        let pid = params.get("pid").and_then(Value::as_u64).and_then(|p| u32::try_from(p).ok());
        let start = params.get("start_ticks").and_then(Value::as_u64);
        let (Some(pid), Some(start)) = (pid, start) else {
            return Err(RpcError::invalid_params("/", "pid and start_ticks are required."));
        };
        let p = proc::read_proc(&self.proc_dir(), pid)
            .filter(|p| p.start_ticks == start)
            .ok_or_else(|| RpcError::not_found("That process has already ended."))?;
        if proc::protected(&p, self.src.own_uid, self.src.own_pid) {
            return Err(RpcError::new(
                error::FORBIDDEN,
                format!("{} keeps the system or your session running, so GlassDeck won't end it.", p.name),
            ));
        }
        let send = |hard| match signal(pid, hard) {
            Ok(()) => Ok(()),
            Err(e) => Err(RpcError::backend(format!("Couldn't signal {}: {e}", p.name))),
        };
        send(false)?;
        if self.wait_gone(ctx, pid, start, TERM_GRACE).await? {
            return Ok(json!({ "how": "terminated" }));
        }
        // re-check identity right before the hard kill: the pid can't have been reused
        // while the old process still exists, but be exact anyway
        if self.alive(pid, start) {
            send(true)?;
        }
        if self.wait_gone(ctx, pid, start, KILL_GRACE).await? {
            Ok(json!({ "how": "killed" }))
        } else {
            Err(RpcError::backend(format!("{} didn't end, even after SIGKILL.", p.name)))
        }
    }
}

/// SIGTERM, or SIGKILL when `hard`. A process that's already gone is fine.
#[cfg(unix)]
fn signal(pid: u32, hard: bool) -> Result<(), String> {
    use rustix::process::{Pid, Signal, kill_process};
    let target = i32::try_from(pid).ok().and_then(Pid::from_raw).ok_or("not a valid process id")?;
    match kill_process(target, if hard { Signal::KILL } else { Signal::TERM }) {
        Ok(()) | Err(rustix::io::Errno::SRCH) => Ok(()),
        Err(e) => Err(e.to_string()),
    }
}

/// Windows has no procfs, so the module reports unsupported and never gets here.
#[cfg(not(unix))]
fn signal(_pid: u32, _hard: bool) -> Result<(), String> {
    Err("ending processes isn't supported on this system".into())
}

#[async_trait]
impl Module for ProcessModule {
    fn id(&self) -> &'static str {
        "process"
    }

    async fn probe(&self, _host: &Host) -> Vec<Capability> {
        let ok = std::fs::metadata(self.proc_dir().join("stat")).is_ok();
        let cap = Capability::available("process.list", 1, &["list", "end"]);
        vec![if ok {
            cap
        } else {
            cap.with_status(
                gd_core::CapStatus::Unsupported,
                if cfg!(windows) { "The process list isn't on Windows yet." } else { "/proc isn't readable." },
            )
        }]
    }

    fn methods(&self) -> &'static [MethodSpec] {
        METHODS
    }

    fn topics(&self) -> &'static [TopicSpec] {
        TOPICS
    }

    async fn call(&self, ctx: &CallCtx, method: &str, params: Value) -> Result<Value, RpcError> {
        match method {
            "list" => Ok(self.list(&params).await),
            "end" => self.end(ctx, &params).await,
            _ => Err(RpcError::method_not_found()),
        }
    }

    async fn subscribe(
        &self,
        ctx: &CallCtx,
        topic: &str,
        params: Value,
    ) -> Result<BoxStream<'static, Value>, RpcError> {
        if topic != "list" {
            return Err(RpcError::method_not_found());
        }
        let every = Duration::from_millis(
            params.get("interval_ms").and_then(Value::as_u64).unwrap_or(1000).clamp(1000, 60_000),
        );
        let (sort, limit) = (sort_of(&params), limit_of(&params));
        let me = ProcessModule::new(self.src.clone());
        let (_, first) = me.build(&Snapshot::default(), Sort::Cpu, 1);
        let cancel = ctx.cancel.clone();
        let stream = futures::stream::unfold((me, first, true), move |(me, prev, first_tick)| {
            let cancel = cancel.clone();
            async move {
                let wait = if first_tick { Duration::from_millis(500) } else { every };
                tokio::select! {
                    biased;
                    _ = cancel.cancelled() => return None,
                    _ = tokio::time::sleep(wait) => {}
                }
                let (ev, snap) = me.build(&prev, sort, limit);
                Some((ev, (me, snap, false)))
            }
        });
        Ok(stream.boxed())
    }
}
