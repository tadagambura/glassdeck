//! The process module where there is no procfs (Windows), through `sysinfo`:
//! the same list/end methods and list topic. It builds everywhere, so the Linux
//! tests check it too. `start_ticks` is the start time in seconds, which is
//! enough to tell a reused pid apart.

use std::sync::Arc;
use std::time::{Duration, Instant};

use futures::stream::{BoxStream, StreamExt};
use gd_core::{CallCtx, Capability, Host, MethodSpec, Module, RpcError, TopicSpec, async_trait, error};
use serde_json::{Value, json};
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind, Users};
use tokio::sync::Mutex;

use crate::{KILL_GRACE, Sort, TERM_GRACE, limit_of, sort_of};

/// Windows processes that keep the system or the session running.
const PROTECTED: &[&str] = &[
    "system",
    "registry",
    "smss.exe",
    "csrss.exe",
    "wininit.exe",
    "winlogon.exe",
    "services.exe",
    "lsass.exe",
    "svchost.exe",
    "dwm.exe",
    "explorer.exe",
    "fontdrvhost.exe",
    "sihost.exe",
    "ctfmon.exe",
    "memory compression",
    "secure system",
    "lsaiso.exe",
    "glassdeck.exe",
    "glassdeckd.exe",
    "sshd.exe",
];

fn refresh(sys: &mut System) {
    sys.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing().with_cpu().with_memory().with_user(UpdateKind::OnlyIfNotSet),
    );
}

/// The `start_ticks` this module reports for `pid`, if it is running.
pub fn start_ticks(pid: u32) -> Option<u64> {
    let mut sys = System::new();
    sys.refresh_processes(ProcessesToUpdate::Some(&[Pid::from_u32(pid)]), true);
    sys.process(Pid::from_u32(pid)).map(|p| p.start_time())
}

pub struct PortableProcess {
    sys: Arc<Mutex<(System, Users, Option<Instant>)>>,
}

impl Default for PortableProcess {
    fn default() -> Self {
        Self { sys: Arc::new(Mutex::new((System::new(), Users::new_with_refreshed_list(), None))) }
    }
}

fn protected(name: &str, pid: u32) -> bool {
    pid <= 4 || pid == std::process::id() || PROTECTED.contains(&name.to_ascii_lowercase().as_str())
}

/// The list, from a System refreshed at least twice (so CPU use is real).
fn build(sys: &System, users: &Users, sort: Sort, limit: usize) -> Value {
    let cores = sys.cpus().len().max(1) as f64;
    let mut rows: Vec<(f64, u64, String, Value)> = sys
        .processes()
        .values()
        .filter(|p| p.pid().as_u32() > 0)
        .map(|p| {
            let name = p.name().to_string_lossy().to_string();
            let name = if name.is_empty() { format!("pid {}", p.pid()) } else { name };
            let pid = p.pid().as_u32();
            // sysinfo's per-process CPU is of one core; the list shows share of the whole machine
            let cpu = (f64::from(p.cpu_usage()) / cores * 10.0).round() / 10.0;
            let user = p
                .user_id()
                .and_then(|u| users.get_user_by_id(u))
                .map(|u| u.name().to_string())
                .filter(|u| !u.is_empty())
                .unwrap_or_else(|| "system".into());
            let v = json!({
                "pid": pid,
                "start_ticks": p.start_time(),
                "name": name.chars().take(200).collect::<String>(),
                "user": user.chars().take(200).collect::<String>(),
                "cpu_pct": cpu.max(0.0),
                "mem_bytes": p.memory(),
                "threads": p.tasks().map_or(0, |t| t.len()),
                "app_id": null,
                "protected": protected(&name, pid),
            });
            (cpu, p.memory(), name.to_lowercase(), v)
        })
        .collect();
    match sort {
        Sort::Cpu => rows.sort_by(|a, b| b.0.total_cmp(&a.0).then(b.1.cmp(&a.1))),
        Sort::Memory => rows.sort_by_key(|r| std::cmp::Reverse(r.1)),
        Sort::Name => rows.sort_by(|a, b| a.2.cmp(&b.2)),
    }
    let total = rows.len();
    rows.truncate(limit);
    json!({ "processes": rows.into_iter().map(|r| r.3).collect::<Vec<_>>(), "total": total })
}

impl PortableProcess {
    async fn list(&self, params: &Value) -> Value {
        let mut g = self.sys.lock().await;
        let stale = g.2.is_none_or(|t| t.elapsed() > Duration::from_secs(10));
        refresh(&mut g.0);
        if stale {
            tokio::time::sleep(Duration::from_millis(300)).await;
            refresh(&mut g.0);
        }
        g.2 = Some(Instant::now());
        build(&g.0, &g.1, sort_of(params), limit_of(params))
    }

    fn alive(sys: &mut System, pid: u32, start: u64) -> bool {
        sys.refresh_processes(ProcessesToUpdate::Some(&[Pid::from_u32(pid)]), true);
        sys.process(Pid::from_u32(pid)).is_some_and(|p| {
            p.start_time() == start
                && !matches!(p.status(), sysinfo::ProcessStatus::Zombie | sysinfo::ProcessStatus::Dead)
        })
    }

    async fn end(&self, ctx: &CallCtx, params: &Value) -> Result<Value, RpcError> {
        let pid = params.get("pid").and_then(Value::as_u64).and_then(|p| u32::try_from(p).ok());
        let start = params.get("start_ticks").and_then(Value::as_u64);
        let (Some(pid), Some(start)) = (pid, start) else {
            return Err(RpcError::invalid_params("/", "pid and start_ticks are required."));
        };
        let mut sys = System::new();
        if !Self::alive(&mut sys, pid, start) {
            return Err(RpcError::not_found("That process has already ended."));
        }
        let name = sys.process(Pid::from_u32(pid)).map(|p| p.name().to_string_lossy().to_string()).unwrap_or_default();
        if protected(&name, pid) {
            return Err(RpcError::new(
                error::FORBIDDEN,
                format!("{name} keeps the system or your session running, so GlassDeck won't end it."),
            ));
        }
        // a polite end where the platform has one (SIGTERM), then a hard one
        for (grace, force) in [(TERM_GRACE, false), (KILL_GRACE, true)] {
            if let Some(p) = sys.process(Pid::from_u32(pid)) {
                let sent =
                    if force { p.kill() } else { p.kill_with(sysinfo::Signal::Term).unwrap_or_else(|| p.kill()) };
                if !sent {
                    return Err(RpcError::backend(format!("Couldn't end {name}.")));
                }
            }
            let until = Instant::now() + grace;
            while Instant::now() < until {
                if !Self::alive(&mut sys, pid, start) {
                    return Ok(json!({ "how": if force { "killed" } else { "terminated" } }));
                }
                tokio::select! {
                    _ = ctx.cancel.cancelled() => return Err(RpcError::backend("The deck disconnected.")),
                    _ = tokio::time::sleep(Duration::from_millis(100)) => {}
                }
            }
        }
        Err(RpcError::backend(format!("{name} didn't end.")))
    }
}

#[async_trait]
impl Module for PortableProcess {
    fn id(&self) -> &'static str {
        "process"
    }

    async fn probe(&self, _host: &Host) -> Vec<Capability> {
        vec![Capability::available("process.list", 1, &["list", "end"])]
    }

    fn methods(&self) -> &'static [MethodSpec] {
        crate::METHODS
    }

    fn topics(&self) -> &'static [TopicSpec] {
        crate::TOPICS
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
        let mut sys = System::new();
        refresh(&mut sys);
        let users = Users::new_with_refreshed_list();
        let cancel = ctx.cancel.clone();
        let stream = futures::stream::unfold((sys, users, true), move |(mut sys, users, first)| {
            let cancel = cancel.clone();
            async move {
                tokio::select! {
                    biased;
                    _ = cancel.cancelled() => return None,
                    _ = tokio::time::sleep(if first { Duration::from_millis(500) } else { every }) => {}
                }
                refresh(&mut sys);
                let ev = build(&sys, &users, sort, limit);
                Some((ev, (sys, users, false)))
            }
        });
        Ok(stream.boxed())
    }
}
