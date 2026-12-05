//! The local control socket: how `glassdeck pair` and `glassdeck devices`
//! talk to the running agent. Newline-delimited JSON. On Unix it's a socket in
//! `$XDG_RUNTIME_DIR/glassdeck` (0700), and only processes of the agent's own
//! user are served (checked with SO_PEERCRED). On Windows it's a named pipe,
//! `\\.\pipe\glassdeck-control-<user>`, that refuses remote clients; the
//! pipe's default DACL lets other users only read, so they can't send a request.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use gd_net::{DeviceStore, Pairing, Server};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
#[cfg(unix)]
use tokio::net::{UnixListener, UnixStream};
use tokio_util::sync::CancellationToken;

type Rd = Box<dyn AsyncRead + Send + Unpin>;
type Wr = Box<dyn AsyncWrite + Send + Unpin>;
type Lines = tokio::io::Lines<BufReader<Rd>>;

pub struct Ctx {
    pub server: Arc<Server>,
    pub devices: Arc<DeviceStore>,
    pub pairing: Arc<Pairing>,
    pub name: String,
    pub port: u16,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum Request {
    Status,
    Devices,
    Grant {
        who: String,
        scopes: Vec<String>,
    },
    Ungrant {
        who: String,
        scopes: Vec<String>,
    },
    Revoke {
        who: String,
    },
    /// Opens the pairing window; the connection then carries the pairing dialogue.
    Pair {
        minutes: u64,
    },
}

#[cfg(unix)]
pub fn own_uid() -> Option<u32> {
    std::os::unix::fs::MetadataExt::uid(&std::fs::metadata("/proc/self").ok()?).into()
}

#[cfg(unix)]
/// Binds the socket, replacing a stale one, in a directory only we can enter.
pub fn bind(path: &Path) -> std::io::Result<UnixListener> {
    use std::os::unix::fs::PermissionsExt;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }
    if path.exists() {
        std::fs::remove_file(path)?;
    }
    let l = UnixListener::bind(path)?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    Ok(l)
}

#[cfg(unix)]
pub async fn serve(listener: UnixListener, ctx: Arc<Ctx>, stop: CancellationToken) {
    let me = own_uid();
    loop {
        let conn = tokio::select! {
            _ = stop.cancelled() => break,
            c = listener.accept() => c,
        };
        let Ok((stream, _)) = conn else { continue };
        let peer = stream.peer_cred().ok().map(|c| c.uid());
        if peer.is_none() || peer != me {
            tracing::warn!(?peer, "control socket: refused another user's connection");
            continue;
        }
        let ctx = ctx.clone();
        let (r, w) = stream.into_split();
        tokio::spawn(async move {
            if let Err(e) = handle(Box::new(r), Box::new(w), &ctx).await {
                tracing::debug!(error = %e, "control connection ended");
            }
        });
    }
}

/// The pipe name for this user (the agent and the CLI run as the same user).
#[cfg(windows)]
pub fn pipe_name() -> String {
    let user: String = std::env::var("USERNAME")
        .unwrap_or_default()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .collect();
    format!(r"\\.\pipe\glassdeck-control-{}", if user.is_empty() { "user" } else { &user })
}

#[cfg(windows)]
fn pipe_server(first: bool) -> std::io::Result<tokio::net::windows::named_pipe::NamedPipeServer> {
    tokio::net::windows::named_pipe::ServerOptions::new()
        .first_pipe_instance(first)
        .reject_remote_clients(true)
        .create(pipe_name())
}

/// Creates the first pipe instance; fails if another agent already serves it.
#[cfg(windows)]
pub fn bind(_path: &Path) -> std::io::Result<tokio::net::windows::named_pipe::NamedPipeServer> {
    pipe_server(true)
}

#[cfg(windows)]
pub async fn serve(
    mut server: tokio::net::windows::named_pipe::NamedPipeServer,
    ctx: Arc<Ctx>,
    stop: CancellationToken,
) {
    loop {
        tokio::select! {
            _ = stop.cancelled() => break,
            c = server.connect() => if c.is_err() { continue },
        }
        let next = match pipe_server(false) {
            Ok(n) => n,
            Err(e) => {
                tracing::warn!(error = %e, "control pipe: can't make the next instance");
                break;
            }
        };
        let conn = std::mem::replace(&mut server, next);
        let ctx = ctx.clone();
        tokio::spawn(async move {
            let (r, w) = tokio::io::split(conn);
            if let Err(e) = handle(Box::new(r), Box::new(w), &ctx).await {
                tracing::debug!(error = %e, "control connection ended");
            }
        });
    }
}

async fn send(w: &mut (impl AsyncWriteExt + Unpin), v: &Value) -> std::io::Result<()> {
    let mut line = v.to_string();
    line.push('\n');
    w.write_all(line.as_bytes()).await
}

fn err(e: impl std::fmt::Display) -> Value {
    json!({ "ok": false, "error": e.to_string() })
}

async fn handle(r: Rd, mut w: Wr, ctx: &Ctx) -> std::io::Result<()> {
    let mut lines: Lines = BufReader::new(r).lines();
    let Some(line) = lines.next_line().await? else { return Ok(()) };
    let req: Request = match serde_json::from_str(&line) {
        Ok(r) => r,
        Err(e) => return send(&mut w, &err(format!("bad request: {e}"))).await,
    };
    let reply = match req {
        Request::Status => json!({
            "ok": true,
            "name": ctx.name,
            "host_id": ctx.server.host_id(),
            "port": ctx.port,
            "sessions": ctx.server.session_count(),
            "devices": ctx.devices.list().len(),
            "pairing_open": ctx.pairing.is_open(),
        }),
        Request::Devices => json!({ "ok": true, "devices": ctx.devices.list() }),
        Request::Grant { who, scopes } => {
            match ctx.devices.resolve(&who).and_then(|id| ctx.devices.grant(&id, &scopes)) {
                Ok(d) => json!({ "ok": true, "device": d }),
                Err(e) => err(e),
            }
        }
        Request::Ungrant { who, scopes } => {
            match ctx.devices.resolve(&who).and_then(|id| ctx.devices.ungrant(&id, &scopes)) {
                Ok(d) => json!({ "ok": true, "device": d }),
                Err(e) => err(e),
            }
        }
        Request::Revoke { who } => match ctx.devices.resolve(&who).and_then(|id| ctx.devices.revoke(&id)) {
            Ok(d) => {
                ctx.server.disconnect_device(&d.id);
                json!({ "ok": true, "device": d })
            }
            Err(e) => err(e),
        },
        Request::Pair { minutes } => return pair(&mut lines, &mut w, ctx, minutes).await,
    };
    send(&mut w, &reply).await
}

#[derive(Deserialize)]
struct Answer {
    approve: bool,
}

async fn pair(lines: &mut Lines, w: &mut Wr, ctx: &Ctx, minutes: u64) -> std::io::Result<()> {
    let ttl = Duration::from_secs(minutes.clamp(1, 15) * 60);
    let mut window = ctx.pairing.open(ttl);
    send(
        w,
        &json!({ "ok": true, "event": "open", "code": window.code, "expires_in_s": ttl.as_secs(),
                 "host_id": ctx.server.host_id(), "name": ctx.name, "port": ctx.port }),
    )
    .await?;
    let deadline = tokio::time::Instant::now() + ttl;
    let result = loop {
        let req = tokio::select! {
            r = window.requests.recv() => r,
            _ = tokio::time::sleep_until(deadline) => break json!({ "event": "closed", "reason": "The pairing window timed out." }),
            // the person pressed Ctrl-C: the dropped window closes pairing
            l = lines.next_line() => match l {
                Ok(None) | Err(_) => break json!({ "event": "closed", "reason": "cancelled" }),
                Ok(Some(_)) => continue,
            },
        };
        let Some(req) = req else {
            break json!({ "event": "closed", "reason": "Pairing closed (too many wrong codes)." });
        };
        send(w, &json!({ "event": "request", "name": req.name, "device_id": req.device_id, "words": req.words }))
            .await?;
        let approve = match tokio::time::timeout(Duration::from_secs(110), lines.next_line()).await {
            Ok(Ok(Some(l))) => serde_json::from_str::<Answer>(&l).map(|a| a.approve).unwrap_or(false),
            _ => false,
        };
        let id = req.device_id.clone();
        let _ = req.answer.send(approve);
        if !approve {
            send(w, &json!({ "event": "refused", "name": req.name })).await?;
            continue;
        }
        // the server stores the device and tells the deck; wait to see it land
        let mut stored = None;
        for _ in 0..50 {
            if let Some(d) = ctx.devices.get(&id) {
                stored = Some(d);
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        break match stored {
            Some(d) => json!({ "event": "paired", "device": d }),
            None => json!({ "event": "closed", "reason": "The deck went away before pairing finished." }),
        };
    };
    drop(window);
    ctx.pairing.close();
    send(w, &result).await
}

// ------------------------------------------------------------------ client side

pub struct Conn {
    lines: Lines,
    w: Wr,
}

impl Conn {
    #[cfg(unix)]
    async fn connect(path: &Path) -> Result<(Rd, Wr), String> {
        let s = UnixStream::connect(path).await.map_err(|e| {
            format!(
                "Can't reach the GlassDeck agent ({e}). Is it running? Try: systemctl --user status glassdeck\n(socket: {})",
                path.display()
            )
        })?;
        let (r, w) = s.into_split();
        Ok((Box::new(r), Box::new(w)))
    }

    #[cfg(windows)]
    async fn connect(_path: &Path) -> Result<(Rd, Wr), String> {
        // the agent makes a new instance after each client; wait briefly if all are busy
        let name = pipe_name();
        for _ in 0..50 {
            match tokio::net::windows::named_pipe::ClientOptions::new().open(&name) {
                Ok(c) => {
                    let (r, w) = tokio::io::split(c);
                    return Ok((Box::new(r), Box::new(w)));
                }
                Err(e) if e.raw_os_error() == Some(231) => tokio::time::sleep(Duration::from_millis(50)).await, // ERROR_PIPE_BUSY
                Err(e) => return Err(format!("Can't reach the GlassDeck agent ({e}). Is it running?\n(pipe: {name})")),
            }
        }
        Err("The GlassDeck agent is busy; try again.".into())
    }

    #[cfg(not(any(unix, windows)))]
    async fn connect(_path: &Path) -> Result<(Rd, Wr), String> {
        Err("No control channel on this system.".into())
    }

    pub async fn open(path: &Path, req: &Request) -> Result<Self, String> {
        let (r, w) = Self::connect(path).await?;
        let mut c = Self { lines: BufReader::new(r).lines(), w };
        let v = serde_json::to_value(req).map_err(|e| e.to_string())?;
        send(&mut c.w, &v).await.map_err(|e| e.to_string())?;
        Ok(c)
    }

    pub async fn next(&mut self) -> Result<Option<Value>, String> {
        match self.lines.next_line().await.map_err(|e| e.to_string())? {
            Some(l) => serde_json::from_str(&l).map(Some).map_err(|e| e.to_string()),
            None => Ok(None),
        }
    }

    pub async fn send(&mut self, v: &Value) -> Result<(), String> {
        send(&mut self.w, v).await.map_err(|e| e.to_string())
    }
}

/// One request, one reply.
pub async fn ask(path: &Path, req: &Request) -> Result<Value, String> {
    let mut c = Conn::open(path, req).await?;
    let v = c.next().await?.ok_or("The agent closed the connection.")?;
    if v.get("ok") == Some(&Value::Bool(false)) {
        return Err(v.get("error").and_then(Value::as_str).unwrap_or("failed").to_string());
    }
    Ok(v)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn requests_have_a_stable_wire_form() {
        let v = serde_json::to_value(Request::Grant { who: "Elite".into(), scopes: vec!["power.shutdown".into()] })
            .unwrap();
        assert_eq!(v, json!({ "cmd": "grant", "who": "Elite", "scopes": ["power.shutdown"] }));
        assert_eq!(serde_json::to_value(Request::Status).unwrap(), json!({ "cmd": "status" }));
    }
}
