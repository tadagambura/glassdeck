# Deck client: the transport adapter and the EliteBook shell

**Status: plan for Phase 1** (owner: claude-s-breakroom-1c, "session 3"; the Linux pages built on the adapter are claude-s-breakroom-88's). It builds on [PROTOCOL.md](PROTOCOL.md) §5.

There is one `ui/` and two decks:

| Deck | Shell | Talks to | Adapter |
|---|---|---|---|
| The original MatePad deck (Android 10) | the existing WebView app | Windows PC on the legacy HTTP API (port 8787, PIN) | `legacy-http` |
| The owner's HP EliteBook in tablet mode (Windows 11), later a tablet | `deck/`, a Tauri 2 app | the i7 on protocol v1 (mTLS WebSocket, port 8788) | `tauri` |

## 1. The adapter interface

`ui/transport.js` sets `window.GD`, chosen at start-up: `tauri` when `window.__TAURI_INTERNALS__` and `window.__TAURI__` exist, otherwise `legacy-http`. `dev/transport.test.mjs` tests both kinds, and CI runs it.

```js
GD = {
  kind,                                            // 'legacy-http' | 'tauri'
  hosts(),                                         // -> [{ id, name, addr, online }]   (legacy: the one saved PC)
  hello(host),                                     // -> { protocol, host: { id, facts }, device, capabilities }
  call(host, method, params),                      // -> result, or throws GdError { kind, code, message, data }
  subscribe(host, topic, params, onData, onStatus), // -> Promise<stop()>. onStatus('reconnecting' | 'live' | 'ended', err)
  pair(addr, code, name, { onWords, onStatus }),   // onWords(words) -> Promise<bool>; onStatus('approve_on_pc')
  cancelPair(), forget(host), deviceName(),
  legacy: { configure({ host, pin, port }), request(path, opts) },  // legacy-http only: the old API, with the PIN
  CODES, GdError,
};
```

Not built yet: `blobUrl(host, token)` and `upload(host, method, params, file)` (sound files and icons over v1). They arrive with the first page that needs them.

In the deck app, `app.js` starts `deckBoot()` (`ui/deck.js`) instead of `boot()`, once every script has loaded. `deck.js` holds the deck's own screens: adding a PC (address and code, the four words, approval on the PC), the paired-PC list, and a first Home. That Home shows the PC's capabilities with their notes and live `system.telemetry`. Linux pages use `GD` and `deckCall(method, params, ask)`. That asks before a destructive call and retries it with `$confirm`; it resolves to `null` if the person says no. Each page is its own file, `ui/deck-<page>.js`, listed in `index.html` after `deck.js`, and registers itself:

```js
deckPage({ id: 'health', label: 'Health', parent: 'home', cap: 'system.telemetry', order: 10,
  render(section) { /* fill it */ return () => { /* stop subscriptions and timers */ }; } });
```

**Navigation.** The sidebar has exactly five main pages, from Tada's brief: **Home, Media, My Apps, Displays, Cyber Networking** (`DECK_MAIN`). Nothing else goes in the main navigation. Every page is a tab inside one of them, named by its `parent`. A main page with more than one tab shows a tab strip and remembers the last tab used. A tab shows only when its `cap` isn't `unsupported` on the PC; `showUnsupported: true` keeps it, so it can say why. A page with no `parent` is an optional module: it is listed under **More** in the sidebar, never among the five.

| Main page | Tabs |
|---|---|
| Home | Overview, Dashboards (the widget layout), Health, Processes, Power |
| Media | Now playing, Sound |
| My Apps | My Apps |
| Displays | Monitors (not built yet: info and arrangement), Extra display |
| Cyber Networking | Network (not built yet), Services |

A tab that isn't built says so, with no made-up data. A horizontal swipe on the page area (at least 80 px, mostly sideways, under 0.7 s) moves to the next or previous main page, wrapping around. Swiping is off on the Extra display tab and while it runs, while a dashboard is in edit mode, with a sheet open, and when the finger starts on an input, slider, canvas or `[data-noswipe]`. `deckOnTele(fn)` shares the one `system.telemetry` subscription, and `deckCap(id)` reads a capability.

Rules:
- **Pages only use `T`.** No `fetch`, no PIN and no host address in page code, so the PIN-handling code lives in `legacy-http` alone.
- **Errors carry PROTOCOL §2 codes.** `legacy-http` maps HTTP 401 → `forbidden`, a timeout → `backend` "didn't answer in time", and 400 → `backend` with the server's text. Pages show `message` as is.
- **Capabilities drive the UI.** A page or button only appears when `hello()` lists its capability as `available`. `degraded` and `needs_setup` show the capability's `note`. This replaces checks like `S.mac && N.wake`.

## 2. `legacy-http`: v1 names over the old API

**Built so far:** `app.js`'s `api()` goes through `GD.legacy.request` and behaves as it always did. `GD.call` maps `media.play_pause` / `next` / `prev` and `power.*` to `POST /control`. Any other v1 name throws `unsupported` with a plain reason. The old server has no delays, so `delay_s` on `power.reboot` and `power.shutdown` is ignored there. The rest of this table is still the plan. It only gets built if a shared page needs it on a Windows PC, which may never happen: Tao's side is frozen.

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

**Trying the deck UI without the app:** `node dev/mock-server.mjs`, then open `/ui/?mock=deck`. The mock server adds `dev/deck-mock.js`, a fake Tauri bridge with a paired i7, telemetry, pairing (code 123456), discovery, wake and blobs. Use `&pcs=0` for a first run and `&offline=1` for a PC that's off. Pages add canned answers with `GD_MOCK.on(method, fn)`, `GD_MOCK.topic(name, fn)` and `GD_MOCK.blob(path, mime, bytes)`; the comment at the top of the file has the details. The app itself never loads it.

## 3. `tauri`: the EliteBook deck (`deck/`)

- **Build:**
  - Tauri 2, a Rust shell with `gd-client` as a dependency, and `ui/` as the frontend dist. No bundler is needed for now: the UI is plain files.
- **Code:**
  - `deck/core` (crate `gd-deck`) holds all the state and none of the UI: the sealed identity, the host registry, one session per PC (opened on first use, reopened when it drops), subscriptions and pairing. It's tested on Linux and Windows against a real `gd-net` server.
  - `deck/app` is the Tauri shell: a thin layer of commands over `gd-deck`.
- **Commands the UI calls** (errors are `{kind, message, code?, data?}`; `kind` is `rpc`, `connect`, `refused`, `pairing`, `closed`, `unknown_host`, `busy` or `storage`, and `rpc` errors carry the PROTOCOL §2 `code`):
  - `gd_hosts` → `[{id, name, addr, via?, online, can_wake}]`. `via` is the address the open session uses: `addr`, or a LAN one (below).
  - `gd_refresh` → the same list after asking every paired PC at once. `online` in `gd_hosts` only means a session is open; this listens for PCs on the LAN for 1.5 s, pings open sessions (one that answers is kept as it is, one that doesn't within 4 s is dropped) and connects to the rest. Home's **Refresh** button runs it, then asks the PCs that answered for `net.snapshot` and says who is online, off, or only on Tailscale (`ui/deck-refresh.js`). Sessions also end by themselves when a ping goes unanswered for 15 s, so one cut off by sleep or a change of network doesn't keep looking open.
  - `gd_hello(host)`, `gd_call(host, method, params)`.
  - `gd_subscribe(host, topic, params)` → a sub id, and `gd_unsubscribe(sub)`. Events arrive on `gd:event` as `{sub, data}`. If the session drops, the deck resubscribes on its own and says so with `{sub, status: "reconnecting" | "live"}`. A last `{sub, ended: true, error?}` means the PC finished the stream or refused to restart it.
  - `gd_pair(addr, code, name)` → the new host. While it runs, `gd:pair-words` carries `{words}`. The UI shows them and answers with `gd_pair_confirm(matches)`; `false` also cancels. Then `gd:pair-status` `{stage: "approve_on_pc"}` means it now waits, up to about two minutes, for the owner on the PC.
  - `gd_forget(host)` drops the PC from the deck. The PC keeps its record of the deck until `glassdeck devices revoke`.
  - `gd_discover(ms?)` → `[{ name, id, addrs, paired }]`: listens for `_glassdeck._tcp` (DNS-SD, the `mdns-sd` crate) for `ms` (default 2.5 s). `addrs` is best first: 192.168/10.x, then other IPv4 (container bridges such as 172.17.0.1 last among them), then IPv6, then loopback; link-local IPv6 is left out. **Add a PC** lists what it finds, and one unpaired PC is filled in automatically. A found PC is only a hint: pairing still needs the code and the words. For a paired PC whose saved IP is no longer among those it answered from, the deck saves the new IP and reconnects; the pinned key still decides who the PC is. A saved name like `pc.lan:8788` is never replaced.
  - `deck_fullscreen(on)` → whether it's full screen now, and `deck_keep_awake(on)`, which keeps the screen on and the laptop awake (`SetThreadExecutionState`), only while the deck window has focus. The UI calls them as `GD.app.fullscreen` / `GD.app.keepAwake`. Both are on by default and can be turned off in the sidebar's **This deck** sheet; with a keyboard, holding Esc for 2 s also leaves full screen.
  - `gd_get_blob(host, path)` / `gd_put_blob` (PROTOCOL §2 Bulk), called from the UI as `GD.getBlob(host, path)` → `{ mime, bytes }` and `GD.putBlob(host, path, bytes)`. Bytes cross the IPC raw, never as JSON arrays. The download is one buffer: a byte with the content type's length, the content type, then the content. The upload's body is the bytes, with `gd-host` / `gd-path` headers. `gd-deck` accepts only `/v1/blob/<token>` paths, so the web view can't reach any other URL on the PC. The PC's refusal (413 too big, 422 wrong content) comes back as kind `refused` with its text. The legacy transport has no `getBlob`, so pages feature-detect it.
  - `gd_wake(host)`: Wake-on-LAN. The deck remembers the PC's `host.macs` from every `session.hello` (in `hosts.json`; `hosts()` shows `can_wake`) and sends the magic packet three times to 255.255.255.255:9 and to the /24 broadcast of each private IPv4 it knows for the PC. That only reaches the deck's own network, so the UI (`deckPowerOn`) first looks for an online paired PC that lists the sleeping one in its known hosts and has it send the signal (`net.wake`). In the UI, **Wake PC** appears in the offline banner when `can_wake`. The deck then asks the PC quietly for two minutes and connects once it answers. If it doesn't, the banner says who sent the signal and what to check.
- **Storage:** `%APPDATA%\GlassDeck\identity.sealed` (certificate and key as PEM, sealed with DPAPI for the current user, with app-specific entropy) and `hosts.json` (pins, names, addresses; nothing secret).
  - **More than one address:** `addr` is where the PC was paired, often a tailnet name. `lan` (optional, up to 4) holds its LAN addresses, so the deck still reaches it at home when Tailscale is down. The deck fills `lan` in from every `session.hello` (`host.addrs`), or from discovery when none it knows is still right. Files without `lan` load as before. To connect, it tries `addr`, then each `lan` address 500 ms later, and uses the first where the PC proves the pinned key. The pin is the same at every address, so a stranger at a LAN address is refused and can't hold up the others. If none works, the error shown is `addr`'s. A dropped session reconnects the same way.
  - A key file that won't open is an error, never a reason to make a new key, because a new key would silently unpair the deck from every PC.
- **Keys:**
  - The P-256 device key lives with Windows DPAPI (`gd-deck`), never in the web view.
  - The web view gets no network permission beyond the Tauri IPC, so a compromised page can't reach the agent directly.
- **Window:**
  - Borderless full-screen, with `Esc` held for 2 s to leave.
  - One copy at a time (`tauri-plugin-single-instance`): launching GlassDeck again brings the open window to the front. CI launches the built app five times at once to check it.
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

### Extra Display (docs/DISPLAY.md §4)

- **Page:** `ui/deck-display.js` registers the **Extra display** page (`display.virtual`). **Start** calls `display.start` with this screen's size in physical pixels (`screen` × `devicePixelRatio`, made even, capped at 3840×2160) and `scale`, then opens the stream full screen.
- **Stream:** `GD.openStream(host, path, onData, onEnd)` → `{ send(obj), close() }`. In the app, `gd_stream_open` passes the binary messages to a Tauri `Channel` as raw ArrayBuffers. Input goes back with `gd_stream_send` as JSON text, and `gd_stream_close` ends it. The deck opens the wss itself, because the web view holds no key.
- **Decoding:** `DeckDisplay` feeds each message to WebCodecs `VideoDecoder` (Annex-B, `optimizeForLatency`). It asks `isConfigSupported` for `prefer-hardware` and falls back to software.
  - It drops deltas until a key frame arrives. When the decode queue grows past 3, it skips deltas and asks for a `keyframe`.
  - On a decoder error it resets and asks for a key frame. After 3 errors it ends, saying why. A `0x05` goodbye ends it with the PC's reason.
- **Pointer:** the deck draws the PC's pointer itself, as an `<img>` scaled onto the letterboxed picture (`0x04`).
- **Input:** touch → `touch` (per pointer id). Mouse and pen → `pointer` with `buttons`, moves sent once per animation frame. Wheel → `wheel` in pixels. Keys → `key` with evdev codes.
- **Ending it:** hold the corner button for 1 s, or hold Esc for 2 s. A short Esc goes to the PC. Switching PCs also ends the display.
- **Tests:**
  - `dev/display.test.mjs` runs `DeckDisplay` with a stub decoder.
  - `/ui/?mock=deck` runs it for real: the mock encodes a fake desktop with the browser's `VideoEncoder` and echoes input back as the pointer and touch spots.

## 4. Order of work

1. Write `ui/transport.js` with `legacy-http` only. Move every `api()` call in `ui/*.js` behind `T`. The MatePad deck must behave exactly as before; CI and the MatePad check prove it.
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
