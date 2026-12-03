# Deck client: the transport adapter and the EliteBook shell

**Status: plan for Phase 1** (owner: claude-s-breakroom-88). It builds on [PROTOCOL.md](PROTOCOL.md) §5.

There is one `ui/` and two decks:

| Deck | Shell | Talks to | Adapter |
|---|---|---|---|
| The original MatePad deck (Android 10) | the existing WebView app | Windows PC on the legacy HTTP API (port 8787, PIN) | `legacy-http` |
| The owner's HP EliteBook in tablet mode (Windows 11), later a tablet | `deck/`, a Tauri 2 app | the i7 on protocol v1 (mTLS WebSocket, port 8788) | `tauri` |

## 1. The adapter interface

Today `ui/app.js` calls `api(path, opts)` and polls on timers. It becomes one object, chosen at start-up. That's `tauri` when `window.__TAURI_INTERNALS__` exists, otherwise `legacy-http`:

```js
// ui/transport.js
const T = {
  kind,                                   // 'legacy-http' | 'tauri'
  hosts(),                                // -> [{ id, name, online }]   (legacy: the one saved PC)
  hello(host),                            // -> capability document (legacy: built from /hello + /layout)
  call(host, method, params),             // -> result, or throws GdError { code, message, data }
  subscribe(host, topic, params, onData), // -> unsubscribe()
  blobUrl(host, token),                   // -> URL the UI can put in <img>/<audio>   (tauri: asset protocol)
  upload(host, method, params, file),     // upload_token + PUT            (legacy: POST /sound/upload)
};
```

Rules:
- **Pages only use `T`.** No `fetch`, no PIN and no host address in page code, so the PIN-handling code lives in `legacy-http` alone.
- **Errors carry PROTOCOL §2 codes.** `legacy-http` maps HTTP 401 → `forbidden`, a timeout → `backend` "didn't answer in time", and 400 → `backend` with the server's text. Pages show `message` as is.
- **Capabilities drive the UI.** A page or button only appears when `hello()` lists its capability as `available`. `degraded` and `needs_setup` show the capability's `note`. This replaces checks like `S.mac && N.wake`.

## 2. `legacy-http`: v1 names over the old API

The UI is written against v1 method and topic names. `legacy-http` translates them for Windows PCs, so new UI code never has two paths.

| v1 | Legacy |
|---|---|
| topic `system.telemetry` | poll `GET /state` (2 s) + `GET /health` (6 s), reshaped to `TelemetryEvent` |
| `process.list`, topic `process.list` | `GET /processes` |
| `process.end {pid, start_ticks}` | `POST /endtask {name}`. Legacy ends by **name**, so the adapter looks the name up from the last list. |
| `audio.mixer`, topic `audio.mixer` | `GET /mixer` (poll 1.5 s) |
| `audio.set_volume` / `set_mute` / `set_default` / `app_volume` | `POST /mixer {op: volume / mute / device / appvolume / appmute}` |
| `soundboard.list` / `play` / `stop` / `update` / `delete` / `set_volume` | `GET /sounds`, `POST /sound {op}` |
| `soundboard.upload_token` + PUT | `POST /sound/upload?name=` |
| topic `soundboard.playing` | `state.playing` from the `/state` poll |
| `media.play_pause` / `next` / `prev` | `POST /control {type: media, value: playpause / next / prev}` (media keys) |
| `apps.list` / `apps.launch` | `GET /apps`; launching goes through a tile, `POST /action {id, action: open}` |
| `power.lock` / `suspend` / `reboot` / `shutdown` / `cancel` | `POST /control {type: power, value: lock / sleep / restart / shutdown / cancel}` |
| (Windows only) displays, windows, cooling, lighting, tiles | stay as legacy calls under a `legacy.*` namespace, until Phase 2 ports them to v1 |

The pairing, reconnect and PC-identity code from PR #16 moves into this adapter unchanged.

## 3. `tauri`: the EliteBook deck (`deck/`)

- **Build:**
  - Tauri 2, a Rust shell with `gd-client` as a dependency, and `ui/` as the frontend dist. No bundler is needed for now: the UI is plain files.
- **Commands the UI calls:**
  - `gd_hosts`, `gd_hello`, `gd_call`, `gd_subscribe` / `gd_unsubscribe`. Events arrive on `gd://event/<sub>`.
  - `gd_pair_start(addr)`, `gd_pair_code(code)` → four words, then `gd_pair_confirm`.
  - `gd_wake(host)` sends Wake-on-LAN.
  - `deck_fullscreen(on)`, `deck_keep_awake(on)`.
- **Keys:**
  - The P-256 device key lives with Windows DPAPI (`gd-client`), never in the web view.
  - The web view gets no network permission beyond the Tauri IPC, so a compromised page can't reach the agent directly.
- **Window:**
  - Borderless full-screen, with `Esc` held for 2 s to leave.
  - **Keep awake** uses `SetThreadExecutionState`, only while the deck is in front.
  - The EliteBook's screen sets the layout. Its CSS-px size is checked on the device first, the same way the MatePad's 1024×640 was.
- **Touch:**
  - The UI already uses pointer events.
  - Windows edge swipes are suppressed in full-screen with `SetWindowFeedbackSetting` / kiosk-style flags where Windows allows. Otherwise they're documented.
- **Things the Android bridge (`window.Native`) did today**, and what replaces them:
  - `localIp` scan → DNS-SD in `gd-client`.
  - `wake` → `gd_wake`.
  - `haptic` → none (the EliteBook has no motor).
  - `browse` (sound sites) → a second Tauri window with the same download interception.
  - `open on this tablet` → `shell.open`.
- **Install:** an MSI from CI (`tauri build`), signed later. Updates use Tauri's updater with a signed manifest, or plain MSI upgrades to start with.

## 4. Order of work

1. Write `ui/transport.js` with `legacy-http` only. Move every `api()` call in `ui/*.js` behind `T`. the MatePad deck must behave exactly as before; CI and the MatePad check prove it.
2. Write the module schemas and examples (done: `protocol/v1/*.schema.json`, `protocol/v1/examples/`). The UI's `legacy-http` reshaping is tested against those examples.
3. Once `gd-core` compiles:
   - build the `gd-mod-*` crates against the fixtures in `agent/crates/gd-mod-*/tests/fixtures/i7/`;
   - add one `#[ignore]` live test each on the i7.
4. `deck/` shell: pairing screens, then Home/Health on `system.telemetry`, Sound on `audio.*` and `soundboard.*`, then media, apps and power.

## 5. Fixtures

Captured on the i7 on 2026-12-03 and scrubbed before commit: user and host names, MAC and IP addresses, GPU serial and UUID, machine-id, stream titles and process paths. Re-scrub any new capture the same way before committing.

| Module | Files |
|---|---|
| system | `proc/{stat,meminfo,loadavg,uptime,net/dev,diskstats,cpuinfo}`, `sys/class/hwmon/*` (acpitz, nct6687, coretemp, nvme, iwlwifi), `nvidia-smi-q.xml` |
| process | `proc/1` and a `sleep` process (`stat`, `status`, `comm`, `cmdline`, `statm`) |
| audio | `pw-dump.json`, `wpctl-status.txt` (one HDMI output, no inputs: a real case the UI must handle) |
| apps | Nautilus and Firefox (snap) `.desktop` files |
| power | logind `Can*` answers and session properties |
| media | none yet: no MPRIS player was running. Capture `busctl --user` output while something plays. |
