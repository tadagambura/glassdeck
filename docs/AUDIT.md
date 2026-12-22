# GlassDeck: Stage 1 repository audit

Audited: `main` at `26441b8` (PR #18), 2026-12-03.
Scope: every file in the repository, the CI workflow and its recent runs, and the primary Linux target (this i7), which was probed read-only.

Companion documents: [ARCHITECTURE.md](ARCHITECTURE.md) (the design and its decisions) and [ROADMAP.md](ROADMAP.md) (status and open items).

> **Since this audit (status 2026-12-09).** This is a snapshot of Tao's Windows PC server and tablet as they were on 2026-12-03; line numbers point at that commit. Tada's setup was built new on protocol v1 (mutual TLS, a key per deck, scopes, an audit log), so S1, S3 and S14 don't apply to it, but **they still apply to Tao's PC server**, which keeps the PIN over plain HTTP. Of the findings, only **S9** (pinned, checked downloads) has been fixed on Tao's side. The rest are the open Phase 0 items in ROADMAP.md. The open questions in §9 were answered by spike X1 (DISPLAY.md).

---

## 1. Snapshot

| | |
|---|---|
| Size | ~7,200 lines of hand-written code in 15 source files (fonts and icons excluded) |
| History | 83 commits and 18 merged PRs over 2026-12-02 and 2026-12-03 |
| Version | `0.2.0` (server `pc/GlassDeck.ps1:20`, UI `ui/app.js:6`) |
| Platforms | One Windows PC (host) and one Android tablet (client). No Linux code exists. |
| Licence | **None.** The repository has no LICENSE file. This matters before taking GPL dependencies (§8). |

| Component | Files | Lines | Language |
|---|---|---|---|
| Windows host server | `pc/GlassDeck.ps1` | 1,512 | Windows PowerShell 5.1 |
| Win32 helpers | `pc/GlassDeck.Native.cs` | 301 | C#, compiled at start-up by `Add-Type` |
| Audio helpers | `pc/GlassDeck.Audio.cs` | 394 | C# (Core Audio COM, MCI) |
| Installer / uninstaller | `pc/install.ps1`, `install.cmd`, `start.cmd`, `uninstall.ps1` | 229 | PowerShell, batch |
| Tablet UI | `ui/app.js`, `ui/sound.js`, `ui/hmac.js`, `ui/*.css`, `ui/index.html` | 3,174 | Plain JS/CSS/HTML, no build step |
| Android shell | `MainActivity.java`, `BrowseActivity.java`, manifest | 559 | Java, built without Gradle |
| Dev mock PC | `dev/mock-server.mjs` | 318 | Node.js |
| CI | `.github/workflows/ci.yml` | 320 | GitHub Actions |

---

## 2. Current architecture

```
 Android tablet (MatePad, 1024×640 CSS px)                 Windows PC
┌──────────────────────────────────────────┐   HTTP :8787  ┌───────────────────────────────────────────┐
│ MainActivity (Java)                       │  JSON, PIN in │ GlassDeck.ps1  (user session, not admin)  │
│  └ WebView ← file:///android_asset/ui     │  X-Deck-Pin   │  HttpListener, one request at a time      │
│      app.js / sound.js  (all logic,       │ ────────────► │  ├ GlassDeck.Native.cs  (Win32: windows,  │
│      polling, pairing, discovery)         │  polls: state │  │   media keys, icons, DPI)              │
│      localStorage: host, PIN, pairKey     │  2 s, windows │  ├ GlassDeck.Audio.cs   (Core Audio, MCI) │
│  └ "Native" JS bridge: vibrate, WoL,      │  2 s, health  │  ├ config.json  (layout, PIN, pairKey)    │
│    launch tablet app, localIp, browse     │  6 s          │  └ cooling loop (runs between requests)   │
│ BrowseActivity: sound sites → PC upload   │               │        │ HTTP 127.0.0.1:8085 (no auth)    │
└──────────────────────────────────────────┘               │        ▼                                   │
                                                            │  LibreHardwareMonitor (admin, at log-on)  │
                                                            │  OpenRGB --server 127.0.0.1 (admin)       │
                                                            └───────────────────────────────────────────┘
```

**How it works today**

- **Server.** `GlassDeck.ps1` is an `HttpListener` loop in a single thread (`:1495-1507`). While no request is waiting, it runs `Update-Cooling` (fan curves) and `Update-Sounds` every 500 ms. Each request is handled to completion before the next is accepted.
- **Protocol.** About 25 ad-hoc REST endpoints, JSON in and out, no version in the path (§3). The tablet polls; nothing is pushed.
- **Auth.** One 6-digit PIN per PC, sent on every request in the `X-Deck-Pin` header or the `?pin=` query string (`:1285-1296`). After pairing, the tablet also holds a 32-byte `pairKey`. It is used only to check that a PC is the paired one (an HMAC proof on `/hello`) before the tablet sends it the PIN.
- **Discovery.** The tablet sweeps its /24 with `/hello` (48 parallel workers, `app.js:1646`). If the saved address stops answering, it hunts for the PC again with exponential back-off.
- **State.** Layout and preferences live in `pc/config.json` on the PC. The tablet caches the layout and stores its credentials in WebView `localStorage` (`app.js:15-37`).
- **Hardware.** Readings come from LibreHardwareMonitor's JSON web server. Fan and pump control go through that server's unauthenticated `Sensor?action=Set` endpoint. Lighting shells out to `OpenRGB.exe --client`.

---

## 3. Functionality inventory (all of it must survive)

| Area | Endpoints | Behaviour worth preserving |
|---|---|---|
| Identity / pairing | `GET /hello` (no auth), `GET /pair` | `pcId`, HMAC proof against a tablet nonce, MAC address for Wake-on-LAN |
| Layout | `GET /layout`, `POST /rename`, `PUT /tile` | Pages and tiles are server-side. New tiles can only be **installed** Start-menu apps, never commands (`:1216-1219`) |
| App tiles | `POST /action` (open, move, close, kill, restart, uninstall), `GET /apps`, `GET /icon` | Launch onto a chosen monitor and wait for its window. Uninstall opens the app's own uninstaller on the PC |
| Windows / Displays | `GET /windows`, `POST /window`, `POST /windows/closeall`, `GET /monitors` | Zone snapping (halves, quarters, portrait top and bottom), minimise, focus, polite close-all with a keep-open list |
| Health / Task Manager | `GET /health`, `GET /processes`, `POST /endtask` | Language-independent CIM counters, a protected-process list, warnings |
| Cooling | `POST /control` type `fan`, `fancurve`, `pump`, `pumpheader` | Curves with a 20 % floor (50 % on CPU headers until the pump header is confirmed) and 100 % at 85 °C. Ramps up fast and down slowly. **Backs off when GIGABYTE Control Center changes a fan** (drift detection, `:524-545`). Hands control back to the BIOS on exit |
| Lighting | `POST /control` type `rgb` | One colour to every OpenRGB device |
| Media / power | `POST /control` type `media`, `power` | Media keys. Lock, sleep, and restart or shutdown after a 10 s delay with cancel |
| Sound | `GET/POST /mixer`, `GET/POST /sound`, `POST /sound/upload` | Per-app volume and mute, default device switching, soundboard with magic-byte file validation and an 8 MB cap, delete to the Recycle Bin |
| Tablet-only | `Native.*` bridge | Haptics, Wake-on-LAN, open the same app on the tablet, dim to a clock, keep the screen on, in-app sound-site browser |

Pages today: **Home** (dashboard), **Media**, **My Apps**, **Displays**, **Sound**, plus Tools (SYS HEALTH, Processes, Fan curves, Settings). The brief lists four pages, but **Sound** also exists and is kept (it becomes the base of Audio Studio).

---

## 4. Security assessment

These findings come from reading the code. None was exploited. Severity is rated for this deployment (a home LAN, one user) and for what the brief adds (remote shells, packet capture, a hub with fleet control). Several are acceptable for a remote control on a trusted LAN but **block** the expanded scope.

| # | Finding | Evidence | Severity now → with new scope |
|---|---|---|---|
| S1 | **Plain HTTP carries the long-lived secret on every request.** Anyone who can see the Wi-Fi traffic (a guest, a compromised IoT device, ARP spoofing) gets the PIN, and `/pair` hands over the `pairKey` in clear. Together they give full control of the PC: launch, kill, power off, file upload. | `GlassDeck.ps1:1285-1296`, `:1377`; `AndroidManifest.xml:16` `usesCleartextTraffic` | Medium → **Blocker** |
| S2 | **The PIN travels in URLs.** Icon `<img src>` URLs carry `?pin=` (`app.js:77-79`), so the PIN can end up in WebView caches and logs. | `app.js:78`, server `:1290` | Low → High |
| S3 | **One shared credential, no per-device identity.** Every tablet uses the same PIN. A single device can't be revoked without re-pairing all of them. The `pairKey` is shared and also only proves the PC to the tablet, not the tablet to the PC. | `:1285-1296`, `app.js:1729-1735` | Medium → **Blocker** |
| S4 | **Weak brute-force limits.** 8 tries per minute **per source IP**, kept in an unbounded hashtable. A LAN attacker with many addresses (IPv6 privacy addresses, DHCP churn) multiplies that. The 6-digit space is 10⁶. The compare is not constant-time (minor). | `:1283-1296` | Low → Medium |
| S5 | **Wildcard CORS plus Private Network Access.** `Access-Control-Allow-Origin: *` and `Allow-Private-Network: true` let any web page, in any browser on the LAN **including the PC's own browser**, call the API and attempt PINs. The 401 versus 200 difference is visible to the page. | `:1265`, `:1353-1358` | Medium |
| S6 | **Broad URL ACL.** `sddl=D:(A;;GX;;;WD)` lets **any local account** register `http://+:8787/`. When GlassDeck isn't running, another local process can take the port and collect PINs from the tablet. The tablet's `/hello` proof check mitigates this only after the `pairKey` upgrade. | `install.ps1:35` | Low |
| S7 | **Firewall rule applies on every profile.** `-RemoteAddress LocalSubnet -Profile Any` means on a public or hotel network, "local subnet" is strangers. This is fine for a desktop and wrong for a laptop. | `install.ps1:38` | Low (desktop) / High (laptop) |
| S8 | **Unauthenticated hardware control on localhost.** LibreHardwareMonitor runs elevated, and its web server accepts `Sensor?action=Set` from any local process, so any user-level program can set fan duty, including 0 %. OpenRGB's SDK server is likewise open on 127.0.0.1. The firewall block rule (`install.ps1:71`) keeps the LAN out, which is good. | `install.ps1:62-75`, `GlassDeck.ps1:494-503` | Medium (thermal safety) |
| S9 | **Unverified downloads run elevated. Fixed for the downloads.** The installer took LibreHardwareMonitor from `releases/latest` and OpenRGB from winget or an MSI, with no hash check, and registers both to run at **Highest** privilege at every log-on. Both are now fixed versions from the projects' own releases. Their SHA-256 is checked in a folder only administrators can change. LibreHardwareMonitor 0.9.6 comes with the PawnIO driver's setup and contains no WinRing0 driver file (looked up in its files, not on a running PC). **Still open:** LibreHardwareMonitor runs elevated from GlassDeck's own `tools` folder. If the user's account can change that folder, so can any program they run. | `install.helpers.ps1`, `install.ps1` | Medium |
| S10 | **No request-size limits on JSON bodies.** `Read-Body` reads the whole stream into memory, so a large POST can exhaust memory. Uploads are capped correctly at 8 MB. | `:1277-1281` vs `:1439-1445` | Low |
| S11 | **Server-side fetch of arbitrary URLs (SSRF).** Sound import fetches any http(s) URL, follows redirects, and can reach LAN-internal and localhost services. Only a valid audio file gets saved and the endpoint needs the PIN, so impact is limited. | `:765-781` | Low |
| S12 | **Credentials in WebView localStorage, app backup on.** PIN and `pairKey` sit in `localStorage` (not hardware-backed), and `allowBackup="true"` means they can leave the device in a backup. | `app.js:15-25`, `AndroidManifest.xml:18` | Low → High |
| S13 | **A powerful JS bridge on a page that renders PC-supplied text.** The `Native` bridge and `setAllowFileAccess(true)` are exposed to the UI, which builds HTML with template strings from PC-controlled data, such as **window titles that web pages control** (a browser tab's title). I checked every `innerHTML` sink: every dynamic value currently goes through `esc()`. This is correct today but fragile: one missed `esc()` becomes script running with the bridge, the PIN and file access. | `MainActivity.java:52,56`; `app.js` (32 `innerHTML` sinks, all escaped) | Low (correct today), structural risk |
| S14 | **No audit trail.** Kill, power, uninstall and close-all leave no record of which device asked. | n/a | Low → High |
| S15 | **CI-built APKs are signed with a throwaway key.** The workflow doesn't pass `GLASSDECK_KEYSTORE`, so each CI APK has a new random signature. It won't install over the tablet's copy, and users can't tell a genuine build from a fake one. The README points users at CI artifacts. | `ci.yml:301-320`, `android/build.sh:43-48` | Low (integrity / UX) |

**Done well, and to keep:**

- Allow-listed actions only: no arbitrary command execution, and tiles are limited to installed apps.
- Protected-process list, and sound files validated by content rather than name.
- HMAC identity proof before re-sending the PIN to a moved PC.
- Helpers firewalled to localhost.
- The GlassDeck task runs **not** elevated (`install.ps1:44`).
- Every HTML sink escaped.

---

## 5. Technical debt and reliability

| # | Issue | Why it matters |
|---|---|---|
| T1 | **One thread serves every request and the fan loop.** A slow request (CIM health ~0.5-1 s, icon extraction, a sound import with a **20 s** timeout, an app launch waiting **9 s** for its window) blocks everything, **including `Update-Cooling`**. While the tablet is driving the fans, a heat spike during a long request isn't answered until the request ends. LHM holds the last duty, so fans don't stop, but the 85 °C override is delayed. | Safety and responsiveness. This is the most urgent reliability fix. |
| T2 | **Polling everything.** State every 2 s, windows every 2 s and health every 6 s, all serialised through T1. | Wasted CPU on both ends and laggy UI. It doesn't scale to several hosts. |
| T3 | **No protocol version or capability discovery.** The UI assumes every endpoint exists. Older-PC fallbacks are ad hoc (`/pair` try/catch). | The brief's capability model needs this first. |
| T4 | **`app.js` is a 2,000-line single script** with global state and HTML in template strings. There are no modules, types or unit tests. | Cyber Networking, dashboards and modules would be built on sand. |
| T5 | **Single-PC client.** `S.host`, `S.pin` and `S.mac` are scalars throughout. | Multi-host needs a client data-model refactor. |
| T6 | **Android build without Gradle** (`aapt2` + `javac` + `d8` by hand). It is neat and tiny, but can't use libraries (OkHttp, AndroidX WebKit, WebRTC, Keystore helpers). | Blocks TLS pinning, `WebViewAssetLoader` and streaming. |
| T7 | **Config is a mutable JSON blob** rewritten whole by many code paths, with ad-hoc migrations (`soundPageAdded`). No schema. | Concurrent writers and upgrades get riskier as the scope grows. |
| T8 | **Error handling returns raw exception text to the client** (`:1504`) and logs nothing on the PC. | Hard to support. Can leak internals. |
| T9 | **Tests run only on real Windows CI.** The endpoint tests (`ci.yml:44-285`) are good, but there are no unit tests for curve maths, drift detection, path validation or UI logic. | These parity tests should become the contract for the port (§ROADMAP Phase 2). |
| T10 | **The mock server synthesises sine-wave telemetry** (`dev/mock-server.mjs:20`). | Fine for UI work. It must never be reachable from a release build, given the brief's "no fake data" rule. |

---

## 6. Dependencies

| Dependency | Where | How | Notes |
|---|---|---|---|
| Windows PowerShell 5.1, .NET Framework 4.x | PC | in-box | `Add-Type` compiles the C# helpers on every start |
| LibreHardwareMonitor 0.9.6 | PC | pinned ZIP, SHA-256 checked, run elevated | Sensors and fan/pump control via its web server |
| OpenRGB 1.1 | PC | pinned MSI, SHA-256 checked, run elevated | Lighting via its CLI client mode |
| GIGABYTE Control Center (optional, coexists) | PC | n/a | Drift detection hands fans back to it |
| FanControl (optional) | PC | `exe`/`args` in config | Legacy hook |
| Android SDK build-tools 36, JDK 21 | build | n/a | `minSdk 29`, target = latest installed |
| Simple Icons (CC0); Wix Madefor Display, Instrument Sans, Source Code Pro (OFL) | UI | bundled | Licences included |
| Myinstants, Pixabay | tablet browser | web | Third-party sites inside `BrowseActivity` |

---

## 7. Build and test process

- **Android:** `android/build.sh` uses whatever build-tools and platform are newest. The version name comes from `app.js`, and the version code is the commit count. It signs with `$GLASSDECK_KEYSTORE` or a local `android/glassdeck.keystore`, which is gitignored; the tablet's install uses the main checkout's key.
- **CI** (`ci.yml`):
  1. Windows: parse every `.ps1`, check the ZIP-guard on `install.cmd` and `start.cmd`, `-SelfTest`, then start the real server and exercise every endpoint (wrong PIN rejected, snap Notepad, End task, the mixer, the sound upload and validation). Fan and pump control are tested against a fake LHM.
  2. Ubuntu: syntax-check all JS, check the 12-cell layout, a 300-case HMAC cross-check against Node's crypto, and confirm icons are regenerated.
  3. Ubuntu: build the APK and upload it as an artifact.
- **Manual:** UI changes are checked at 1024×640 and 640×1024 with DPR 2.5, the MatePad's real viewport.
- **Missing:** unit tests, lint (PSScriptAnalyzer, ESLint), security scanning, signed releases, an installer upgrade path test, and any Linux job.

---

## 8. Platform limitations found

**Windows**

- Single-threaded PowerShell caps throughput and latency (T1).
- `[Windows.Forms.Screen]` gives monitor geometry, but **not** refresh rate, scaling or EDID names, and it can't change the arrangement. Display configuration needs `QueryDisplayConfig` / `SetDisplayConfig` (CCD API).
- Fan control depends on LHM's motherboard support: the GIGABYTE B550M's ITE chip on the Windows PC, the NCT6687 on this i7's MSI board.
- A virtual monitor (Extra Display) needs a kernel-adjacent component: an IddCx user-mode driver. Signing it is the hard part (ARCHITECTURE §D6).

**Android**

- The page is loaded from `file://`, so it is not a secure context. That is why `hmac.js` reimplements SHA-256 (`crypto.subtle` is unavailable).
- `fetch` from the WebView can't pin a self-signed certificate.

**Licensing**

- With no repository licence, adopting GPL components (Sunshine, Moonlight, the OpenRGB SDK in-process, Zeek and Suricata are GPL or BSD) needs a decision. Running them as separate processes avoids linking questions.

---

## 9. Primary Linux target: verified facts

Probed read-only on this machine on 2026-12-03:

| | Found |
|---|---|
| OS | Ubuntu 26.04.1 LTS, kernel 7.0.0-44 |
| Session | GNOME Shell **50.1** on **Wayland** (`XDG_CURRENT_DESKTOP=ubuntu:GNOME`), Mutter 50.1 |
| Hardware | i7-13700KF, RTX 3060 12 GB (driver 595.99.02), 32 GB |
| Sensors (hwmon) | `coretemp`, `nct6687` (MSI board chip, read by the in-kernel `nct6683` driver since 2026-12; see LINUX-AGENT.md), `nvme`, `acpitz`, `iwlwifi`. NVIDIA through NVML / `nvidia-smi` |
| systemd / PipeWire / NetworkManager | 259 / 1.6.2 / 1.54.3 |
| **ScreenCast portal** | `AvailableSourceTypes = 7`, i.e. MONITOR \| WINDOW \| **VIRTUAL**. The GNOME portal backend **advertises virtual-monitor streams**. |
| **RemoteDesktop portal** | v2, `AvailableDeviceTypes = 7` (keyboard \| pointer \| touchscreen) |
| Mutter ScreenCast / RemoteDesktop D-Bus | present (ScreenCast v4) |
| gnome-remote-desktop | 50.2 installed |
| Tooling present | docker (about 10 containers running), nft, ufw, tcpdump, ss, ip, journalctl, lm-sensors |
| Tooling absent | tshark, zeek, suricata, lldpd, net-snmp, nmap, podman, OpenRGB |
| Overlay network | Tailscale is up. The tailnet holds this i7 and the N95. |
| Interfaces | Wi-Fi + Ethernet on the same LAN, `docker0` and two Docker bridges, `tailscale0` |

**Answered later:** a virtual monitor on GNOME 50 is fully arrangeable and sized by the stream, and windows come back when it's removed. Spike X1 and the build used Mutter's own D-Bus API rather than the portal, which asks every time ([DISPLAY.md](DISPLAY.md)).

---

## 10. Regression risks for the expansion

1. **Fan safety:** any refactor of cooling must keep:
   - the 85 °C override
   - the 20 % and 50 % floors
   - the ramp rates
   - drift-based hand-back to GIGABYTE Control Center
   - BIOS hand-back on exit

   It also must not stall (T1).
2. **Pairing continuity:** the tablet already paired with the Windows PC has to migrate to the new credential scheme without re-installing everything or losing its layout.
3. **The APK signature:** builds must keep using the main checkout's keystore, or the tablet won't take the update.
4. **The MatePad viewport:** every new page has to fit 1024×640 and 640×1024.
5. **Localisation-proof Windows reads:** CIM classes rather than `Get-Counter`, and `netsh` parsing that ignores the display language. Keep these.
6. **`install.cmd` from inside a ZIP** and other first-run guidance the user relies on.
