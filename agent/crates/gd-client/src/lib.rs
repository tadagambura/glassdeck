//! The deck's side of GlassDeck protocol v1 (docs/PROTOCOL.md §2, §4, §5).
//!
//! [`pair`] runs the one-time-code pairing and returns the host's pinned id.
//! [`Client::connect`] then opens a mutual-TLS WebSocket that only that host
//! can answer, and offers [`Client::call`] and [`Client::subscribe`].

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::{SinkExt, StreamExt};
use gd_core::RpcError;
use gd_net::Identity;
use gd_net::pairing::{self, PairMsg};
use gd_net::tls::{PinnedServerKey, client_config};
use rustls_pki_types::ServerName;
use serde_json::{Value, json};
use tokio::net::TcpStream;
use tokio::sync::{mpsc, oneshot};
use tokio_rustls::TlsConnector;
use tokio_rustls::client::TlsStream;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderValue;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::tungstenite::{self, Message};
use tokio_util::sync::CancellationToken;

pub use gd_net::server::{STREAM_SUBPROTOCOL, SUBPROTOCOL};

type Ws = WebSocketStream<TlsStream<TcpStream>>;

#[derive(Debug, thiserror::Error)]
pub enum ClientError {
    /// The PC answered with an error.
    #[error("{0}")]
    Rpc(#[from] RpcError),
    /// Couldn't reach the PC, or it isn't the pinned one.
    #[error("{0}")]
    Connect(String),
    /// The PC refused the connection (not paired, no pairing window, …).
    #[error("{0}")]
    Refused(String),
    /// Pairing failed (wrong code, not approved, …).
    #[error("{0}")]
    Pairing(String),
    #[error("The connection to the PC closed.")]
    Closed,
}

/// A host after pairing: what the deck must remember.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PairedHost {
    pub id: String,
    pub name: String,
    pub addr: String,
}

const MAX_MESSAGE: usize = 64 * 1024;
/// Video streams carry whole encoded frames: a 1080p key frame of a busy
/// screen is well over 64 KiB (128 KB measured on the i7 right after the
/// Extra Display showed the wallpaper), and a larger message ended the stream.
pub const MAX_STREAM_MESSAGE: usize = 8 * 1024 * 1024;

async fn tls_connect(
    addr: &str,
    identity: &Identity,
    verifier: Arc<PinnedServerKey>,
) -> Result<TlsStream<TcpStream>, ClientError> {
    let cfg = client_config(identity, verifier).map_err(|e| ClientError::Connect(e.to_string()))?;
    let tcp = tokio::time::timeout(Duration::from_secs(8), TcpStream::connect(addr))
        .await
        .map_err(|_| ClientError::Connect(format!("No answer from {addr}.")))?
        .map_err(|e| ClientError::Connect(format!("Can't reach {addr}: {e}")))?;
    let _ = tcp.set_nodelay(true);
    let name = ServerName::try_from("glassdeck.invalid").map_err(|e| ClientError::Connect(e.to_string()))?;
    TlsConnector::from(cfg)
        .connect(name, tcp)
        .await
        .map_err(|e| ClientError::Connect(format!("Secure connection to {addr} failed: {e}")))
}

async fn open(
    addr: &str,
    path: &str,
    proto: &str,
    identity: &Identity,
    verifier: Arc<PinnedServerKey>,
) -> Result<Ws, ClientError> {
    let tls = tls_connect(addr, identity, verifier).await?;
    let mut req =
        format!("wss://{addr}{path}").into_client_request().map_err(|e| ClientError::Connect(e.to_string()))?;
    req.headers_mut().insert(
        "sec-websocket-protocol",
        HeaderValue::from_str(proto).map_err(|e| ClientError::Connect(e.to_string()))?,
    );
    let max = if proto == STREAM_SUBPROTOCOL { MAX_STREAM_MESSAGE } else { MAX_MESSAGE };
    let wcfg = WebSocketConfig::default().max_message_size(Some(max)).max_frame_size(Some(max));
    match tokio_tungstenite::client_async_with_config(req, tls, Some(wcfg)).await {
        Ok((ws, _)) => Ok(ws),
        Err(tungstenite::Error::Http(resp)) => {
            let body = resp.body().as_ref().map(|b| String::from_utf8_lossy(b).to_string()).unwrap_or_default();
            Err(ClientError::Refused(if body.is_empty() {
                format!("The PC refused ({}).", resp.status())
            } else {
                body
            }))
        }
        Err(e) => Err(ClientError::Connect(e.to_string())),
    }
}

async fn send(ws: &mut Ws, m: &PairMsg) -> Result<(), ClientError> {
    let t = serde_json::to_string(m).map_err(|e| ClientError::Pairing(e.to_string()))?;
    ws.send(Message::Text(t.into())).await.map_err(|_| ClientError::Closed)
}

async fn recv(ws: &mut Ws, wait: Duration) -> Result<PairMsg, ClientError> {
    loop {
        match tokio::time::timeout(wait, ws.next()).await {
            Ok(Some(Ok(Message::Text(t)))) => {
                let m: PairMsg = serde_json::from_str(t.as_str())
                    .map_err(|_| ClientError::Pairing("Bad reply from the PC.".into()))?;
                if let PairMsg::Fail { reason } = m {
                    return Err(ClientError::Pairing(reason));
                }
                return Ok(m);
            }
            Ok(Some(Ok(Message::Ping(_) | Message::Pong(_)))) => continue,
            Ok(_) => return Err(ClientError::Closed),
            Err(_) => return Err(ClientError::Pairing("The PC stopped answering.".into())),
        }
    }
}

/// Pairs with the host at `addr` ("ip:port") using the code it shows.
///
/// `confirm_words` gets the four words; show them and resolve to whether the
/// person says they match the PC's (it may wait on the UI). The host's owner must also approve on the
/// PC, so this can wait up to two minutes after the words appear.
pub async fn pair(
    addr: &str,
    code: &str,
    device_name: &str,
    identity: &Identity,
    confirm_words: impl AsyncFnOnce([String; 4]) -> bool,
) -> Result<PairedHost, ClientError> {
    let code = code.trim();
    if code.len() != 6 || !code.bytes().all(|b| b.is_ascii_digit()) {
        return Err(ClientError::Pairing("The code is 6 digits.".into()));
    }
    let verifier = PinnedServerKey::unpinned();
    let mut ws = open(addr, "/v1/pair", pairing::SUBPROTOCOL, identity, verifier.clone()).await?;
    let host_id = verifier.seen().ok_or_else(|| ClientError::Connect("No server key seen.".into()))?;
    let step = Duration::from_secs(30);

    let (state, msg_a) = pairing::deck_start(code);
    send(&mut ws, &PairMsg::Start { name: device_name.to_string(), spake: pairing::encode(&msg_a) }).await?;
    let PairMsg::Spake { spake } = recv(&mut ws, step).await? else {
        return Err(ClientError::Pairing("Unexpected reply from the PC.".into()));
    };
    let msg_b = pairing::decode(&spake).ok_or_else(|| ClientError::Pairing("Bad reply from the PC.".into()))?;
    let key = state.finish(&msg_b).map_err(|_| ClientError::Pairing("Bad reply from the PC.".into()))?;
    send(&mut ws, &PairMsg::Confirm { mac: pairing::proof(&key, b"deck", identity.id(), &host_id) }).await?;
    let PairMsg::Confirm { mac } = recv(&mut ws, step).await? else {
        return Err(ClientError::Pairing("Unexpected reply from the PC.".into()));
    };
    if !pairing::check_proof(&key, b"host", &host_id, identity.id(), &mac) {
        return Err(ClientError::Pairing("The PC couldn't prove it knows the code. Pairing stopped.".into()));
    }
    if !confirm_words(pairing::words(&host_id, identity.id())).await {
        let _ = send(&mut ws, &PairMsg::Fail { reason: "The words didn't match on the deck.".into() }).await;
        return Err(ClientError::Pairing("Stopped: the words didn't match.".into()));
    }
    send(&mut ws, &PairMsg::WordsMatch).await?;
    let PairMsg::Done { host_id: said, host_name } = recv(&mut ws, Duration::from_secs(150)).await? else {
        return Err(ClientError::Pairing("Unexpected reply from the PC.".into()));
    };
    if said != host_id {
        return Err(ClientError::Pairing("The PC's key changed during pairing. Stopped.".into()));
    }
    let _ = ws.close(None).await;
    Ok(PairedHost { id: host_id, name: host_name, addr: addr.to_string() })
}

#[derive(Debug, Clone)]
pub struct Options {
    /// How often to ping. The host closes sessions that are quiet for 15 s.
    pub ping_every: Duration,
    /// A ping unanswered for this long ends the session. Without it, a session
    /// cut off silently (the laptop slept or changed network, the PC went to
    /// sleep) looks open until TCP gives up, which can take many minutes.
    pub ping_timeout: Duration,
    pub call_timeout: Duration,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            ping_every: Duration::from_secs(5),
            ping_timeout: Duration::from_secs(15),
            call_timeout: Duration::from_secs(35),
        }
    }
}

type Pending = HashMap<u64, (oneshot::Sender<Result<Value, RpcError>>, Option<mpsc::Sender<Value>>)>;

/// A live session with one paired host.
pub struct Client {
    tx: mpsc::Sender<Message>,
    pending: Arc<Mutex<Pending>>,
    subs: Arc<Mutex<HashMap<String, mpsc::Sender<Value>>>>,
    next_id: AtomicU64,
    closed: CancellationToken,
    opts: Options,
    host: PairedHost,
    identity: Identity,
}

/// An open stream: binary messages from the PC, text messages to it.
pub struct Stream {
    pub messages: mpsc::Receiver<Vec<u8>>,
    pub input: mpsc::Sender<String>,
    pub closed: CancellationToken,
}

impl Stream {
    pub fn close(&self) {
        self.closed.cancel();
    }
}

/// Events from one subscription. `None` from `next()` means it ended.
pub struct Subscription {
    pub id: String,
    pub events: mpsc::Receiver<Value>,
}

impl Client {
    /// Connects to `host` and refuses anything but its pinned key.
    pub async fn connect(host: &PairedHost, identity: &Identity, opts: Options) -> Result<Arc<Self>, ClientError> {
        let ws = open(&host.addr, "/v1/ws", SUBPROTOCOL, identity, PinnedServerKey::pinned(&host.id)).await?;
        let (mut sink, mut stream) = ws.split();
        let (tx, mut rx) = mpsc::channel::<Message>(256);
        let closed = CancellationToken::new();
        let client = Arc::new(Self {
            tx,
            pending: Arc::new(Mutex::new(HashMap::new())),
            subs: Arc::new(Mutex::new(HashMap::new())),
            next_id: AtomicU64::new(1),
            closed: closed.clone(),
            opts,
            host: host.clone(),
            identity: identity.clone(),
        });

        let c1 = closed.clone();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = c1.cancelled() => break,
                    m = rx.recv() => match m {
                        Some(m) => if sink.send(m).await.is_err() { break },
                        None => break,
                    }
                }
            }
            let _ = sink.close().await;
            c1.cancel();
        });

        let (pending, subs, c2) = (client.pending.clone(), client.subs.clone(), closed.clone());
        tokio::spawn(async move {
            while let Some(Ok(m)) = tokio::select! { m = stream.next() => m, _ = c2.cancelled() => None } {
                match m {
                    Message::Text(t) => dispatch(t.as_str(), &pending, &subs).await,
                    Message::Close(_) => break,
                    _ => {}
                }
            }
            c2.cancel();
            // fail every waiting call; end every subscription
            if let Ok(mut p) = pending.lock() {
                for (_, (tx, _)) in p.drain() {
                    let _ = tx.send(Err(RpcError::backend("The connection to the PC closed.")));
                }
            }
            if let Ok(mut s) = subs.lock() {
                s.clear();
            }
        });

        let weak = Arc::downgrade(&client);
        let every = client.opts.ping_every;
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(every).await;
                let Some(c) = weak.upgrade() else { break };
                if c.closed.is_cancelled() {
                    break;
                }
                if !c.check(c.opts.ping_timeout).await {
                    break;
                }
            }
        });
        Ok(client)
    }

    /// Fires when the session ends (the PC closed it, the network dropped, or [`Client::close`]).
    pub fn closed(&self) -> CancellationToken {
        self.closed.clone()
    }

    pub fn close(&self) {
        self.closed.cancel();
    }

    /// The address this session was opened at.
    pub fn addr(&self) -> &str {
        &self.host.addr
    }

    /// Whether the PC still answers on this session, asked with one ping. No
    /// answer within `wait` closes the session; an answer leaves it alone.
    pub async fn check(&self, wait: Duration) -> bool {
        match tokio::time::timeout(wait, self.call("session.ping", json!({}))).await {
            // any reply counts, a refusal (rate limited) too
            Ok(Ok(_) | Err(ClientError::Rpc(_))) if !self.closed.is_cancelled() => true,
            _ => {
                self.close();
                false
            }
        }
    }

    async fn request(
        &self,
        method: &str,
        params: Value,
        sub: Option<mpsc::Sender<Value>>,
    ) -> Result<Value, ClientError> {
        if self.closed.is_cancelled() {
            return Err(ClientError::Closed);
        }
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        if let Ok(mut p) = self.pending.lock() {
            p.insert(id, (tx, sub));
        }
        let msg = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
        if self.tx.send(Message::Text(msg.to_string().into())).await.is_err() {
            return Err(ClientError::Closed);
        }
        let r = tokio::time::timeout(self.opts.call_timeout, rx).await;
        if let Ok(mut p) = self.pending.lock() {
            p.remove(&id);
        }
        match r {
            // the session ended before the PC answered: not a refusal by the PC
            Ok(Ok(Err(_))) if self.closed.is_cancelled() => Err(ClientError::Closed),
            Ok(Ok(r)) => r.map_err(ClientError::Rpc),
            Ok(Err(_)) => Err(ClientError::Closed),
            Err(_) => Err(ClientError::Connect("The PC didn't answer in time.".into())),
        }
    }

    /// Calls a method. Destructive methods first fail with `confirm_required`;
    /// ask the person, then call again with `"$confirm": <token>` in params.
    pub async fn call(&self, method: &str, params: Value) -> Result<Value, ClientError> {
        self.request(method, params, None).await
    }

    pub async fn hello(&self) -> Result<Value, ClientError> {
        self.call("session.hello", json!({})).await
    }

    pub async fn subscribe(&self, topic: &str, params: Value) -> Result<Subscription, ClientError> {
        let (tx, rx) = mpsc::channel(64);
        let r = self.request("session.subscribe", json!({ "topic": topic, "params": params }), Some(tx)).await?;
        let id = r.get("sub").and_then(Value::as_str).unwrap_or_default().to_string();
        Ok(Subscription { id, events: rx })
    }

    pub async fn unsubscribe(&self, sub: &str) -> Result<(), ClientError> {
        if let Ok(mut s) = self.subs.lock() {
            s.remove(sub);
        }
        self.call("session.unsubscribe", json!({ "sub": sub })).await.map(|_| ())
    }
}

/// Largest blob the deck will download.
pub const MAX_BLOB: usize = 32 * 1024 * 1024;

impl Client {
    async fn blob_request(&self, method: &str, path: &str, body: &[u8]) -> Result<(u16, String, Vec<u8>), ClientError> {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        if !path.starts_with("/v1/blob/") || path.contains(['\r', '\n', ' ']) {
            return Err(ClientError::Connect("Not a blob link.".into()));
        }
        let mut tls = tls_connect(&self.host.addr, &self.identity, PinnedServerKey::pinned(&self.host.id)).await?;
        let head = format!(
            "{method} {path} HTTP/1.1\r\nHost: glassdeck\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        );
        let io = |e: std::io::Error| ClientError::Connect(e.to_string());
        tls.write_all(head.as_bytes()).await.map_err(io)?;
        tls.write_all(body).await.map_err(io)?;
        tls.flush().await.map_err(io)?;
        let mut buf = Vec::new();
        let mut limited = (&mut tls).take((MAX_BLOB + 16 * 1024) as u64);
        let read = limited.read_to_end(&mut buf);
        match tokio::time::timeout(self.opts.call_timeout, read).await {
            Ok(Ok(_)) => {}
            // a peer closing without close_notify is reported as an error; Content-Length is checked below
            Ok(Err(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => {}
            Ok(Err(e)) => return Err(io(e)),
            Err(_) => return Err(ClientError::Connect("The PC didn't answer in time.".into())),
        }
        let mut headers = [httparse::EMPTY_HEADER; 16];
        let mut resp = httparse::Response::new(&mut headers);
        let Ok(httparse::Status::Complete(len)) = resp.parse(&buf) else {
            return Err(ClientError::Connect("Bad reply from the PC.".into()));
        };
        let status = resp.code.unwrap_or(0);
        let header = |n: &str| {
            resp.headers.iter().find(|h| h.name.eq_ignore_ascii_case(n)).and_then(|h| std::str::from_utf8(h.value).ok())
        };
        let mime = header("content-type").unwrap_or("application/octet-stream").to_string();
        let declared = header("content-length").and_then(|v| v.trim().parse::<usize>().ok());
        let body = buf[len..].to_vec();
        if declared.is_some_and(|cl| cl != body.len()) {
            return Err(ClientError::Connect("The download was cut short.".into()));
        }
        Ok((status, mime, body))
    }

    /// Downloads a blob a method offered (its `path`). Returns (mime type, bytes).
    pub async fn get_blob(&self, path: &str) -> Result<(String, Vec<u8>), ClientError> {
        let (status, mime, body) = self.blob_request("GET", path, b"").await?;
        if status != 200 {
            return Err(ClientError::Refused(String::from_utf8_lossy(&body).into_owned()));
        }
        Ok((mime, body))
    }

    /// Opens a stream a method returned (`/v1/stream/<token>`, docs/DISPLAY.md §2).
    pub async fn open_stream(&self, path: &str) -> Result<Stream, ClientError> {
        if !path.starts_with("/v1/stream/") || path.contains(['\r', '\n', ' ']) {
            return Err(ClientError::Connect("Not a stream link.".into()));
        }
        let ws =
            open(&self.host.addr, path, STREAM_SUBPROTOCOL, &self.identity, PinnedServerKey::pinned(&self.host.id))
                .await?;
        let (mut sink, mut source) = ws.split();
        let (msg_tx, msg_rx) = mpsc::channel::<Vec<u8>>(8);
        let (in_tx, mut in_rx) = mpsc::channel::<String>(64);
        let closed = CancellationToken::new();
        let c = closed.clone();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = c.cancelled() => break,
                    m = in_rx.recv() => match m {
                        Some(t) => if sink.send(Message::Text(t.into())).await.is_err() { break },
                        None => break,
                    }
                }
            }
            let _ = sink.close().await;
            c.cancel();
        });
        let c = closed.clone();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = c.cancelled() => break,
                    m = source.next() => match m {
                        Some(Ok(Message::Binary(b))) => if msg_tx.send(b.to_vec()).await.is_err() { break },
                        Some(Ok(Message::Close(_))) | Some(Err(_)) | None => break,
                        Some(Ok(_)) => {}
                    }
                }
            }
            c.cancel();
        });
        Ok(Stream { messages: msg_rx, input: in_tx, closed })
    }

    /// Uploads `data` to a path a method gave for it.
    pub async fn put_blob(&self, path: &str, data: &[u8]) -> Result<(), ClientError> {
        let (status, _, body) = self.blob_request("PUT", path, data).await?;
        if status != 204 && status != 200 {
            return Err(ClientError::Refused(String::from_utf8_lossy(&body).into_owned()));
        }
        Ok(())
    }
}

async fn dispatch(text: &str, pending: &Mutex<Pending>, subs: &Mutex<HashMap<String, mpsc::Sender<Value>>>) {
    let Ok(v) = serde_json::from_str::<Value>(text) else { return };
    if v.get("method").and_then(Value::as_str) == Some("event") {
        let p = &v["params"];
        let Some(sub) = p.get("sub").and_then(Value::as_str) else { return };
        let target = subs.lock().ok().and_then(|s| s.get(sub).cloned());
        if let Some(tx) = target {
            if p.get("ended").and_then(Value::as_bool) == Some(true) {
                if let Ok(mut s) = subs.lock() {
                    s.remove(sub);
                }
            } else {
                // a slow reader loses events rather than stalling the session
                let _ = tx.try_send(p.get("data").cloned().unwrap_or(Value::Null));
            }
        }
        return;
    }
    let Some(id) = v.get("id").and_then(Value::as_u64) else { return };
    let entry = pending.lock().ok().and_then(|mut p| p.remove(&id));
    let Some((tx, sub)) = entry else { return };
    let r = if let Some(err) = v.get("error") {
        Err(serde_json::from_value::<RpcErrorWire>(err.clone())
            .map(|e| {
                let mut r = RpcError::new(e.code, e.message);
                r.data = e.data;
                r
            })
            .unwrap_or_else(|_| RpcError::backend("Bad error from the PC.")))
    } else {
        let result = v.get("result").cloned().unwrap_or(Value::Null);
        // register the subscription before resolving, so no event is missed
        if let (Some(stx), Some(sid)) = (sub, result.get("sub").and_then(Value::as_str))
            && let Ok(mut s) = subs.lock()
        {
            s.insert(sid.to_string(), stx);
        }
        Ok(result)
    };
    let _ = tx.send(r);
}

#[derive(serde::Deserialize)]
struct RpcErrorWire {
    code: i32,
    message: String,
    #[serde(default)]
    data: Option<Value>,
}
