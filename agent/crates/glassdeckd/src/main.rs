//! `glassdeck`: the GlassDeck agent (`glassdeck run`) and the commands the
//! PC's owner uses to pair decks and manage them.

mod advertise;
mod agent_module;
mod config;
mod control;
mod facts;
mod paths;
mod recorder;
mod uplink;

use std::io::Write as _;
use std::process::ExitCode;
use std::sync::Arc;

use clap::{Parser, Subcommand};
use gd_core::{AuditLog, Host, Module, Router, SchemaStore};
use gd_net::{DeviceStore, Identity, Limits, Pairing, Server};
use serde_json::Value;
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;

use crate::control::Request;
use crate::paths::Paths;

#[derive(Parser)]
#[command(name = "glassdeck", version, about = "GlassDeck: control this PC from a paired deck")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Run the agent (systemd starts this; you rarely run it by hand).
    Run,
    /// Let a new deck pair: shows a one-time code, then asks you to approve.
    Pair {
        /// How long the code stays valid, in minutes (1-15).
        #[arg(long, default_value_t = 5)]
        minutes: u64,
    },
    /// List paired decks, or change what they may do.
    Devices {
        #[command(subcommand)]
        cmd: Option<DevCmd>,
    },
    /// Show whether the agent is running and who is connected.
    Status,
    /// This agent's link to the registry controller (docs/REGISTRY.md).
    Controller {
        #[command(subcommand)]
        cmd: CtlCmd,
    },
}

#[derive(Subcommand)]
enum CtlCmd {
    /// Pair this agent with the controller ("ip:port"), once. Run `glassdeck pair` on the controller first.
    Pair { addr: String },
    /// Forget the controller: no more check-ins.
    Forget,
}

#[derive(Subcommand)]
enum DevCmd {
    /// List paired decks (the default).
    List,
    /// Allow a deck more, e.g. `glassdeck devices grant EliteBook power.shutdown`.
    Grant { who: String, scopes: Vec<String> },
    /// Take permissions away from a deck.
    Ungrant { who: String, scopes: Vec<String> },
    /// Unpair a deck. It is disconnected at once and must pair again.
    Revoke { who: String },
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let rt = match tokio::runtime::Builder::new_multi_thread().enable_all().build() {
        Ok(rt) => rt,
        Err(e) => {
            eprintln!("glassdeck: {e}");
            return ExitCode::FAILURE;
        }
    };
    let paths = Paths::from_env();
    let r = rt.block_on(async {
        match cli.cmd {
            Cmd::Run => run(paths).await,
            Cmd::Pair { minutes } => pair(&paths, minutes).await,
            Cmd::Devices { cmd } => devices(&paths, cmd.unwrap_or(DevCmd::List)).await,
            Cmd::Status => status(&paths).await,
            Cmd::Controller { cmd: CtlCmd::Pair { addr } } => {
                uplink::pair(&paths.state, &paths.host_key(), &addr, &facts::hostname()).await
            }
            Cmd::Controller { cmd: CtlCmd::Forget } => match std::fs::remove_file(uplink::file(&paths.state)) {
                Ok(()) => {
                    println!("Forgot the controller. Restart the agent to stop checking in.");
                    Ok(())
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(e) => Err(e.to_string()),
            },
        }
    });
    match r {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("glassdeck: {e}");
            ExitCode::FAILURE
        }
    }
}

// ------------------------------------------------------------------- the agent

fn schema_store() -> Result<SchemaStore, String> {
    let mut s = SchemaStore::new();
    let bundles = [
        ("agent", agent_module::SCHEMAS),
        ("apps", gd_mod_apps::SCHEMAS),
        ("audio", gd_mod_audio::SCHEMAS),
        ("display", gd_mod_display::SCHEMAS),
        ("media", gd_mod_media::SCHEMAS),
        ("power", gd_mod_power::SCHEMAS),
        ("services", gd_mod_services::SCHEMAS),
        ("hub", gd_mod_hub::SCHEMAS),
        ("net", gd_mod_net::SCHEMAS),
        ("registry", gd_mod_registry::SCHEMAS),
        ("process", gd_mod_process::SCHEMAS),
        ("soundboard", gd_mod_soundboard::SCHEMAS),
        ("system", gd_mod_system::SCHEMAS),
    ];
    for (name, text) in bundles {
        let v: Value = serde_json::from_str(text).map_err(|e| format!("{name} schemas: {e}"))?;
        s.add_bundle(&v).map_err(|e| format!("{name} schemas: {e}"))?;
    }
    Ok(s)
}

/// The plain modules, by id. Each is built only if enabled (`builtins`).
type Ctor = fn(Option<&Value>) -> Arc<dyn Module>;
const BUILTINS: &[(&str, Ctor)] = &[
    ("system", gd_mod_system::module_with),
    ("process", |_| gd_mod_process::module()),
    ("power", |_| gd_mod_power::module()),
    ("services", |_| gd_mod_services::module()),
    ("net", gd_mod_net::module_with),
    ("media", |_| gd_mod_media::module()),
    ("audio", |_| gd_mod_audio::module()),
    ("apps", |_| gd_mod_apps::module()),
    ("soundboard", |_| gd_mod_soundboard::module()),
    ("display", |_| gd_mod_display::module()),
];
/// Modules that read `enabled` themselves (default off) and stay listed as unsupported.
const SELF_SWITCHED: &[&str] = &["hub", "registry"];

/// Which plain modules to build: all, except those with
/// `modules.<id>.enabled = false` in config.json. A disabled module is never
/// constructed or probed, and is absent from hello. Unknown ids are warned about.
fn enabled_builtins(cfg: &serde_json::Map<String, Value>) -> (Vec<&'static str>, Vec<String>) {
    let unknown = cfg
        .keys()
        .filter(|k| !BUILTINS.iter().any(|(id, _)| id == k) && !SELF_SWITCHED.contains(&k.as_str()))
        .cloned()
        .collect();
    let on = BUILTINS
        .iter()
        .map(|(id, _)| *id)
        .filter(|id| cfg.get(*id).and_then(|c| c.get("enabled")).and_then(Value::as_bool) != Some(false))
        .collect();
    (on, unknown)
}

/// The modules this build serves. Others join as their implementations land.
fn modules(
    cfg: &serde_json::Map<String, Value>,
    hub: Arc<gd_mod_hub::HubModule>,
    registry: Arc<dyn Module>,
) -> Vec<Arc<dyn Module>> {
    let (on, unknown) = enabled_builtins(cfg);
    for id in unknown {
        tracing::warn!(module = %id, "config.json names a module this agent doesn't have; ignored");
    }
    let mut out: Vec<Arc<dyn Module>> =
        BUILTINS.iter().filter(|(id, _)| on.contains(id)).map(|(id, make)| make(cfg.get(*id))).collect();
    // off unless config.json turns them on (docs/HUB.md, docs/REGISTRY.md)
    out.push(hub);
    out.push(registry);
    out
}

fn init_logging() {
    let filter = tracing_subscriber::EnvFilter::try_from_env("GLASSDECK_LOG")
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info"));
    let b = tracing_subscriber::fmt().with_env_filter(filter).with_target(false);
    // journald stamps lines itself and shows escape codes raw
    if std::env::var_os("JOURNAL_STREAM").is_some() { b.without_time().with_ansi(false).init() } else { b.init() }
}

async fn run(paths: Paths) -> Result<(), String> {
    init_logging();
    let cfg = config::Config::load_or_create(&paths.config_file())?;
    let identity = Identity::load_or_create(&paths.host_key(), &facts::hostname()).map_err(|e| e.to_string())?;
    let devices = Arc::new(DeviceStore::open(paths.devices()).map_err(|e| e.to_string())?);
    let pairing = Arc::new(Pairing::new());

    #[cfg(unix)]
    let host = {
        let mut host = Host::connect(facts::detect(&cfg.name, None).await, Value::Null).await;
        host.facts = facts::detect(&cfg.name, host.session_bus.as_ref()).await;
        host
    };
    #[cfg(not(unix))]
    let host = Host::without_buses(facts::detect(&cfg.name, None).await, Value::Null);
    let name = host.facts.hostname.clone();

    let blobs = Arc::new(gd_core::blob::MemoryBlobs::new());
    let mut router = Router::new(schema_store()?, AuditLog::new(paths.audit())).with_blobs(blobs.clone());
    // off unless config.json turns it on (docs/HUB.md)
    let hub = gd_mod_hub::hub(paths.state.clone(), cfg.modules.get("hub"));
    let mods =
        modules(&cfg.modules, hub.clone(), gd_mod_registry::module(paths.state.clone(), cfg.modules.get("registry")));
    let mut ids: Vec<String> = mods.iter().map(|m| m.id().to_string()).collect();
    ids.insert(0, "agent".into());
    router.register(Arc::new(agent_module::AgentModule::new(ids.clone()))).map_err(|e| e.to_string())?;
    for m in mods {
        router.register(m).map_err(|e| e.to_string())?;
    }
    // Probe once now: modules set up from the Host here (buses, desktop facts),
    // so calls work even before a deck's first hello. Hello probes again.
    for c in router.capabilities(&host).await {
        match c.note.as_deref() {
            Some(note) => tracing::info!(capability = %c.id, status = ?c.status, %note, "probe"),
            None => tracing::info!(capability = %c.id, status = ?c.status, "probe"),
        }
    }

    #[cfg(unix)]
    let system_bus = host.system_bus.clone();
    #[cfg(not(unix))]
    let system_bus: Option<zbus::Connection> = None; // DNS-SD goes through Avahi on Linux only
    let router = Arc::new(router);
    let my_key = identity.clone();
    let server = Server::new(
        identity,
        Arc::new(host),
        router.clone(),
        devices.clone(),
        pairing.clone(),
        blobs,
        Limits::default(),
    )
    .map_err(|e| e.to_string())?;
    server.set_wake_macs(facts::wake_macs());
    let listen = cfg.listen.clone();
    server.set_lan_addrs(Box::new(move || facts::lan_addrs(&listen)));
    let stop = CancellationToken::new();
    // never blocks: it connects and checks in from its own task (docs/REGISTRY.md §3)
    let _uplink = uplink::start(&paths.state, my_key, router.clone(), stop.clone());
    if hub.enabled() {
        // history is keyed by host id (the fingerprint decks pin), like reporting agents
        tokio::spawn(recorder::run(router.clone(), hub.clone(), server.host_id().to_string(), stop.clone()));
    }

    let mut listening = Vec::new();
    let mut serving = tokio::task::JoinSet::new();
    for addr in &cfg.listen {
        let l = TcpListener::bind(addr).await.map_err(|e| format!("can't listen on {addr}: {e}"))?;
        listening.push(addr.clone());
        serving.spawn(server.clone().serve(l, stop.clone()));
    }

    {
        let ctl = control::bind(&paths.control_socket()).map_err(|e| format!("control socket: {e}"))?;
        let ctx =
            Arc::new(control::Ctx { server: server.clone(), devices, pairing, name: name.clone(), port: cfg.port() });
        tokio::spawn(control::serve(ctl, ctx, stop.clone()));
    }

    if cfg.advertise
        && let Some(bus) = system_bus
    {
        let service = advertise::Service { name, port: cfg.port(), host_id: server.host_id().to_string() };
        advertise::start(bus, service, stop.clone());
    }

    tracing::info!(host_id = %server.host_id(), listen = ?listening, modules = ?ids, "GlassDeck agent ready");
    wait_for_signal().await;
    tracing::info!("stopping");
    stop.cancel();
    let _ = std::fs::remove_file(paths.control_socket());
    // a moment for sessions to close cleanly, and longer only if a module is
    // still letting go (a monitor layout on trial goes back first)
    let (_, released) = tokio::join!(
        tokio::time::sleep(std::time::Duration::from_millis(300)),
        tokio::time::timeout(RELEASE_LIMIT, async { while serving.join_next().await.is_some() {} }),
    );
    if released.is_err() {
        tracing::warn!("stopping before every module had let go");
    }
    Ok(())
}

/// How long stopping may wait for modules to let go of what they hold.
const RELEASE_LIMIT: std::time::Duration = std::time::Duration::from_secs(5);

#[cfg(not(unix))]
async fn wait_for_signal() {
    let _ = tokio::signal::ctrl_c().await;
}

#[cfg(unix)]
async fn wait_for_signal() {
    use tokio::signal::unix::{SignalKind, signal};
    match signal(SignalKind::terminate()) {
        Ok(mut term) => {
            tokio::select! {
                _ = term.recv() => {}
                _ = tokio::signal::ctrl_c() => {}
            }
        }
        Err(_) => {
            let _ = tokio::signal::ctrl_c().await;
        }
    }
}

// ---------------------------------------------------------------- the commands

fn when(ts: i64) -> String {
    time::OffsetDateTime::from_unix_timestamp(ts)
        .ok()
        .and_then(|t| t.format(&time::macros::format_description!("[year]-[month]-[day]")).ok())
        .unwrap_or_else(|| "?".into())
}

fn print_device(d: &Value) {
    let s = |k: &str| d.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    let n = |k: &str| d.get(k).and_then(Value::as_i64);
    let scopes: Vec<&str> = d
        .get("scopes")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    println!("  {}  ({}…)", s("name"), s("id").get(..12).unwrap_or(""));
    println!("    may: {}", scopes.join(" "));
    let seen = n("last_seen").map(when).unwrap_or_else(|| "never".into());
    println!(
        "    paired {}, last seen {}, expires {}",
        n("paired_at").map(when).unwrap_or_default(),
        seen,
        n("expires_at").map(when).unwrap_or_default()
    );
}

async fn devices(paths: &Paths, cmd: DevCmd) -> Result<(), String> {
    let sock = paths.control_socket();
    match cmd {
        DevCmd::List => {
            let v = control::ask(&sock, &Request::Devices).await?;
            let list = v["devices"].as_array().cloned().unwrap_or_default();
            if list.is_empty() {
                println!("No decks are paired. Run `glassdeck pair` to add one.");
            }
            for d in &list {
                print_device(d);
            }
        }
        DevCmd::Grant { who, scopes } | DevCmd::Ungrant { who, scopes } if scopes.is_empty() => {
            return Err(format!("say which permissions, e.g. `glassdeck devices grant {who} power.shutdown`"));
        }
        DevCmd::Grant { who, scopes } => {
            print_device(&control::ask(&sock, &Request::Grant { who, scopes }).await?["device"])
        }
        DevCmd::Ungrant { who, scopes } => {
            print_device(&control::ask(&sock, &Request::Ungrant { who, scopes }).await?["device"])
        }
        DevCmd::Revoke { who } => {
            let v = control::ask(&sock, &Request::Revoke { who }).await?;
            println!(
                "Unpaired {}. It was disconnected and must pair again.",
                v["device"]["name"].as_str().unwrap_or("?")
            );
        }
    }
    Ok(())
}

async fn status(paths: &Paths) -> Result<(), String> {
    let v = control::ask(&paths.control_socket(), &Request::Status).await?;
    println!("GlassDeck agent is running on {} (port {}).", v["name"].as_str().unwrap_or("?"), v["port"]);
    println!("  host id {}", v["host_id"].as_str().unwrap_or("?"));
    println!("  {} paired deck(s), {} connected session(s)", v["devices"], v["sessions"]);
    if v["pairing_open"] == Value::Bool(true) {
        println!("  a pairing window is open");
    }
    Ok(())
}

async fn read_line() -> String {
    tokio::task::spawn_blocking(|| {
        let mut s = String::new();
        let _ = std::io::stdin().read_line(&mut s);
        s
    })
    .await
    .unwrap_or_default()
}

async fn pair(paths: &Paths, minutes: u64) -> Result<(), String> {
    let mut c = control::Conn::open(&paths.control_socket(), &Request::Pair { minutes }).await?;
    loop {
        let Some(ev) = c.next().await? else { return Err("The agent closed the connection.".into()) };
        if ev.get("ok") == Some(&Value::Bool(false)) {
            return Err(ev["error"].as_str().unwrap_or("failed").into());
        }
        match ev["event"].as_str().unwrap_or("") {
            "open" => {
                let code = ev["code"].as_str().unwrap_or("??????");
                println!();
                println!("  Pairing code:  {} {}", &code[..3.min(code.len())], &code[3.min(code.len())..]);
                println!();
                println!(
                    "  On the deck, add this PC ({}, port {}) and type the code.",
                    ev["name"].as_str().unwrap_or("?"),
                    ev["port"]
                );
                println!(
                    "  The code works for {} minutes. Press Ctrl-C to stop.",
                    ev["expires_in_s"].as_u64().unwrap_or(0) / 60
                );
            }
            "request" => {
                let words: Vec<&str> =
                    ev["words"].as_array().map(|a| a.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
                println!();
                println!("  \"{}\" wants to pair.", ev["name"].as_str().unwrap_or("?"));
                println!("  The deck should show these words:  {}", words.join("  ").to_uppercase());
                print!("  Do they match, and do you want to pair it? [y/N] ");
                let _ = std::io::stdout().flush();
                let yes = matches!(read_line().await.trim().to_ascii_lowercase().as_str(), "y" | "yes");
                c.send(&serde_json::json!({ "approve": yes })).await?;
            }
            "refused" => println!("  Not paired. The code still works for another try."),
            "paired" => {
                println!();
                println!("  Paired. It may:");
                print_device(&ev["device"]);
                println!("  Allow more with `glassdeck devices grant <name> <permission>`.");
                return Ok(());
            }
            "closed" => return Err(ev["reason"].as_str().unwrap_or("Pairing closed.").into()),
            _ => {}
        }
    }
}

#[cfg(test)]
mod module_switch_tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn disabled_modules_are_left_out_and_unknown_ids_reported() {
        let cfg: serde_json::Map<String, Value> = serde_json::from_value(serde_json::json!({
            "audio": { "enabled": false }, "display": { "enabled": false }, "net": { "enabled": true },
            "hub": { "enabled": true }, "nope": {}
        }))
        .unwrap();
        let (on, unknown) = enabled_builtins(&cfg);
        assert!(!on.contains(&"audio") && !on.contains(&"display"));
        assert!(on.contains(&"net") && on.contains(&"system") && on.contains(&"soundboard"));
        assert_eq!(unknown, vec!["nope".to_string()]);
        let (all, none) = enabled_builtins(&serde_json::Map::new());
        assert_eq!(all.len(), BUILTINS.len());
        assert!(none.is_empty());
    }
}
