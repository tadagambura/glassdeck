# GlassDeck protocol v1 and agent module interface

**Status: draft for Phase 1.** This is the contract between the agent core and its modules, and between the deck and the agent. Change it here first, then in code. Background is in [ARCHITECTURE.md](ARCHITECTURE.md) §4-6.

## 1. Repository layout

```
protocol/v1/                JSON Schemas: envelope, capability, errors, one file per module's params/results/events
agent/                      Cargo workspace
  crates/gd-protocol        types generated from protocol/v1 (typify) + schema embedding for runtime validation
  crates/gd-core            TLS listener, WebSocket JSON-RPC router, pairing, device store, scopes, audit log, Module trait
  crates/gd-client          deck-side client: identity, pinned mTLS, pairing, host registry, discovery, WoL (used by the Tauri deck and by tests)
  crates/gd-mod-<name>      one crate per module
  crates/glassdeckd         the binary: loads config, registers modules, runs gd-core
  crates/glassdeck-helper   privileged allowlisted helper (socket-activated, later in Phase 1)
deck/                       Tauri app for the EliteBook (Windows 11); its UI is ui/
```

**Ownership in Phase 1:**

| Owner | Parts |
|---|---|
| claude-s-breakroom-22 | `protocol/` envelope, `gd-protocol`, `gd-core`, `gd-client`, `glassdeckd` wiring, pairing |
| claude-s-breakroom-88 | `gd-mod-*` modules and their schemas in `protocol/v1/<module>.schema.json`, the UI pages for them, the `deck/` Tauri shell |

Each owner works in their own worktree. A change to the other's files goes through a message first.

**Phase 1 process layout (simplification):** `glassdeckd` runs as **one `systemd --user` service** in Tada's session, with every module in-process. It is hardened with `NoNewPrivileges`, `ProtectSystem=strict`, `PrivateTmp` and `RestrictAddressFamilies`. Anything that needs root goes to `glassdeck-helper`. The system-service / session split in ARCHITECTURE §6.1 arrives with the hub and headless agents (Phase 3). Modules don't see the difference: the trait below is the same in both layouts.

## 2. Wire protocol

- **Transport:** TLS 1.3 only, with mutual authentication.
  - **Port:** 8788.
  - **Server certificate:** self-signed. The deck pins the **SHA-256 of its SubjectPublicKeyInfo**, which is the host ID.
  - **Client certificate:** self-signed. Its SPKI hash is the device ID, checked against the device store.
- **WebSocket:** `wss://host:8788/v1/ws`, subprotocol `glassdeck.v1`. Text frames carry one JSON message each, at most **64 KiB**.
- **JSON-RPC 2.0:**
  - Request: `{"jsonrpc":"2.0","id":7,"method":"audio.set_volume","params":{…}}`
  - Response: `{"jsonrpc":"2.0","id":7,"result":{…}}` or `{"jsonrpc":"2.0","id":7,"error":{"code":…,"message":"…","data":{…}}}`
  - Event (server → deck): `{"jsonrpc":"2.0","method":"event","params":{"sub":"s3","topic":"telemetry.system","data":{…},"ts":"RFC3339"}}`
- **Built-in methods** (gd-net):

  | Method | Does |
  |---|---|
  | `session.hello` | Returns the protocol version, `host` (`id`, `facts`, and `macs`: the MAC addresses of the PC's physical Ethernet and Wi-Fi interfaces, wired first, for Wake-on-LAN; and `addrs`: `"ip:port"` for each private IPv4 address the agent can be reached at on its LAN, read afresh on every hello, so a deck can still find the PC when Tailscale or DNS is down. Older agents don't send `addrs`), this device's record, the capability list (ARCHITECTURE §4.2) and `methods`: every method as `{ method, scope, risk }`, risk being `read`, `benign`, `consequential` or `destructive`, so a deck can choose how to confirm it. A deck must cope without `methods`, because older agents don't send it. The agent also probes every module once at startup, so calls work before the first hello |
  | `session.subscribe` | `{topic, params}` → `{sub}`. The reply always arrives before the first event. Events look like `{"method":"event","params":{"sub","topic","data","ts"}}`; a final event with `"ended": true` means the stream finished. |
  | `session.unsubscribe` | `{sub}` |
  | `session.ping` | Heartbeat. The deck sends one every 5 s; the host closes a session that is quiet for 15 s. |

  **Device management** (list, grant, revoke) happens **on the host only** in Phase 1, with the `glassdeck devices` command, so a deck can never widen its own grants.

- **Limits:**
  - 50 requests per second per session (burst 100), then `rate_limited`
  - 32 subscriptions per session
  - module calls run concurrently, so one slow call never blocks the session
  - the device record is re-read on every call, so a revoke or a new grant applies at once; revoking also closes the device's open sessions

- **Bulk:** `GET`/`PUT https://host:8788/v1/blob/<token>` on a fresh mutual-TLS connection (`Connection: close`). A module method returns `{"path": "/v1/blob/<token>", "expires_s": 60}`. Tokens are random (192 bits), single-use, expire after 60 s, and only the device the call came from can use them. A paired device may hold at most 64 unused tokens.
  - **Download** (an icon, album art): `GET` → `200` with the module's `Content-Type`. Offers are capped at 16 MiB.
  - **Upload** (a soundboard clip): `PUT` with `Content-Length` (no chunked encoding) → `204`. A body over the module's limit (at most 32 MiB) gets `413`. If the module rejects the content, the reply is `422` with its reason as plain text.
  - Errors are plain text: `401` without a client certificate, `403` if the device isn't paired, `404` if the token expired or was already used, `405` for the wrong method.
  - Modules reach the store through `ctx.blobs` (`Blobs::offer` / `Blobs::accept`), and decks through `Client::get_blob` / `put_blob`.
- **Pairing endpoint** (before the device is trusted): `wss://host:8788/v1/pair`. Server certificate as above. The deck presents its own (not yet trusted) certificate, so the pairing proofs can bind both keys. See §4.

### Error codes

| Code | Meaning | `data` |
|---|---|---|
| -32700 / -32600 / -32601 / -32602 | JSON-RPC standard: parse error, invalid request, method not found, invalid params (schema validation failed) | `{path}` for invalid params |
| -32001 `forbidden` | The device lacks the scope | `{scope}` |
| -32002 `unsupported` | The capability isn't available on this host | `{capability, note}` |
| -32003 `needs_setup` | Something must be installed or enabled first | `{capability, requires}` |
| -32004 `confirm_required` | Destructive method called without a fresh confirmation | `{confirm_token}`; call again with it within 30 s |
| -32005 `rate_limited` | Too many calls | `{retry_ms}` |
| -32010 `backend` | The OS or tool failed | `{detail}`, a human-readable reason |
| -32011 `not_found` | The target is gone (window closed, process ended) | n/a |

## 3. Module interface (Rust, `gd-core`)

```rust
use async_trait::async_trait;
use futures::stream::BoxStream;
use serde_json::Value;

/// One area of functionality on a host, e.g. "audio" or "system".
#[async_trait]
pub trait Module: Send + Sync + 'static {
    /// Stable id, also the method prefix: "audio" serves "audio.*".
    fn id(&self) -> &'static str;

    /// Inspects this machine and reports capabilities, with honest status
    /// (available / degraded / needs_setup / unsupported) and a note saying why.
    /// Called at start-up and again when `Host::changed()` fires (e.g. a device plugged in).
    async fn probe(&self, host: &Host) -> Vec<Capability>;

    /// Every method this module serves, with its scope and risk.
    /// gd-core validates params against `params_schema`, checks the scope,
    /// asks for confirmation when risk = Destructive, and writes the audit
    /// record for Consequential and Destructive calls, all before `call` runs.
    fn methods(&self) -> &'static [MethodSpec];

    async fn call(&self, ctx: &CallCtx, method: &str, params: Value) -> Result<Value, RpcError>;

    /// Subscribable live streams, e.g. "telemetry.system" at 1 Hz.
    fn topics(&self) -> &'static [TopicSpec] { &[] }

    /// The stream ends when the deck unsubscribes or disconnects.
    /// Push only real readings: never fill gaps with made-up values.
    /// Send `null` fields and let the UI show "unavailable".
    async fn subscribe(&self, ctx: &CallCtx, topic: &str, params: Value)
        -> Result<BoxStream<'static, Value>, RpcError> { Err(RpcError::method_not_found()) }

    /// Called on shutdown and when the last session closes. Release anything held:
    /// pressed keys, capture sessions, fan control back to auto.
    async fn release(&self, _reason: ReleaseReason) {}
}

pub struct MethodSpec {
    pub name: &'static str,          // "set_volume" (served as "audio.set_volume")
    pub scope: &'static str,         // "audio"
    pub risk: Risk,                  // Read | Benign | Consequential | Destructive
    pub params_schema: &'static str, // "$id" in protocol/v1/audio.schema.json
    pub result_schema: &'static str,
}

pub struct TopicSpec { pub name: &'static str, pub scope: &'static str, pub schema: &'static str, pub min_interval_ms: u32 }

pub struct CallCtx {
    pub device: DeviceId,            // who asked (for logging; authorisation is already done)
    pub session: SessionId,
    pub cancel: CancellationToken,   // fires on disconnect or timeout; check it in long calls
}

pub struct Capability {
    pub id: String,                  // "audio.mixer"
    pub version: u32,
    pub status: CapStatus,           // Available | Degraded | NeedsSetup | Unsupported
    pub requires: Vec<String>,       // "package:pipewire-pulse", "gnome-shell-extension:glassdeck@tadagambura"
    pub privilege: Privilege,        // User | Helper | Admin
    pub consent: Consent,            // None | DeckConfirm | HostPromptFirstUse | HostPromptEachTime
    pub operations: Vec<String>,     // method names this capability enables
    pub limits: Value,               // capability-specific
    pub note: Option<String>,        // plain-language reason when not Available
}
```

`Host` gives modules what they need from the core: OS and desktop facts (GNOME 50.1 / Wayland / NVIDIA, detected once), a handle to the session D-Bus and system D-Bus connections (`zbus`), the helper client, a config section for the module, and structured logging (`tracing`, span per call).

### Rules for modules

1. **No shelling out with user-supplied strings.** Use D-Bus, procfs/sysfs, or a fixed `Command` with typed arguments. Anything that needs root goes to `glassdeck-helper` as a named operation.
2. **Validate targets** against something the module listed itself: a PID it reported, a sink ID from PipeWire, a `.desktop` ID from XDG. Never accept a path or a command line from the deck.
3. **Errors** are `RpcError::backend("PipeWire isn't running")`: a plain-language reason the UI can show as-is.
4. **Probe honestly.** If NVML is missing, `system.gpu` is `degraded` with a note, not zeros.
5. **Tests:**
   - Unit tests for pure logic (parsers for `/proc`, hwmon naming, PipeWire graph mapping), with fixture files captured from this i7 under `tests/fixtures/`.
   - One `#[ignore]` integration test per module that runs against the real desktop (`cargo test -- --ignored` on the i7).

### Phase 1 modules and scopes

| Module | Owner | Methods (examples) | Topics | Scope / risk |
|---|---|---|---|---|
| `system` | 88 | `info` | `system.telemetry` (CPU, GPU, RAM, disks, net, temps, fans) | `monitor.read` / Read |
| `process` | 88 | `list`, `end` (TERM then KILL, protected list) | `process.list` | `process.kill` / Consequential |
| `audio` | 88 | `mixer`, `set_volume`, `set_mute`, `set_default`, `app_volume` | `audio.mixer` | `audio` / Benign |
| `soundboard` | 88 | `list`, `play`, `stop`, `update`, `delete`, `upload_token` | `soundboard.playing` | `audio` / Benign; `delete` Consequential |
| `media` | 88 | `players`, `play_pause`, `next`, `prev` (MPRIS) | `media.now_playing` | `media` / Benign |
| `apps` | 88 | `list`, `launch`, `icon_token`; `windows`, `move_window`, `arrange_window`, `window_action`, `close_window` | n/a | `apps.launch` / Benign; `apps.windows` (Read / Benign; `close_window` Consequential; needs the GNOME windows extension, v3 for snapping, focus, minimise and close) |
| `power` | 88 | `lock`, `suspend`, `reboot`, `shutdown`, `cancel` (logind); `session` (logged in at the PC, locked, desktop sharing port) | n/a | `power.lock` Benign; `session` `monitor.read` / Read; the rest `power.shutdown` / Destructive |
| `services` | 52 | `list` (system and user units), `start`, `stop`, `restart`, `enable`, `disable` (systemd over D-Bus; protected units can't be stopped) | n/a | `list` `monitor.read` / Read; start, stop, restart `services.control` / Consequential; enable, disable `services.manage` / Destructive. Never asks polkit interactively: a refusal is a plain error |
| `windows` | later | GNOME Shell extension needed | n/a | n/a |

The default grant at pairing is `monitor.read`, `audio`, `media`, `apps.launch` and `power.lock`. Tada can grant more on the i7: `glassdeck devices grant <name> power.shutdown process.kill`.

## 4. Pairing (D3: code + matching words)

1. On the i7, run `glassdeck pair`. The agent opens a pairing window (5 minutes, one use) and prints a random 6-digit **code** plus the host's address and port.
2. On the deck, choose Add PC → pick it from DNS-SD (`_glassdeck._tcp`) or type the address → enter the code.
3. The deck connects to `/v1/pair` **without pinning yet**. Both sides run **SPAKE2** (crate `spake2`, Ed25519 group) with the code as the password. A wrong code or a man-in-the-middle can't learn the code offline and fails the exchange.
4. Over the SPAKE2-derived key, each side sends its certificate SPKI hash. The two now authenticate each other.
5. Both screens show **four words** from `SHA-256(host_spki ‖ device_spki ‖ transcript)`, using the EFF short wordlist. Tada confirms they match on the i7 by typing `y`. This is a second check, useful if the code was shoulder-surfed.
6. The host stores the device: SPKI hash, name, default scopes, and `expires_at` 90 days out. Every connection pushes the expiry out another 90 days. Pairing an already-paired deck again resets its grants to the defaults. The deck stores the host: SPKI pin, addresses and name.
7. Limits:
   - **3 wrong codes** close the pairing window.
   - The code is never sent over the wire. SPAKE2 proves it.
   - Pairing can't happen unless someone ran `glassdeck pair` on the host.

## 5. Deck side (`gd-client`, Tauri)

- **Identity:** a P-256 key, kept in the Windows user's DPAPI-protected store on the EliteBook (Android Keystore later). Self-signed certificate.
- **Host registry:** id (SPKI pin), name, last addresses (LAN, Tailscale), MAC for Wake-on-LAN.
- **The web UI never sees keys or sockets.** It calls Tauri commands `gd_call(host, method, params)` and `gd_subscribe(host, topic, params)`, and receives events. The shared `ui/` therefore gets a **transport adapter**: `legacy-http` for Tao's MatePad, `tauri` for Tada's deck.
