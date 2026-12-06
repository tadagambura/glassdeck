//! The deck's live state: one session per paired PC, opened on first use and
//! reopened when it drops, subscriptions that survive a reconnect, and the
//! pairing flow with its four-word check.
//!
//! Nothing here knows about Tauri. Events go out through [`Emit`], so the
//! same code runs under the app and under tests.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use gd_client::{Client, ClientError, Options, PairedHost, Subscription};
use gd_net::Identity;
use serde::Serialize;
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use crate::discover::Found;
use crate::store::{MAX_LAN, SavedHost, Store};

/// Port of protocol v1 (PROTOCOL.md §2), used when an address has none.
pub const DEFAULT_PORT: u16 = 8788;

/// Every subscription event: `{sub, data}`, `{sub, status: "reconnecting" | "live"}`,
/// or a last `{sub, ended: true, error?}`.
pub const EVENT: &str = "gd:event";
/// `{words: [4 strings]}` while [`Deck::pair`] waits for [`Deck::confirm_pair`].
pub const PAIR_WORDS: &str = "gd:pair-words";

/// `{stage: "approve_on_pc"}` once the words are confirmed: pairing now waits
/// (up to about two minutes) for the owner to approve on the PC.
pub const PAIR_STATUS: &str = "gd:pair-status";

/// How long the words wait for an answer before pairing stops.
const CONFIRM_WAIT: Duration = Duration::from_secs(120);
const MAX_BACKOFF: Duration = Duration::from_secs(30);
/// Each further address of a PC is tried this long after the one before it,
/// so the main address wins when it works.
const HEAD_START: Duration = Duration::from_millis(500);
/// One address gets this long, TLS included: on another network, something
/// else may hold the PC's LAN address, take the connection and say nothing.
const TRY_FOR: Duration = Duration::from_secs(12);
/// [`Deck::refresh`]: how long an open session has to answer a ping, and how
/// long a PC has in all.
const CHECK_FOR: Duration = Duration::from_secs(4);
const REFRESH_FOR: Duration = Duration::from_secs(20);

/// Where events go: the web view in the app, a channel in tests.
pub trait Emit: Send + Sync + 'static {
    fn emit(&self, event: &str, payload: Value);
}

/// An error the UI can show as is. `kind` says what failed; `rpc` errors carry
/// the protocol's `code` and `data` (PROTOCOL.md §2), e.g. `confirm_required`.
#[derive(Debug, Clone, Serialize, thiserror::Error)]
#[error("{message}")]
pub struct DeckError {
    pub kind: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<i32>,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
}

impl DeckError {
    pub fn new(kind: &'static str, message: impl Into<String>) -> Self {
        Self { kind, code: None, message: message.into(), data: None }
    }
}

impl From<ClientError> for DeckError {
    fn from(e: ClientError) -> Self {
        match e {
            ClientError::Rpc(r) => Self { kind: "rpc", code: Some(r.code), message: r.message, data: r.data },
            ClientError::Connect(m) => Self::new("connect", m),
            ClientError::Refused(m) => Self::new("refused", m),
            ClientError::Pairing(m) => Self::new("pairing", m),
            ClientError::Closed => Self::new("closed", ClientError::Closed.to_string()),
        }
    }
}

impl From<std::io::Error> for DeckError {
    fn from(e: std::io::Error) -> Self {
        Self::new("storage", e.to_string())
    }
}

/// A paired PC as the UI sees it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct HostView {
    pub id: String,
    pub name: String,
    pub addr: String,
    /// The address the open session uses: `addr`, or a LAN one when `addr`
    /// didn't answer.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub via: Option<String>,
    /// A session is open right now.
    pub online: bool,
    /// The deck knows a MAC to send Wake-on-LAN to.
    pub can_wake: bool,
}

type Slot = Arc<tokio::sync::Mutex<Option<Arc<Client>>>>;

pub struct Deck {
    store: Store,
    identity: Identity,
    hosts: Mutex<Vec<SavedHost>>,
    conns: Mutex<HashMap<String, Slot>>,
    subs: Mutex<HashMap<String, (String, CancellationToken)>>,
    streams: Arc<Mutex<HashMap<String, OpenStream>>>,
    next_sub: AtomicU64,
    /// Wakes subscriptions that wait to reconnect, so they try at once.
    retry: Arc<tokio::sync::Notify>,
    pairing: Mutex<Option<tokio::sync::oneshot::Sender<bool>>>,
    emit: Arc<dyn Emit>,
    opts: Options,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl Deck {
    /// Opens the store, making the device identity on first run.
    pub fn open(store: Store, device_name: &str, emit: Arc<dyn Emit>, opts: Options) -> Result<Arc<Self>, DeckError> {
        let identity = store.identity(device_name)?;
        let hosts = store.hosts()?;
        Ok(Arc::new(Self {
            store,
            identity,
            hosts: Mutex::new(hosts),
            conns: Mutex::new(HashMap::new()),
            subs: Mutex::new(HashMap::new()),
            streams: Arc::new(Mutex::new(HashMap::new())),
            next_sub: AtomicU64::new(1),
            retry: Arc::default(),
            pairing: Mutex::new(None),
            emit,
            opts,
        }))
    }

    /// This deck's id, as the PCs know it.
    pub fn device_id(&self) -> &str {
        self.identity.id()
    }

    pub fn hosts(&self) -> Vec<HostView> {
        let conns = lock(&self.conns);
        lock(&self.hosts)
            .iter()
            .map(|h| {
                let open = conns.get(&h.id).and_then(|s| s.try_lock().ok()?.clone());
                let via = open.filter(|c| !c.closed().is_cancelled()).map(|c| c.addr().to_string());
                HostView {
                    id: h.id.clone(),
                    name: h.name.clone(),
                    addr: h.addr.clone(),
                    online: via.is_some(),
                    via,
                    can_wake: h.macs.iter().any(|m| crate::wake::parse_mac(m).is_some()),
                }
            })
            .collect()
    }

    fn saved(&self, host: &str) -> Result<SavedHost, DeckError> {
        lock(&self.hosts)
            .iter()
            .find(|h| h.id == host)
            .cloned()
            .ok_or_else(|| DeckError::new("unknown_host", "That PC isn't paired with this deck."))
    }

    /// The open session to `host`, connecting if there is none: at its main
    /// address or a LAN one, whichever answers with the pinned key.
    async fn client(&self, host: &str) -> Result<Arc<Client>, DeckError> {
        let saved = self.saved(host)?;
        let slot = lock(&self.conns).entry(saved.id.clone()).or_default().clone();
        let mut g = slot.lock().await;
        if let Some(c) = g.as_ref()
            && !c.closed().is_cancelled()
        {
            return Ok(c.clone());
        }
        let c = connect_any(saved.paired(), &self.identity, &self.opts).await?;
        *g = Some(c.clone());
        Ok(c)
    }

    /// Finds out which paired PCs answer right now, all at once, and returns
    /// them. [`Deck::hosts`] only knows about open sessions; this pings those
    /// (one that answers is kept, with its subscriptions and streams; a dead
    /// one is dropped) and connects to every PC without one.
    pub async fn refresh(self: &Arc<Self>) -> Vec<HostView> {
        let ids: Vec<String> = lock(&self.hosts).iter().map(|h| h.id.clone()).collect();
        let mut checks = tokio::task::JoinSet::new();
        for id in ids {
            let deck = self.clone();
            checks.spawn(async move {
                let slot = lock(&deck.conns).get(&id).cloned();
                let open = slot.and_then(|s| s.try_lock().ok()?.clone());
                if let Some(c) = open.filter(|c| !c.closed().is_cancelled())
                    && c.check(CHECK_FOR).await
                {
                    return;
                }
                match tokio::time::timeout(REFRESH_FOR, deck.hello(&id)).await {
                    Ok(Ok(_)) => {}
                    Ok(Err(e)) => tracing::debug!(host = %id, error = %e, "no answer"),
                    Err(_) => tracing::debug!(host = %id, "no answer in time"),
                }
            });
        }
        while checks.join_next().await.is_some() {}
        self.retry.notify_waiters();
        self.hosts()
    }

    /// Also remembers the PC's MACs from it, for waking it later, and its LAN
    /// addresses, for when the main one doesn't answer.
    pub async fn hello(&self, host: &str) -> Result<Value, DeckError> {
        let hello = self.client(host).await?.hello().await?;
        let macs: Vec<String> = hello["host"]["macs"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .filter(|m| crate::wake::parse_mac(m).is_some())
                    .take(8)
                    .map(str::to_ascii_lowercase)
                    .collect()
            })
            .unwrap_or_default();
        let said = hello["host"]["addrs"].as_array().map(Vec::as_slice).unwrap_or_default();
        let lan = lan_addrs(said.iter().filter_map(Value::as_str));
        let mut hosts = lock(&self.hosts);
        if let Some(h) = hosts.iter_mut().find(|h| h.id == host) {
            // an older agent, or a PC that's off its LAN, says nothing: keep what we knew
            let new_macs = !macs.is_empty() && h.macs != macs;
            let new_lan = !lan.is_empty() && h.lan != lan;
            if new_macs {
                h.macs = macs;
            }
            if new_lan {
                h.lan = lan;
            }
            if new_macs || new_lan {
                self.store.save_hosts(&hosts)?;
            }
        }
        drop(hosts);
        Ok(hello)
    }

    /// Downloads a blob a method offered (`{"path": "/v1/blob/<token>"}`):
    /// its content type and bytes. PROTOCOL §2 Bulk.
    pub async fn get_blob(&self, host: &str, path: &str) -> Result<(String, Vec<u8>), DeckError> {
        check_blob_path(path)?;
        Ok(self.client(host).await?.get_blob(path).await?)
    }

    /// Uploads to a blob path a method handed out. A refusal (too big, wrong
    /// kind of file) comes back as kind `refused` with the PC's reason.
    pub async fn put_blob(&self, host: &str, path: &str, data: &[u8]) -> Result<(), DeckError> {
        check_blob_path(path)?;
        Ok(self.client(host).await?.put_blob(path, data).await?)
    }

    /// Opens a stream a method handed out (`{"path": "/v1/stream/<token>"}`,
    /// e.g. `display.start`) on its own connection. `on_data` gets each binary
    /// message; `on_end` runs once when the PC ends it (its last message is
    /// usually `0x05 bye`), but not after [`Deck::stream_close`]. Returns an
    /// id for [`Deck::stream_send`] and [`Deck::stream_close`].
    pub async fn stream_open(
        &self,
        host: &str,
        path: &str,
        on_data: impl Fn(Vec<u8>) + Send + 'static,
        on_end: impl FnOnce() + Send + 'static,
    ) -> Result<String, DeckError> {
        if !path.strip_prefix("/v1/stream/").is_some_and(|t| {
            !t.is_empty() && t.len() <= 128 && t.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        }) {
            return Err(DeckError::new("rpc", "That isn't a stream path from the PC."));
        }
        if lock(&self.streams).len() >= MAX_STREAMS {
            return Err(DeckError::new("busy", "Too many streams are open on this deck."));
        }
        let gd_client::Stream { mut messages, input, closed } = self.client(host).await?.open_stream(path).await?;
        let id = format!("s{}", self.next_sub.fetch_add(1, Ordering::Relaxed));
        // `closed` also fires when the PC ends the stream, so the deck's own
        // close has its own token; and the PC's last messages (its bye) are
        // still delivered: read until the channel ends.
        let by_deck = CancellationToken::new();
        lock(&self.streams)
            .insert(id.clone(), OpenStream { host: host.to_string(), input, closed, by_deck: by_deck.clone() });
        let streams = Arc::downgrade(&self.streams);
        let sid = id.clone();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    biased;
                    () = by_deck.cancelled() => return, // the deck closed it: nobody to tell
                    m = messages.recv() => match m {
                        Some(m) => on_data(m),
                        None => break,
                    },
                }
            }
            if let Some(streams) = streams.upgrade() {
                lock(&streams).remove(&sid);
            }
            on_end();
        });
        Ok(id)
    }

    /// Sends one text message (JSON input) on an open stream.
    pub async fn stream_send(&self, stream: &str, text: String) -> Result<(), DeckError> {
        let tx = lock(&self.streams).get(stream).filter(|s| !s.closed.is_cancelled()).map(|s| s.input.clone());
        let tx = tx.ok_or_else(|| DeckError::new("closed", "The stream has ended."))?;
        tx.send(text).await.map_err(|_| DeckError::new("closed", "The stream has ended."))
    }

    /// Closes a stream from this side. Unknown ids are fine (it may have ended).
    pub fn stream_close(&self, stream: &str) {
        if let Some(s) = lock(&self.streams).remove(stream) {
            s.stop();
        }
    }

    /// Sends Wake-on-LAN to a paired PC, using the MACs from its last hello.
    pub fn wake(&self, host: &str) -> Result<(), DeckError> {
        let (macs, addrs) = {
            let hosts = lock(&self.hosts);
            let h = hosts
                .iter()
                .find(|h| h.id == host)
                .ok_or_else(|| DeckError::new("unknown_host", "That PC isn't paired."))?;
            let addrs: Vec<String> = h.paired().into_iter().map(|p| p.addr).collect();
            (h.macs.iter().filter_map(|m| crate::wake::parse_mac(m)).collect::<Vec<_>>(), addrs)
        };
        if macs.is_empty() {
            return Err(DeckError::new(
                "wake",
                "The deck doesn't know this PC's network card yet. Connect once while it's on, then Wake works.",
            ));
        }
        crate::wake::send(&macs, &addrs)
            .map_err(|e| DeckError::new("wake", format!("Couldn't send the wake signal: {e}")))?;
        Ok(())
    }

    /// Calls `method` on `host`. A destructive method first fails with
    /// `confirm_required`; ask, then call again with `"$confirm"` in params.
    pub async fn call(&self, host: &str, method: &str, params: Value) -> Result<Value, DeckError> {
        Ok(self.client(host).await?.call(method, params).await?)
    }

    /// Starts a subscription and returns its id. Its events arrive as [`EVENT`].
    /// If the session drops, it resubscribes on its own until [`Deck::unsubscribe`].
    pub async fn subscribe(self: &Arc<Self>, host: &str, topic: &str, params: Value) -> Result<String, DeckError> {
        let client = self.client(host).await?;
        let first = client.subscribe(topic, params.clone()).await?;
        let id = format!("d{}", self.next_sub.fetch_add(1, Ordering::Relaxed));
        let cancel = CancellationToken::new();
        lock(&self.subs).insert(id.clone(), (host.to_string(), cancel.clone()));
        let run = SubRun {
            deck: Arc::downgrade(self),
            emit: self.emit.clone(),
            id: id.clone(),
            host: host.to_string(),
            topic: topic.to_string(),
            params,
            cancel,
            retry: self.retry.clone(),
        };
        tokio::spawn(run.run(client, first));
        Ok(id)
    }

    /// Stops a subscription. Unknown ids are fine: it may have ended already.
    pub fn unsubscribe(&self, sub: &str) {
        if let Some((_, cancel)) = lock(&self.subs).remove(sub) {
            cancel.cancel();
        }
    }

    /// Pairs with the PC at `addr` using the code it shows.
    ///
    /// Emits [`PAIR_WORDS`] and waits for [`Deck::confirm_pair`]; then the PC's
    /// owner must approve on the PC too. Only one pairing runs at a time.
    pub async fn pair(self: &Arc<Self>, addr: &str, code: &str, device_name: &str) -> Result<HostView, DeckError> {
        let addr = normalize_addr(addr)?;
        let (tx, rx) = tokio::sync::oneshot::channel::<bool>();
        {
            let mut p = lock(&self.pairing);
            if p.is_some() {
                return Err(DeckError::new("busy", "Another pairing is already running."));
            }
            *p = Some(tx);
        }
        let emit = self.emit.clone();
        let r = gd_client::pair(&addr, code, device_name, &self.identity, async |words| {
            emit.emit(PAIR_WORDS, json!({ "words": words }));
            let ok = matches!(tokio::time::timeout(CONFIRM_WAIT, rx).await, Ok(Ok(true)));
            if ok {
                emit.emit(PAIR_STATUS, json!({ "stage": "approve_on_pc" }));
            }
            ok
        })
        .await;
        *lock(&self.pairing) = None;
        let host = r?;

        let saved =
            SavedHost { id: host.id, name: host.name, addr, lan: Vec::new(), paired_at: unix_now(), macs: Vec::new() };
        {
            let mut hosts = lock(&self.hosts);
            hosts.retain(|h| h.id != saved.id);
            hosts.push(saved.clone());
            self.store.save_hosts(&hosts)?;
        }
        // a session from before the new pairing would carry the old grants
        self.drop_session(&saved.id);
        Ok(HostView { id: saved.id, name: saved.name, addr: saved.addr, via: None, online: false, can_wake: false })
    }

    /// The person's answer to the words: `true` if they match the PC's.
    /// `false` also cancels a pairing that hasn't shown words yet.
    /// Returns whether a pairing was waiting.
    pub fn confirm_pair(&self, matches: bool) -> bool {
        lock(&self.pairing).take().is_some_and(|tx| tx.send(matches).is_ok())
    }

    /// Looks for PCs on the LAN for `wait` (DNS-SD). Marks the paired ones, and
    /// takes a paired PC's new address when its saved IP isn't among those it
    /// answered from (a DHCP change). Its LAN addresses are kept too, unless
    /// one already known is still right. The pinned key still decides who it is.
    pub async fn discover(&self, wait: Duration) -> Result<Vec<Found>, DeckError> {
        let mut found = tokio::task::spawn_blocking(move || crate::discover::browse(wait))
            .await
            .map_err(|e| DeckError::new("discover", e.to_string()))??;
        let mut hosts = lock(&self.hosts);
        let mut moved = Vec::new();
        let mut learned = false;
        for f in &mut found {
            let Some(h) = f.id.as_ref().and_then(|id| hosts.iter_mut().find(|h| &h.id == id)) else { continue };
            f.paired = true;
            let lan = lan_addrs(f.addrs.iter().map(String::as_str));
            if !lan.is_empty() && !h.lan.iter().any(|a| lan.contains(a)) {
                h.lan = lan;
                learned = true;
            }
            // a name (pc.lan:8788) finds the PC by itself; only a stale IP is replaced
            if let Some(first) = f.addrs.first()
                && h.addr.parse::<std::net::SocketAddr>().is_ok()
                && !f.addrs.contains(&h.addr)
            {
                h.addr = first.clone();
                moved.push(h.id.clone());
            }
        }
        if learned || !moved.is_empty() {
            self.store.save_hosts(&hosts)?;
        }
        drop(hosts);
        for id in moved {
            self.drop_session(&id);
        }
        Ok(found)
    }

    /// Forgets a PC: drops its session and subscriptions and removes it from the
    /// registry. The PC keeps its record of this deck until its owner revokes it.
    pub fn forget(&self, host: &str) -> Result<(), DeckError> {
        {
            let mut hosts = lock(&self.hosts);
            let before = hosts.len();
            hosts.retain(|h| h.id != host);
            if hosts.len() == before {
                return Err(DeckError::new("unknown_host", "That PC isn't paired with this deck."));
            }
            self.store.save_hosts(&hosts)?;
        }
        lock(&self.subs).retain(|_, (h, cancel)| {
            if h == host {
                cancel.cancel();
            }
            h != host
        });
        lock(&self.streams).retain(|_, s| {
            if s.host == host {
                s.stop();
            }
            s.host != host
        });
        self.drop_session(host);
        Ok(())
    }

    fn drop_session(&self, host: &str) {
        if let Some(slot) = lock(&self.conns).remove(host)
            && let Ok(g) = slot.try_lock()
            && let Some(c) = g.as_ref()
        {
            c.close();
        }
    }
}

/// Connects to one PC at whichever of its addresses answers first, starting
/// them [`HEAD_START`] apart. An address only counts as answering once the PC
/// there has proved the pinned key, so a stranger on the LAN can't win or
/// block the race. If none works, the main address's error is the one to show.
async fn connect_any(at: Vec<PairedHost>, identity: &Identity, opts: &Options) -> Result<Arc<Client>, ClientError> {
    let mut tries = tokio::task::JoinSet::new();
    for (i, host) in (0u32..).zip(at) {
        let (identity, opts) = (identity.clone(), opts.clone());
        tries.spawn(async move {
            tokio::time::sleep(HEAD_START * i).await;
            let r = tokio::time::timeout(TRY_FOR, Client::connect(&host, &identity, opts)).await;
            (i, r.unwrap_or_else(|_| Err(ClientError::Connect(format!("No answer from {}.", host.addr)))))
        });
    }
    let mut main = None;
    while let Some(done) = tries.join_next().await {
        match done {
            Ok((_, Ok(c))) => return Ok(c), // dropping `tries` stops the others
            // the pinned PC itself said no (revoked): it would at every address
            Ok((_, Err(e @ ClientError::Refused(_)))) => return Err(e),
            Ok((0, Err(e))) => main = Some(e),
            Ok((_, Err(e))) => tracing::debug!(error = %e, "another address didn't work either"),
            Err(e) => tracing::warn!(error = %e, "a connection attempt failed"),
        }
    }
    Err(main.unwrap_or(ClientError::Closed))
}

/// The usable LAN addresses among `addrs`, in order: private IPv4 only, so
/// neither a PC nor an announcement can point the deck anywhere else.
fn lan_addrs<'a>(addrs: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for a in addrs.filter_map(|a| a.parse::<std::net::SocketAddrV4>().ok()) {
        let s = a.to_string();
        if a.ip().is_private() && a.port() > 0 && !out.contains(&s) {
            out.push(s);
        }
    }
    out.truncate(MAX_LAN);
    out
}

/// One subscription's forwarding task.
struct SubRun {
    deck: Weak<Deck>,
    emit: Arc<dyn Emit>,
    id: String,
    host: String,
    topic: String,
    params: Value,
    cancel: CancellationToken,
    retry: Arc<tokio::sync::Notify>,
}

impl SubRun {
    fn send(&self, mut payload: Value) {
        payload["sub"] = Value::String(self.id.clone());
        self.emit.emit(EVENT, payload);
    }

    fn end(&self, error: Option<DeckError>) {
        if let Some(d) = self.deck.upgrade() {
            lock(&d.subs).remove(&self.id);
        }
        match error {
            Some(e) => self.send(json!({ "ended": true, "error": e })),
            None => self.send(json!({ "ended": true })),
        }
    }

    async fn run(self, mut client: Arc<Client>, mut sub: Subscription) {
        loop {
            loop {
                tokio::select! {
                    _ = self.cancel.cancelled() => {
                        let _ = client.unsubscribe(&sub.id).await;
                        return;
                    }
                    ev = sub.events.recv() => match ev {
                        Some(data) => self.send(json!({ "data": data })),
                        None => break,
                    }
                }
            }
            if !client.closed().is_cancelled() {
                // the PC finished the stream; the session is fine
                return self.end(None);
            }
            self.send(json!({ "status": "reconnecting" }));
            let mut wait = Duration::from_secs(1);
            loop {
                tokio::select! {
                    _ = self.cancel.cancelled() => return,
                    _ = tokio::time::sleep(wait) => {}
                    _ = self.retry.notified() => {}
                }
                wait = (wait * 2).min(MAX_BACKOFF);
                let Some(deck) = self.deck.upgrade() else {
                    return;
                };
                let c = match deck.client(&self.host).await {
                    Ok(c) => c,
                    Err(e) if e.kind == "unknown_host" => return self.end(Some(e)),
                    Err(_) => continue,
                };
                match c.subscribe(&self.topic, self.params.clone()).await {
                    Ok(s) => {
                        (client, sub) = (c, s);
                        self.send(json!({ "status": "live" }));
                        break;
                    }
                    // the PC said no (revoked scope, topic gone): retrying won't help
                    Err(e @ ClientError::Rpc(_)) => return self.end(Some(e.into())),
                    Err(_) => continue,
                }
            }
        }
    }
}

/// At most this many streams at once (a display needs one).
const MAX_STREAMS: usize = 4;

struct OpenStream {
    host: String,
    input: tokio::sync::mpsc::Sender<String>,
    /// gd-client's: cancelling it hangs up; it also fires when the PC ends it.
    closed: CancellationToken,
    /// Ours: the deck closed it, so its end isn't reported.
    by_deck: CancellationToken,
}

impl OpenStream {
    fn stop(&self) {
        self.by_deck.cancel();
        self.closed.cancel();
    }
}

/// The web view may only name a blob path, never another URL on the PC.
fn check_blob_path(path: &str) -> Result<(), DeckError> {
    let token = path.strip_prefix("/v1/blob/").unwrap_or("");
    if token.is_empty()
        || token.len() > 128
        || !token.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err(DeckError::new("rpc", "That isn't a blob path from the PC."));
    }
    Ok(())
}

/// "host", "host:port", "[v6]", "[v6]:port" or a bare IPv6 address → "host:port".
pub fn normalize_addr(addr: &str) -> Result<String, DeckError> {
    let a = addr.trim();
    let bad = || DeckError::new("connect", format!("“{a}” isn't a PC address. Type it like 192.168.1.20."));
    if a.is_empty() || a.chars().any(|c| c.is_whitespace() || "/?#@\\".contains(c)) {
        return Err(bad());
    }
    let port_ok = |p: &str| p.parse::<u16>().is_ok_and(|p| p > 0);
    if let Some(rest) = a.strip_prefix('[') {
        let (ip, after) = rest.split_once(']').ok_or_else(bad)?;
        ip.parse::<std::net::Ipv6Addr>().map_err(|_| bad())?;
        return match after {
            "" => Ok(format!("[{ip}]:{DEFAULT_PORT}")),
            p => match p.strip_prefix(':') {
                Some(p) if port_ok(p) => Ok(a.to_string()),
                _ => Err(bad()),
            },
        };
    }
    match a.matches(':').count() {
        0 => Ok(format!("{a}:{DEFAULT_PORT}")),
        1 => {
            let (h, p) = a.split_once(':').ok_or_else(bad)?;
            if h.is_empty() || !port_ok(p) {
                return Err(bad());
            }
            Ok(a.to_string())
        }
        _ => {
            let ip = a.parse::<std::net::Ipv6Addr>().map_err(|_| bad())?;
            Ok(format!("[{ip}]:{DEFAULT_PORT}"))
        }
    }
}

fn unix_now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn addresses() {
        let ok = |a: &str| normalize_addr(a).unwrap();
        assert_eq!(ok(" 192.168.1.20 "), "192.168.1.20:8788");
        assert_eq!(ok("pc.local:9000"), "pc.local:9000");
        assert_eq!(ok("fe80::1"), "[fe80::1]:8788");
        assert_eq!(ok("[fe80::1]"), "[fe80::1]:8788");
        assert_eq!(ok("[fe80::1]:9"), "[fe80::1]:9");
        for bad in ["", "a b", "http://x", "x:", ":80", "x:0", "x:99999", "[nope]", "[::1]x", "a:b:c"] {
            assert!(normalize_addr(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn lan_addresses_are_private_ipv4_only() {
        let said = ["192.168.1.219:8788", "8.8.8.8:8788", "100.88.10.30:8788", "pc.lan:8788", "[fd00::5]:8788"];
        let more = ["127.0.0.1:8788", "10.0.0.2:0", "192.168.1.219:8788", "10.0.0.2:9000"];
        assert_eq!(lan_addrs(said.into_iter().chain(more)), ["192.168.1.219:8788", "10.0.0.2:9000"]);
        let many: Vec<String> = (1..20).map(|n| format!("10.0.0.{n}:8788")).collect();
        assert_eq!(lan_addrs(many.iter().map(String::as_str)).len(), MAX_LAN);
    }

    #[test]
    fn errors_keep_protocol_codes_for_the_ui() {
        let r = gd_core::RpcError::new(-32004, "Confirm first").with_data(json!({ "confirm_token": "t" }));
        let e = serde_json::to_value(DeckError::from(ClientError::Rpc(r))).unwrap();
        assert_eq!(
            e,
            json!({ "kind": "rpc", "code": -32004, "message": "Confirm first", "data": { "confirm_token": "t" } })
        );
        let e = serde_json::to_value(DeckError::from(ClientError::Connect("No answer".into()))).unwrap();
        assert_eq!(e, json!({ "kind": "connect", "message": "No answer" }));
    }
}
