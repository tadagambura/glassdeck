//! The agent's network endpoint: TLS 1.3 → WebSocket → JSON-RPC sessions
//! (`/v1/ws`, paired decks only) or pairing (`/v1/pair`, only while the owner
//! has a pairing window open).

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use futures::{SinkExt, StreamExt};
use gd_core::{Caller, Host, ReleaseReason, Router, RpcError, SessionId};
use serde_json::{Value, json};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio_rustls::TlsAcceptor;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::handshake::server::{ErrorResponse, Request, Response};
use tokio_tungstenite::tungstenite::http::{HeaderValue, StatusCode};
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::tungstenite::protocol::frame::CloseFrame;
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;
use tokio_util::sync::CancellationToken;

use crate::devices::DeviceStore;
use crate::http::{self, Rewind};
use crate::identity::{Identity, spki_id};
use crate::pairing::{self, Outcome, PairMsg, PairRequest, Pairing, Refusal};
use gd_core::blob::{MemoryBlobs, PATH_PREFIX, Pending, STREAM_PREFIX};

pub const SUBPROTOCOL: &str = "glassdeck.v1";
pub const STREAM_SUBPROTOCOL: &str = "glassdeck.stream.v1";
pub const PROTOCOL_MAJOR: u32 = 1;
pub const PROTOCOL_MINOR: u32 = 0;

type Tls = tokio_rustls::server::TlsStream<TcpStream>;
type Ws = WebSocketStream<Rewind<Tls>>;

#[derive(Debug, Clone)]
pub struct Limits {
    pub max_message: usize,
    pub handshake_timeout: Duration,
    /// A session with no message for this long is closed (the deck pings every 5 s).
    pub idle_timeout: Duration,
    pub rate_per_sec: f64,
    pub rate_burst: f64,
    pub max_subscriptions: usize,
    pub pair_step_timeout: Duration,
    /// How long the owner has to answer on the host.
    pub pair_approval_timeout: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_message: 64 * 1024,
            handshake_timeout: Duration::from_secs(10),
            idle_timeout: Duration::from_secs(15),
            rate_per_sec: 50.0,
            rate_burst: 100.0,
            max_subscriptions: 32,
            pair_step_timeout: Duration::from_secs(30),
            pair_approval_timeout: Duration::from_secs(120),
        }
    }
}

/// Lists the PC's LAN addresses, see [`Server::set_lan_addrs`].
pub type LanAddrs = Box<dyn Fn() -> Vec<String> + Send + Sync>;

pub struct Server {
    identity: Identity,
    host: Arc<Host>,
    router: Arc<Router>,
    devices: Arc<DeviceStore>,
    pairing: Arc<Pairing>,
    blobs: Arc<MemoryBlobs>,
    limits: Limits,
    tls: TlsAcceptor,
    sessions: Mutex<HashMap<u64, (String, CancellationToken)>>,
    /// Open stream sockets (Extra Display), by id: device and cancel token.
    streams: Mutex<HashMap<u64, (String, CancellationToken)>>,
    next_session: AtomicU64,
    macs: Mutex<Vec<String>>,
    lan_addrs: OnceLock<LanAddrs>,
}

enum Route {
    Session(String),
    Pair(String),
    Stream(String, gd_core::StreamHandler),
}

impl Server {
    pub fn new(
        identity: Identity,
        host: Arc<Host>,
        router: Arc<Router>,
        devices: Arc<DeviceStore>,
        pairing: Arc<Pairing>,
        blobs: Arc<MemoryBlobs>,
        limits: Limits,
    ) -> Result<Arc<Self>, rustls::Error> {
        let tls = TlsAcceptor::from(crate::tls::server_config(&identity)?);
        Ok(Arc::new(Self {
            identity,
            host,
            router,
            devices,
            pairing,
            blobs,
            limits,
            tls,
            sessions: Mutex::new(HashMap::new()),
            streams: Mutex::new(HashMap::new()),
            next_session: AtomicU64::new(1),
            macs: Mutex::new(Vec::new()),
            lan_addrs: OnceLock::new(),
        }))
    }

    pub fn host_id(&self) -> &str {
        self.identity.id()
    }

    /// MAC addresses a deck can send Wake-on-LAN to, shown in `session.hello` as `host.macs`.
    pub fn set_wake_macs(&self, macs: Vec<String>) {
        if let Ok(mut m) = self.macs.lock() {
            *m = macs;
        }
    }

    /// Where this PC can be reached on its LAN ("ip:port"), shown in
    /// `session.hello` as `host.addrs`. Asked on every hello, because DHCP and
    /// Wi-Fi change it while the agent runs. Only the first call counts.
    pub fn set_lan_addrs(&self, f: LanAddrs) {
        let _ = self.lan_addrs.set(f);
    }

    pub fn session_count(&self) -> usize {
        self.sessions.lock().map(|s| s.len()).unwrap_or(0)
    }

    /// Closes every open session of a device (after revoking it).
    /// Closes every open session and stream of a device (after revoking it).
    pub fn disconnect_device(&self, device_id: &str) {
        for map in [&self.sessions, &self.streams] {
            if let Ok(s) = map.lock() {
                for (dev, cancel) in s.values() {
                    if dev == device_id {
                        cancel.cancel();
                    }
                }
            }
        }
    }

    /// Accepts connections until `shutdown` fires, then lets modules release what they hold.
    pub async fn serve(self: Arc<Self>, listener: TcpListener, shutdown: CancellationToken) {
        loop {
            tokio::select! {
                _ = shutdown.cancelled() => break,
                r = listener.accept() => match r {
                    Ok((tcp, peer)) => {
                        let me = self.clone();
                        let sd = shutdown.clone();
                        tokio::spawn(async move { me.connection(tcp, peer, sd).await });
                    }
                    Err(e) => {
                        tracing::warn!(error = %e, "accept failed");
                        tokio::time::sleep(Duration::from_millis(100)).await;
                    }
                }
            }
        }
        self.router.release_all(ReleaseReason::Shutdown).await;
    }

    async fn connection(self: Arc<Self>, tcp: TcpStream, peer: SocketAddr, shutdown: CancellationToken) {
        let _ = tcp.set_nodelay(true);
        let tls = match tokio::time::timeout(self.limits.handshake_timeout, self.tls.accept(tcp)).await {
            Ok(Ok(s)) => s,
            Ok(Err(e)) => {
                tracing::debug!(%peer, error = %e, "TLS handshake failed");
                return;
            }
            Err(_) => return,
        };
        let client_id = tls.get_ref().1.peer_certificates().and_then(|c| c.first()).and_then(|c| spki_id(c));

        let mut tls = tls;
        let (head, seen) = match tokio::time::timeout(self.limits.handshake_timeout, http::read_head(&mut tls)).await {
            Ok(Ok(x)) => x,
            _ => return,
        };
        if let Some(head) = head.filter(|h| h.path.starts_with(PATH_PREFIX)) {
            if let Err(e) = self.blob(&mut tls, head, client_id.as_deref()).await {
                tracing::debug!(%peer, error = %e, "blob transfer failed");
            }
            return;
        }
        let tls = Rewind::new(seen, tls);

        let mut route = None;
        let cfg = WebSocketConfig::default()
            .max_message_size(Some(self.limits.max_message))
            .max_frame_size(Some(self.limits.max_message));
        let devices = self.devices.clone();
        let pairing = self.pairing.clone();
        let blobs = self.blobs.clone();
        let callback = |req: &Request, resp: Response| -> Result<Response, ErrorResponse> {
            let (r, proto) = decide(req.uri().path(), client_id.as_deref(), &devices, &pairing, &blobs)?;
            let offered = req
                .headers()
                .get("sec-websocket-protocol")
                .and_then(|v| v.to_str().ok())
                .is_some_and(|v| v.split(',').any(|p| p.trim() == proto));
            if !offered {
                return Err(reject(StatusCode::BAD_REQUEST, &format!("Use the {proto} subprotocol.")));
            }
            let mut resp = resp;
            resp.headers_mut().insert("sec-websocket-protocol", HeaderValue::from_static(proto));
            route = Some(r);
            Ok(resp)
        };
        let ws = match tokio::time::timeout(
            self.limits.handshake_timeout,
            tokio_tungstenite::accept_hdr_async_with_config(tls, callback, Some(cfg)),
        )
        .await
        {
            Ok(Ok(ws)) => ws,
            Ok(Err(e)) => {
                tracing::debug!(%peer, error = %e, "WebSocket handshake refused");
                return;
            }
            Err(_) => return,
        };
        match route {
            Some(Route::Session(dev)) => self.session(ws, dev, peer, shutdown).await,
            Some(Route::Pair(dev)) => self.pair(ws, dev, peer).await,
            Some(Route::Stream(dev, handler)) => self.stream(ws, dev, handler, peer, shutdown).await,
            None => {}
        }
    }

    // --------------------------------------------------------------- blobs

    async fn blob(&self, tls: &mut Tls, head: http::Head, client: Option<&str>) -> std::io::Result<()> {
        let Some(client) = client else {
            return http::respond_text(tls, 401, "A client certificate is required.").await;
        };
        if self.devices.get(client).is_none() {
            return http::respond_text(tls, 403, "This deck isn't paired with the PC.").await;
        }
        let token = head.path.trim_start_matches(PATH_PREFIX);
        let Some(pending) = self.blobs.take(token, &gd_core::DeviceId(client.to_string())) else {
            return http::respond_text(tls, 404, "That link has expired or was already used.").await;
        };
        match (head.method.as_str(), pending) {
            ("GET", Pending::Offer { mime, data }) => http::respond(tls, 200, &mime, &data).await,
            ("PUT", Pending::Accept { max_bytes, done }) => {
                if head.chunked {
                    return http::respond_text(tls, 411, "Send a Content-Length.").await;
                }
                let Some(len) = head.content_length else {
                    return http::respond_text(tls, 411, "Send a Content-Length.").await;
                };
                if len > max_bytes {
                    return http::respond_text(tls, 413, &format!("That file is too big (limit {max_bytes} bytes)."))
                        .await;
                }
                let body = http::read_body(tls, head.body_start, len, Duration::from_secs(60)).await?;
                match done(body).await {
                    Ok(()) => http::respond(tls, 204, "text/plain", b"").await,
                    Err(why) => http::respond_text(tls, 422, &why).await,
                }
            }
            _ => http::respond_text(tls, 405, "Wrong method for that link.").await,
        }
    }

    // ------------------------------------------------------------- streams

    async fn stream(
        &self,
        ws: Ws,
        device_id: String,
        handler: gd_core::StreamHandler,
        peer: SocketAddr,
        shutdown: CancellationToken,
    ) {
        let id = self.next_session.fetch_add(1, Ordering::Relaxed);
        let closed = shutdown.child_token();
        if let Ok(mut s) = self.streams.lock() {
            s.insert(id, (device_id.clone(), closed.clone()));
        }
        tracing::info!(%peer, device = %device_id, stream = id, "stream opened");
        let (mut sink, mut source) = ws.split();
        let (out_tx, mut out_rx) = mpsc::channel::<Vec<u8>>(gd_core::blob::STREAM_OUT_QUEUE);
        let (in_tx, in_rx) = mpsc::channel::<String>(64);
        let conn = gd_core::StreamConn { out: out_tx, input: in_rx, closed: closed.clone() };
        let module = tokio::spawn(handler(conn));

        let c = closed.clone();
        let writer = async move {
            loop {
                tokio::select! {
                    _ = c.cancelled() => break,
                    m = out_rx.recv() => match m {
                        Some(bytes) => if let Err(e) = sink.send(Message::Binary(bytes.into())).await {
                            tracing::info!(stream = id, error = %e, "stream: write error");
                            break;
                        },
                        None => break, // the module finished
                    }
                }
            }
            let _ = sink.close().await;
            c.cancel();
        };
        let c = closed.clone();
        let reader = async move {
            loop {
                tokio::select! {
                    _ = c.cancelled() => break,
                    m = source.next() => match m {
                        Some(Ok(Message::Text(t))) => { let _ = in_tx.try_send(t.as_str().to_string()); }
                        Some(Ok(Message::Binary(_))) => { tracing::info!(stream = id, "stream: the deck sent binary; closing"); break }
                        Some(Ok(Message::Close(f))) => { tracing::info!(stream = id, frame = ?f, "stream: the deck closed it"); break }
                        Some(Err(e)) => { tracing::info!(stream = id, error = %e, "stream: read error"); break }
                        None => { tracing::info!(stream = id, "stream: the connection ended"); break }
                        Some(Ok(_)) => {}
                    }
                }
            }
            c.cancel();
        };
        tokio::join!(writer, reader);
        closed.cancel();
        if tokio::time::timeout(Duration::from_secs(5), module).await.is_err() {
            tracing::warn!(stream = id, "a stream handler didn't stop within 5 s of its socket closing");
        }
        if let Ok(mut s) = self.streams.lock() {
            s.remove(&id);
        }
        tracing::info!(device = %device_id, stream = id, "stream closed");
    }

    // ------------------------------------------------------------ sessions

    async fn session(self: Arc<Self>, ws: Ws, device_id: String, peer: SocketAddr, shutdown: CancellationToken) {
        let sid = self.next_session.fetch_add(1, Ordering::Relaxed);
        let cancel = shutdown.child_token();
        if let Ok(mut s) = self.sessions.lock() {
            s.insert(sid, (device_id.clone(), cancel.clone()));
        }
        if let Err(e) = self.devices.touch(&device_id) {
            tracing::warn!(error = %e, "couldn't record the device's connection");
        }
        tracing::info!(%peer, device = %device_id, session = sid, "session opened");

        let (mut sink, mut stream) = ws.split();
        let (tx, mut rx) = mpsc::channel::<Message>(256);
        let writer = tokio::spawn(async move {
            while let Some(m) = rx.recv().await {
                let closing = matches!(m, Message::Close(_));
                if sink.send(m).await.is_err() || closing {
                    break;
                }
            }
            let _ = sink.close().await;
        });

        let mut st = SessionState {
            sid,
            device_id: device_id.clone(),
            cancel: cancel.clone(),
            tx: tx.clone(),
            subs: HashMap::new(),
            next_sub: 1,
            bucket: Bucket::new(self.limits.rate_burst),
        };
        loop {
            tokio::select! {
                _ = cancel.cancelled() => {
                    let _ = tx.send(close(CloseCode::Policy, "Session ended on the PC.")).await;
                    break;
                }
                next = tokio::time::timeout(self.limits.idle_timeout, stream.next()) => match next {
                    Err(_) => {
                        let _ = tx.send(close(CloseCode::Away, "No ping from the deck.")).await;
                        break;
                    }
                    Ok(None) | Ok(Some(Err(_))) | Ok(Some(Ok(Message::Close(_)))) => break,
                    Ok(Some(Ok(Message::Text(t)))) => {
                        if !self.clone().on_text(&mut st, t.as_str()).await {
                            break;
                        }
                    }
                    Ok(Some(Ok(Message::Binary(_)))) => {
                        let _ = tx.send(close(CloseCode::Unsupported, "Text frames only.")).await;
                        break;
                    }
                    Ok(Some(Ok(_))) => {}
                }
            }
        }

        cancel.cancel();
        for (_, c) in st.subs.drain() {
            c.cancel();
        }
        let last = match self.sessions.lock() {
            Ok(mut s) => {
                s.remove(&sid);
                s.is_empty()
            }
            Err(_) => false,
        };
        drop(st);
        drop(tx);
        let _ = writer.await;
        tracing::info!(device = %device_id, session = sid, "session closed");
        if last {
            self.router.release_all(ReleaseReason::LastSessionClosed).await;
        }
    }

    /// Handles one text frame. Returns false when the session must end.
    async fn on_text(self: Arc<Self>, st: &mut SessionState, text: &str) -> bool {
        let req: Value = match serde_json::from_str(text) {
            Ok(v) => v,
            Err(_) => {
                st.reply(Value::Null, Err(RpcError::parse_error())).await;
                return true;
            }
        };
        let id = req.get("id").cloned().unwrap_or(Value::Null);
        let valid_id = matches!(id, Value::Number(_) | Value::String(_));
        let method = req.get("method").and_then(Value::as_str).map(str::to_string);
        let (Some(method), true, Some("2.0")) = (method, valid_id, req.get("jsonrpc").and_then(Value::as_str)) else {
            st.reply(id, Err(RpcError::invalid_request("Expected a JSON-RPC 2.0 request with an id."))).await;
            return true;
        };
        let params = req.get("params").cloned().unwrap_or(Value::Null);

        if !st.bucket.take(self.limits.rate_per_sec, self.limits.rate_burst) {
            st.reply(id, Err(RpcError::rate_limited(200))).await;
            return true;
        }
        // Read the device fresh on every call, so a revoke or grant applies at once.
        let Some(dev) = self.devices.get(&st.device_id) else {
            st.reply(id, Err(RpcError::new(gd_core::error::FORBIDDEN, "This deck isn't paired with the PC any more.")))
                .await;
            return false;
        };
        let caller = Caller {
            device: gd_core::DeviceId(dev.id.clone()),
            name: dev.name.clone(),
            scopes: dev.scopes.clone(),
            session: SessionId(st.sid),
        };

        match method.as_str() {
            "session.hello" => {
                let caps = self.router.capabilities(&self.host).await;
                let r = json!({
                    "protocol": { "major": PROTOCOL_MAJOR, "minor": PROTOCOL_MINOR },
                    "host": { "id": self.identity.id(), "facts": self.host.facts,
                              "macs": self.macs.lock().map(|m| m.clone()).unwrap_or_default(),
                              "addrs": self.lan_addrs.get().map(|f| f()).unwrap_or_default() },
                    "device": { "id": dev.id, "name": dev.name, "scopes": dev.scopes, "expires_at": dev.expires_at },
                    "capabilities": caps,
                    // added in protocol 1.x: each method's scope and risk (older decks ignore it)
                    "methods": self.router.methods(),
                });
                st.reply(id, Ok(r)).await;
            }
            "session.ping" => st.reply(id, Ok(json!({ "ts": gd_core::audit::now_rfc3339() }))).await,
            "session.subscribe" => {
                // subscribe() replies itself, so the reply always precedes the first event
                if let Err(e) = self.subscribe(st, &caller, id.clone(), params).await {
                    st.reply(id, Err(e)).await;
                }
            }
            "session.unsubscribe" => {
                let r = match params.get("sub").and_then(Value::as_str).and_then(|s| st.subs.remove(s)) {
                    Some(c) => {
                        c.cancel();
                        Ok(json!({}))
                    }
                    None => Err(RpcError::not_found("No such subscription.")),
                };
                st.reply(id, r).await;
            }
            m if m.starts_with("session.") || m.starts_with("devices.") || m.starts_with("pair.") => {
                st.reply(id, Err(RpcError::method_not_found())).await;
            }
            _ => {
                // Module calls run concurrently, so one slow call never blocks the session.
                let router = self.router.clone();
                let cancel = st.cancel.clone();
                let tx = st.tx.clone();
                tokio::spawn(async move {
                    let r = router.call(&caller, cancel, &method, params).await;
                    let _ = tx.send(response(id, r)).await;
                });
            }
        }
        true
    }

    async fn subscribe(
        &self,
        st: &mut SessionState,
        caller: &Caller,
        id: Value,
        params: Value,
    ) -> Result<(), RpcError> {
        let topic = params
            .get("topic")
            .and_then(Value::as_str)
            .ok_or_else(|| RpcError::invalid_params("/topic", "Say which topic."))?
            .to_string();
        if st.subs.len() >= self.limits.max_subscriptions {
            return Err(RpcError::rate_limited(1000));
        }
        let sub_cancel = st.cancel.child_token();
        let mut stream = self
            .router
            .subscribe(caller, sub_cancel.clone(), &topic, params.get("params").cloned().unwrap_or(Value::Null))
            .await?;
        let sub = format!("s{}", st.next_sub);
        st.next_sub += 1;
        st.subs.insert(sub.clone(), sub_cancel.clone());
        st.reply(id, Ok(json!({ "sub": sub }))).await;
        let tx = st.tx.clone();
        let (s2, t2) = (sub, topic);
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = sub_cancel.cancelled() => break,
                    item = stream.next() => match item {
                        Some(data) => {
                            let ev = json!({ "jsonrpc": "2.0", "method": "event",
                                "params": { "sub": s2, "topic": t2, "data": data, "ts": gd_core::audit::now_rfc3339() } });
                            if tx.send(Message::Text(ev.to_string().into())).await.is_err() { break; }
                        }
                        None => {
                            let ev = json!({ "jsonrpc": "2.0", "method": "event",
                                "params": { "sub": s2, "topic": t2, "ended": true, "ts": gd_core::audit::now_rfc3339() } });
                            let _ = tx.send(Message::Text(ev.to_string().into())).await;
                            break;
                        }
                    }
                }
            }
        });
        Ok(())
    }

    // ------------------------------------------------------------- pairing

    async fn pair(self: Arc<Self>, mut ws: Ws, device_id: String, peer: SocketAddr) {
        let (code, owner) = match self.pairing.begin() {
            Ok(x) => x,
            Err(r) => {
                let reason = match r {
                    Refusal::Busy => "Another deck is pairing right now. Try again in a minute.",
                    Refusal::Closed => "No pairing window is open. Run `glassdeck pair` on the PC.",
                };
                let _ = send_pair(&mut ws, &PairMsg::Fail { reason: reason.into() }).await;
                return;
            }
        };
        tracing::info!(%peer, "pairing attempt");
        let outcome = self.pair_steps(&mut ws, &device_id, &code, owner).await;
        tracing::info!(%peer, ?outcome, "pairing attempt ended");
        self.pairing.finish(outcome);
        let _ = ws.close(None).await;
    }

    async fn pair_steps(&self, ws: &mut Ws, device_id: &str, code: &str, owner: mpsc::Sender<PairRequest>) -> Outcome {
        let step = self.limits.pair_step_timeout;
        let Some(PairMsg::Start { name, spake }) = recv_pair(ws, step).await else {
            return Outcome::Abandoned;
        };
        let (Some(name), Some(msg_a)) = (pairing::clean_name(&name), pairing::decode(&spake)) else {
            let _ = send_pair(ws, &PairMsg::Fail { reason: "Bad pairing message.".into() }).await;
            return Outcome::Abandoned;
        };
        let (state, msg_b) = pairing::host_start(code);
        if send_pair(ws, &PairMsg::Spake { spake: pairing::encode(&msg_b) }).await.is_err() {
            return Outcome::Abandoned;
        }
        let Ok(key) = state.finish(&msg_a) else {
            let _ = send_pair(ws, &PairMsg::Fail { reason: "Bad pairing message.".into() }).await;
            return Outcome::Abandoned;
        };
        let Some(PairMsg::Confirm { mac }) = recv_pair(ws, step).await else {
            return Outcome::Abandoned;
        };
        let my_id = self.identity.id();
        if !pairing::check_proof(&key, b"deck", device_id, my_id, &mac) {
            let _ = send_pair(ws, &PairMsg::Fail { reason: "Wrong code.".into() }).await;
            return Outcome::WrongCode;
        }
        let mac = pairing::proof(&key, b"host", my_id, device_id);
        if send_pair(ws, &PairMsg::Confirm { mac }).await.is_err() {
            return Outcome::Abandoned;
        }

        let (answer, decision) = tokio::sync::oneshot::channel();
        let req = PairRequest {
            name: name.clone(),
            device_id: device_id.to_string(),
            words: pairing::words(my_id, device_id),
            answer,
        };
        if owner.send(req).await.is_err() {
            let _ = send_pair(ws, &PairMsg::Fail { reason: "The pairing window on the PC closed.".into() }).await;
            return Outcome::Abandoned;
        }
        // Both must say yes: the owner on the host, and the person at the deck
        // (WordsMatch). Anything else from the deck (Fail, a close) ends it.
        let owner_ok = {
            let deck_says =
                async { matches!(recv_pair(ws, self.limits.pair_approval_timeout).await, Some(PairMsg::WordsMatch)) };
            let owner_says = async {
                matches!(tokio::time::timeout(self.limits.pair_approval_timeout, decision).await, Ok(Ok(true)))
            };
            tokio::pin!(deck_says, owner_says);
            let (mut deck_ok, mut owner_ok) = (None, None);
            while deck_ok.is_none() || owner_ok.is_none() {
                tokio::select! {
                    d = &mut deck_says, if deck_ok.is_none() => {
                        if !d { return Outcome::Abandoned; }
                        deck_ok = Some(true);
                    }
                    o = &mut owner_says, if owner_ok.is_none() => {
                        owner_ok = Some(o);
                        if !o { break; }
                    }
                }
            }
            owner_ok
        };
        if owner_ok != Some(true) {
            let _ = send_pair(ws, &PairMsg::Fail { reason: "Not approved on the PC.".into() }).await;
            return Outcome::Abandoned;
        }
        if let Err(e) = self.devices.add(device_id, &name) {
            tracing::error!(error = %e, "couldn't save the new device");
            let _ = send_pair(ws, &PairMsg::Fail { reason: "The PC couldn't save the pairing.".into() }).await;
            return Outcome::Abandoned;
        }
        let done = PairMsg::Done { host_id: my_id.to_string(), host_name: self.host.facts.hostname.clone() };
        let _ = send_pair(ws, &done).await;
        Outcome::Paired
    }
}

fn decide(
    path: &str,
    client_id: Option<&str>,
    devices: &DeviceStore,
    pairing: &Pairing,
    blobs: &MemoryBlobs,
) -> Result<(Route, &'static str), ErrorResponse> {
    let Some(client) = client_id else {
        return Err(reject(StatusCode::UNAUTHORIZED, "A client certificate is required."));
    };
    match path {
        "/v1/ws" => match devices.get(client) {
            Some(_) => Ok((Route::Session(client.to_string()), SUBPROTOCOL)),
            None => Err(reject(StatusCode::FORBIDDEN, "This deck isn't paired with the PC.")),
        },
        "/v1/pair" if pairing.is_open() => Ok((Route::Pair(client.to_string()), pairing::SUBPROTOCOL)),
        "/v1/pair" => Err(reject(StatusCode::FORBIDDEN, "No pairing window is open. Run `glassdeck pair` on the PC.")),
        p if p.starts_with(STREAM_PREFIX) => {
            if devices.get(client).is_none() {
                return Err(reject(StatusCode::FORBIDDEN, "This deck isn't paired with the PC."));
            }
            match blobs.take(&p[STREAM_PREFIX.len()..], &gd_core::DeviceId(client.to_string())) {
                Some(Pending::Stream { handler }) => {
                    Ok((Route::Stream(client.to_string(), handler), STREAM_SUBPROTOCOL))
                }
                _ => Err(reject(StatusCode::NOT_FOUND, "That link has expired or was already used.")),
            }
        }
        _ => Err(reject(StatusCode::NOT_FOUND, "Not found.")),
    }
}

fn reject(status: StatusCode, text: &str) -> ErrorResponse {
    let mut r = ErrorResponse::new(Some(text.to_string()));
    *r.status_mut() = status;
    r
}

fn close(code: CloseCode, reason: &str) -> Message {
    Message::Close(Some(CloseFrame { code, reason: reason.to_string().into() }))
}

fn response(id: Value, r: Result<Value, RpcError>) -> Message {
    let v = match r {
        Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
        Err(e) => json!({ "jsonrpc": "2.0", "id": id, "error": e }),
    };
    Message::Text(v.to_string().into())
}

struct SessionState {
    sid: u64,
    device_id: String,
    cancel: CancellationToken,
    tx: mpsc::Sender<Message>,
    subs: HashMap<String, CancellationToken>,
    next_sub: u64,
    bucket: Bucket,
}

impl SessionState {
    async fn reply(&self, id: Value, r: Result<Value, RpcError>) {
        let _ = self.tx.send(response(id, r)).await;
    }
}

/// Token-bucket rate limiter.
struct Bucket {
    tokens: f64,
    at: Instant,
}

impl Bucket {
    fn new(burst: f64) -> Self {
        Self { tokens: burst, at: Instant::now() }
    }

    fn take(&mut self, per_sec: f64, burst: f64) -> bool {
        let now = Instant::now();
        self.tokens = (self.tokens + now.duration_since(self.at).as_secs_f64() * per_sec).min(burst);
        self.at = now;
        if self.tokens >= 1.0 {
            self.tokens -= 1.0;
            true
        } else {
            false
        }
    }
}

async fn send_pair(ws: &mut Ws, m: &PairMsg) -> Result<(), ()> {
    let text = serde_json::to_string(m).map_err(|_| ())?;
    ws.send(Message::Text(text.into())).await.map_err(|_| ())
}

async fn recv_pair(ws: &mut Ws, wait: Duration) -> Option<PairMsg> {
    loop {
        match tokio::time::timeout(wait, ws.next()).await {
            Ok(Some(Ok(Message::Text(t)))) => return serde_json::from_str(t.as_str()).ok(),
            Ok(Some(Ok(Message::Ping(_) | Message::Pong(_)))) => continue,
            _ => return None,
        }
    }
}
