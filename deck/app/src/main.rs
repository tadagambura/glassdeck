//! GlassDeck for the EliteBook (docs/DECK.md §3): the shared `ui/` in a
//! Tauri window. Every command is a thin call into `gd-deck`. The web view
//! never holds the device key, a PC's address it could dial, or a socket.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod kiosk;
mod localnet;

use std::sync::Arc;

use gd_deck::{Deck, DeckError, Emit, Found, HostView, Options, Store};
use serde_json::Value;
use tauri::{AppHandle, Emitter, Manager, State};

/// Sends the deck's events (subscriptions, pairing words) to the web view.
struct ToWebview(AppHandle);

impl Emit for ToWebview {
    fn emit(&self, event: &str, payload: Value) {
        let _ = self.0.emit(event, payload);
    }
}

/// The deck, or why it couldn't open (e.g. DPAPI refused the key). In the
/// second case every command returns that reason, so the UI can show it
/// instead of the app vanishing at start-up.
struct App(Result<Arc<Deck>, DeckError>);

impl App {
    fn deck(&self) -> Result<&Arc<Deck>, DeckError> {
        self.0.as_ref().map_err(Clone::clone)
    }
}

type S<'a> = State<'a, App>;

/// This computer's name, offered as the deck's name when pairing.
fn computer_name() -> String {
    ["COMPUTERNAME", "HOSTNAME"]
        .iter()
        .find_map(|k| std::env::var(k).ok().filter(|v| !v.trim().is_empty()))
        .unwrap_or_else(|| "GlassDeck".into())
}

#[tauri::command]
fn gd_device_name() -> String {
    computer_name()
}

#[tauri::command]
async fn gd_local_net() -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(localnet::read).await.map_err(|e| e.to_string())?
}

#[tauri::command]
fn gd_hosts(app: S<'_>) -> Result<Vec<HostView>, DeckError> {
    Ok(app.deck()?.hosts())
}

/// Checks every paired PC now: listens briefly for PCs that changed address on
/// the LAN, then pings or connects to each one over the tailnet or the LAN.
#[tauri::command]
async fn gd_refresh(app: S<'_>) -> Result<Vec<HostView>, DeckError> {
    let deck = app.deck()?;
    // away from home, or with multicast blocked, this finds nothing: that's fine
    if let Err(e) = deck.discover(std::time::Duration::from_millis(1500)).await {
        eprintln!("refresh: couldn't look for PCs on the LAN: {e}");
    }
    Ok(deck.refresh().await)
}

#[tauri::command]
async fn gd_hello(app: S<'_>, host: String) -> Result<Value, DeckError> {
    app.deck()?.hello(&host).await
}

#[tauri::command]
async fn gd_call(app: S<'_>, host: String, method: String, params: Option<Value>) -> Result<Value, DeckError> {
    app.deck()?.call(&host, &method, params.unwrap_or_else(|| serde_json::json!({}))).await
}

#[tauri::command]
async fn gd_subscribe(app: S<'_>, host: String, topic: String, params: Option<Value>) -> Result<String, DeckError> {
    app.deck()?.subscribe(&host, &topic, params.unwrap_or_else(|| serde_json::json!({}))).await
}

#[tauri::command]
fn gd_unsubscribe(app: S<'_>, sub: String) -> Result<(), DeckError> {
    app.deck()?.unsubscribe(&sub);
    Ok(())
}

#[tauri::command]
async fn gd_pair(app: S<'_>, addr: String, code: String, name: Option<String>) -> Result<HostView, DeckError> {
    let name = name.filter(|n| !n.trim().is_empty()).unwrap_or_else(computer_name);
    app.deck()?.pair(&addr, &code, &name).await
}

#[tauri::command]
fn gd_pair_confirm(app: S<'_>, matches: bool) -> Result<bool, DeckError> {
    Ok(app.deck()?.confirm_pair(matches))
}

/// Downloads a blob a method offered. Raw bytes, not JSON: one byte with the
/// length of the content type, the content type, then the content.
#[tauri::command]
async fn gd_get_blob(app: S<'_>, host: String, path: String) -> Result<tauri::ipc::Response, DeckError> {
    let (mime, bytes) = app.deck()?.get_blob(&host, &path).await?;
    let mime = &mime.as_bytes()[..mime.len().min(255)];
    let mut out = Vec::with_capacity(1 + mime.len() + bytes.len());
    out.push(u8::try_from(mime.len()).unwrap_or(0));
    out.extend_from_slice(mime);
    out.extend_from_slice(&bytes);
    Ok(tauri::ipc::Response::new(out))
}

/// Uploads to a blob path a method handed out. The body is the raw bytes; the
/// host and path come in the `gd-host` and `gd-path` headers.
#[tauri::command]
async fn gd_put_blob(app: S<'_>, request: tauri::ipc::Request<'_>) -> Result<(), DeckError> {
    let header = |k: &str| {
        request
            .headers()
            .get(k)
            .and_then(|v| v.to_str().ok())
            .map(str::to_string)
            .ok_or_else(|| DeckError::new("app", format!("The upload is missing its {k} header.")))
    };
    let (host, path) = (header("gd-host")?, header("gd-path")?);
    let tauri::ipc::InvokeBody::Raw(data) = request.body() else {
        return Err(DeckError::new("app", "The upload must be bytes."));
    };
    app.deck()?.put_blob(&host, &path, data).await
}

/// Opens a stream (e.g. from `display.start`). Its binary messages go to
/// `on_event` raw, as ArrayBuffers; its end as JSON `{"ended": true}`.
#[tauri::command]
async fn gd_stream_open(
    app: S<'_>,
    host: String,
    path: String,
    on_event: tauri::ipc::Channel<tauri::ipc::InvokeResponseBody>,
) -> Result<String, DeckError> {
    let end = on_event.clone();
    app.deck()?
        .stream_open(
            &host,
            &path,
            move |m| {
                let _ = on_event.send(tauri::ipc::InvokeResponseBody::Raw(m));
            },
            move || {
                let _ = end.send(tauri::ipc::InvokeResponseBody::Json(r#"{"ended":true}"#.into()));
            },
        )
        .await
}

/// One JSON input message on an open stream.
#[tauri::command]
async fn gd_stream_send(app: S<'_>, stream: String, text: String) -> Result<(), DeckError> {
    app.deck()?.stream_send(&stream, text).await
}

#[tauri::command]
fn gd_stream_close(app: S<'_>, stream: String) -> Result<(), DeckError> {
    app.deck()?.stream_close(&stream);
    Ok(())
}

/// Wake-on-LAN to a paired PC that's off, with the MACs from its last hello.
#[tauri::command]
fn gd_wake(app: S<'_>, host: String) -> Result<(), DeckError> {
    app.deck()?.wake(&host)
}

/// PCs announcing themselves on the LAN, after listening for `ms` (default 2.5 s).
#[tauri::command]
async fn gd_discover(app: S<'_>, ms: Option<u64>) -> Result<Vec<Found>, DeckError> {
    let wait = std::time::Duration::from_millis(ms.unwrap_or(2500).clamp(500, 10_000));
    app.deck()?.discover(wait).await
}

#[tauri::command]
fn gd_forget(app: S<'_>, host: String) -> Result<(), DeckError> {
    app.deck()?.forget(&host)
}

fn main() {
    tauri::Builder::default()
        // first, so a second launch exits before it opens a window or the key store
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| kiosk::bring_to_front(app)))
        .manage(kiosk::Awake::default())
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::Focused(focused) = event {
                kiosk::focus_changed(window.app_handle(), *focused);
            }
        })
        .setup(|app| {
            let emit = Arc::new(ToWebview(app.handle().clone()));
            let deck = Store::default_dir()
                .map_err(DeckError::from)
                .and_then(|dir| Deck::open(Store::new(dir), &computer_name(), emit, Options::default()));
            app.manage(App(deck));
            // Tauri made the window from tauri.conf.json before this
            kiosk::window_ready(app.handle());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            gd_device_name,
            gd_local_net,
            gd_hosts,
            gd_refresh,
            gd_hello,
            gd_call,
            gd_subscribe,
            gd_unsubscribe,
            gd_pair,
            gd_pair_confirm,
            gd_forget,
            gd_discover,
            gd_wake,
            gd_get_blob,
            gd_put_blob,
            gd_stream_open,
            gd_stream_send,
            gd_stream_close,
            kiosk::deck_fullscreen,
            kiosk::deck_keep_awake,
            kiosk::deck_remote_desktop,
        ])
        .run(tauri::generate_context!())
        .expect("GlassDeck couldn't start");
}
