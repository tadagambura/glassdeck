# GlassDeck: architecture

**Status (2026-12-09):** written as the plan on 2026-12-03. D1-D5 are decided and built, D6 wasn't adopted, D7 is still open (§1). Where the build went another way, the section says so and points to the doc that describes what exists. **Tada's own deck came first**: the Linux agent on the i7 (Archie) and the deck app on an HP EliteBook (Windows 11, tablet mode). Tao's Windows PC kept the PowerShell server (`pc/`), which gained features directly instead of moving to the agent (§3). The facts it builds on are in [AUDIT.md](AUDIT.md), and the order of work is in [ROADMAP.md](ROADMAP.md).

Design rules that run through everything below:

- **Capabilities are measured, not assumed.** A host reports what it can actually do. The tablet only draws controls for things that work.
- **Every number has a provenance.** Each one is shown as live, historical (with its time), inferred, unavailable or simulated. Nothing is synthesised.
- **Least privilege by process.** The part that talks to the network never runs as admin or root. Privileged work happens in a small helper that accepts a fixed list of operations.
- **The current Windows experience never breaks.** New code grows around the old server, which keeps working until each feature has been ported and passes the same CI tests.

---

## 1. Decisions

| # | Decision | Recommendation / **decision** | Main alternative |
|---|---|---|---|
| **D1** | Language for the new host agent (Linux now, Windows later) | **Decided: Rust** | .NET 10 (C#) |
| **D2** | Deck client structure | **Decided: native shell around the shared web UI.** On the EliteBook (Windows 11) that's a **Tauri** app. Its Rust side holds the keys (Windows DPAPI), the pinned mutual TLS, discovery and Wake-on-LAN, using the same `gd-client` crate as the agent tests. The Android tablet later gets the hybrid Kotlin design in §10. | Full Jetpack Compose rewrite |
| **D3** | Pairing method | **Decided: one-time 6-digit code + four matching words on both screens** (no camera needed). QR scanning is added later for tablets. | PIN only (today) |
| **D4** | Is the hub required? | **Decided: optional.** The tablet controls any PC directly. The hub (the i7) adds fleet views, history and alerts; it's off unless the agent config turns it on ([HUB.md](HUB.md)). | Hub required |
| **D5** | Windows virtual-display driver | **Decided: an existing signed open-source IddCx driver**, [Virtual Display Driver](https://github.com/VirtualDrivers/Virtual-Display-Driver) 25.7.23, driven by Tao's PC server rather than the agent (DISPLAY.md §11). | Own driver (needs an EV certificate + Microsoft attestation, or test-signing mode, which **breaks Vanguard/FACEIT anti-cheat**) |
| **D6** | UI codebase | Proposed TypeScript + Vite + Preact. **Not adopted:** `ui/` is still plain JS/CSS/HTML with no build step, and the deck pages (`ui/deck-*.js`) were written that way too. | Stay with plain JS |
| **D7** | Repository licence | **Open:** the owner's choice; the repository still has no LICENSE. It decides whether GPL tools (Sunshine/Moonlight, Zeek) can be bundled or only run alongside. | n/a |

Reasons are given in the sections below.

---

## 2. System overview

```
                        ┌───────────────────────── Android tablet ─────────────────────────┐
                        │  Web UI (TS/Preact, served from https://appassets… = secure ctx) │
                        │     │  postMessage (origin-checked)                              │
                        │  Native core (Kotlin): host registry · Keystore identity · mTLS  │
                        │     OkHttp/WebSocket · mDNS discovery · WoL · WebRTC video+input │
                        └──────┬──────────────────────────────┬─────────────────────────────┘
               direct mTLS     │ (per-host control, Extra     │ mTLS (fleet views, history,
               (always works)  │  Display, low latency)       │  alerts, palette across hosts)
         ┌─────────────────────┴───────┐            ┌─────────┴──────────────────────────────┐
         │ Host agent (any machine)    │◄──────────►│ Hub (i7, optional) = agent + hub module │
         │  glassdeckd (unprivileged)  │  agent →   │  inventory · SQLite history · events    │
         │  ├ session part (desktop)   │  hub mTLS  │  WAN probes · discovery · topology      │
         │  ├ system part (infra)      │  WebSocket │  integration connectors (Docker, HA,    │
         │  └ glassdeck-helper (priv., │            │   Zeek/Suricata logs, SNMP, GNS3…)      │
         │     allowlisted ops only)   │            └─────────────────────────────────────────┘
         └─────────────────────────────┘
   Windows PC: legacy GlassDeck.ps1 keeps serving the old protocol until each feature is ported.
```

- **Agent.** Runs on every managed machine: the Windows PC, the i7, the N95, the Inspiron and any future machine. It serves one protocol, and its features differ by host because each host reports its own capabilities (§4).
- **Hub.** The same binary with the hub module switched on. Agents dial out to it, so headless boxes like the N95 need no open inbound port for the hub to reach them.
- **Tablet.** Talks to hosts **directly** for anything interactive (displays, input, media keys). It talks to the **hub** for anything spanning machines. With no hub, it behaves like today's app with more than one PC.

---

## 3. D1: the host agent

**Recommendation: one Rust codebase with separate native backends for Windows and Linux.**

| Need | Rust | .NET 10 | Go |
|---|---|---|---|
| Win32 and COM (Core Audio, CCD display API, DXGI, SCM, firewall) | `windows-rs`, Microsoft-maintained, complete | Native and best-in-class. Existing C# helpers reusable as-is | Painful (`go-ole`) |
| D-Bus, portals, systemd, logind, NetworkManager | `zbus`, `ashpd` (portal client) | Tmds.DBus (good) | godbus (good) |
| PipeWire, media pipeline | `pipewire-rs`, **`gstreamer-rs`** (webrtcbin + NVENC/VA/MF encoders) | Weak bindings | go-gst (younger) |
| Footprint on the N95 | ~10 MB static binary, no runtime | ~70 MB runtime, or AOT with COM caveats | Small |
| Memory safety in the network-facing and privileged parts | Yes | Yes | Yes |
| Cost | Steeper, slower builds | Fastest start on Windows | Fast to write |

- **Why Rust.** It has first-class native bindings on **both** operating systems, and through GStreamer it gets one hardware-accelerated media path everywhere. It is small enough for always-on boxes, and there is no runtime to patch.
- **.NET is a credible runner-up.** It would carry over `Native.cs` and `Audio.cs` directly, and LibreHardwareMonitor is a .NET library. That is why the **Windows hardware helper stays .NET either way** (§6.2). If you would rather maintain C#, everything else in this document still holds.

**As built:** the agent does build and run on Windows (`glassdeck.exe`, CI's *Agent (Windows)* job; it runs on the EliteBook on port 8788), but it doesn't proxy to the PowerShell server, and Tao's PC doesn't run it. The plan below was not carried out.

**How Windows was to migrate without breaking (the strangler pattern):**

1. `glassdeckd.exe` is installed next to the PowerShell server. Its old address is pinned to `127.0.0.1:8787`, so it is no longer on the LAN.
2. The agent serves the new TLS protocol. For any feature not yet ported, it **proxies** to the legacy server on localhost.
3. Features move over one at a time. Today's CI endpoint tests (`ci.yml:44-285`) are rewritten against the new protocol and serve as the **parity contract**. A feature isn't ported until its test passes on real Windows.
4. Cooling is ported last and most carefully (AUDIT §10.1), and its curve maths and drift detection get unit tests first.

---

## 4. Capability model and protocol

### 4.1 Transport

| Use | Channel |
|---|---|
| Request/response, commands | JSON-RPC 2.0 over **one WebSocket** per host, subprotocol `glassdeck.v1`, over mutual TLS |
| Live data (telemetry, windows, events) | Subscriptions on the same WebSocket. **No more polling.** |
| Bulk data (icons, files, pcaps, sounds) | HTTPS `GET`/`PUT` on the same mutual-TLS port, with short-lived single-use transfer tokens bound to the session. Never the credential itself. |
| Video + input (Extra Display) | WebRTC (§7) |

- **Port.** 8788, with the legacy 8787 kept during migration. The agent binds to the LAN, Tailscale and loopback interfaces that the owner chooses, not to everything.
- **Schemas.** All messages are defined once in `protocol/*.schema.json`. TypeScript types for the UI and Rust types for the agent are generated from them, and CI fails when the generated code is out of date.
- **Limits.** Every message is checked against its schema. There is a **size limit per message** (64 KiB by default, 8 MiB for uploads), a rate limit per device, and timeouts.

### 4.2 Capability descriptor

On connect, the host sends a capability document:

```jsonc
{
  "protocol": { "major": 1, "minor": 3 },
  "host": { "id": "…fingerprint…", "name": "archie-ms-7d46", "os": "linux",
            "desktop": { "kind": "gnome", "version": "50.1", "server": "wayland" } },
  "capabilities": {
    "display.virtual": {
      "version": 1, "status": "available",          // available | degraded | needs_setup | unsupported
      "requires": [],                                // e.g. ["gnome-shell-extension:glassdeck@…"]
      "privilege": "user",                           // user | helper | admin
      "consent": "host_prompt_first_use",            // none | tablet_confirm | host_prompt_first_use | host_prompt_each_time
      "operations": ["create", "destroy", "set_mode"],
      "limits": { "maxWidth": 3840, "maxHeight": 2160, "refresh": [30, 60] },
      "note": null                                   // why, when not 'available'
    },
    "window.manage": { "status": "needs_setup", "requires": ["gnome-shell-extension"],
                       "note": "GNOME Wayland lets no app list or move other apps' windows without a Shell extension." }
  }
}
```

**Versioning:**

- Minor versions only add things, and clients ignore fields they don't know.
- A capability's own `version` lets one feature move on without bumping the whole protocol.
- A new major version is served alongside the old one for at least one release.
- The tablet decides what to show from `status`. `needs_setup` pages tell the user exactly what to install. `unsupported` capabilities are hidden.

### 4.3 First capabilities and their backends

| Capability | Windows | Linux / GNOME Wayland | KDE Wayland | Sway / wlroots | X11 |
|---|---|---|---|---|---|
| `system.telemetry` | CIM, PDH, NVML, LHM helper | procfs, sysfs, hwmon, NVML | same | same | same |
| `hardware.cooling` | LHM lib (helper) | hwmon `pwmN` (helper) | same | same | same |
| `process.*` | Toolhelp, `OpenProcess` | procfs, pidfd | same | same | same |
| `app.launch` | Start-menu AppIDs (as today) | XDG `.desktop` + `systemd-run --user --scope` | same | same | same |
| `window.manage` | Win32 (as today) | **needs a GNOME Shell extension** (D-Bus) | KWin scripting via D-Bus | sway IPC | EWMH |
| `display.config` | CCD `SetDisplayConfig` | `org.gnome.Mutter.DisplayConfig` (verify) | KScreen D-Bus | sway IPC | XRandR |
| `display.virtual` | IddCx driver (D5) | **ScreenCast portal, VIRTUAL source** (advertised here; spike X1) | portal / KWin virtual output (verify) | `create_output` headless (verify) | EVDI, or unsupported |
| `input.remote` | `SendInput` (+ service for secure desktop) | RemoteDesktop portal (verified: keyboard, pointer, touch) | same portal | virtual-pointer/keyboard protocols | XTest |
| `audio.*` | Core Audio (as today) | PipeWire + WirePlumber | same | same | same |
| `media.control` | media keys / SMTC | MPRIS over D-Bus | same | same | same |
| `power.*` | as today | logind (polkit) | same | same | same |
| `service.*` | SCM | systemd D-Bus + polkit rule scoped to listed units | same | same | same |
| `container.*` | Docker Engine API | Docker/Podman API through the helper (§6) | same | same | same |
| `net.connections` | `GetExtendedTcpTable` (has PIDs) | netlink `sock_diag` + conntrack (helper, for other users' PIDs) | same | same | same |
| `security.auth_events` | Security log 4624/4625 (needs Event Log Readers) | journald `sshd`, `sudo`, PAM | same | same | same |
| `capture.packets` | Npcap (separate install, licence terms) | AF_PACKET/libpcap in helper with `CAP_NET_RAW` | same | same | same |
| `terminal` | ConPTY | PTY | same | same | same |

---

## 5. D3: identity, pairing and transport security

Every finding S1-S15 in the audit maps to something here.

**Identities**

- **Host:** an Ed25519 or P-256 key pair is generated at install. It is stored with **DPAPI (machine scope)** on Windows and in a `0600` file owned by the agent user on Linux. Secret Service isn't available to a system service at boot, so it is used only by the session part. The key's fingerprint **is** the host ID.
- **Tablet:** a P-256 key generated in the **Android Keystore** (hardware-backed where available, non-exportable). It is used as the TLS client certificate. Nothing secret lives in WebView storage, and `allowBackup` is turned off.

**Pairing (once per tablet per host, or once per tablet with the hub)**

1. On the host, `glassdeck pair` (a tray item on Windows, CLI or GNOME notification on Linux) shows a **QR code**. The QR holds the host fingerprint, its addresses, and a 128-bit one-time secret that expires after 5 minutes.
2. The tablet scans it, connects over TLS, and **checks the server certificate against the fingerprint**.
3. It then sends its public key, a device name and the scopes it asks for, with an HMAC made from the one-time secret.
4. The host stores the device with the scopes the owner **grants on the host** (default: the everyday set, see below). The tablet stores the host's pin.
5. Fallback without a camera: a 6-digit code, after which both screens show four words derived from both fingerprints. The user confirms they match. This prevents a man-in-the-middle during pairing.

**After pairing**

- Every connection is **mutual TLS with pinned keys** on both sides. There are no PINs, no secrets in URLs, and no CORS: the WebView never talks to the network.
- Device credentials expire after 90 days and **renew automatically** while connected. Any device can be **revoked** from the host or the hub.
- **Scopes:**
  - Everyday, granted by default: `monitor.read`, `apps.launch`, `windows.manage`, `media`, `audio`, `power.lock`
  - Consequential: `power.shutdown`, `process.kill`, `service.manage`, `files.read`, `files.write`
  - High risk, granted only on the host, always confirmed on the tablet, and shown on the host while active: `terminal`, `capture.packets`, `input.remote`, `display.virtual`, `files.write:/`
- Commands that go **through the hub** are **signed end to end with the tablet's key**, with a nonce and a timestamp. The agent checks the signature against its own list of granted devices, and rejects replays within a time window. **A compromised hub can't issue commands.**
- **Audit log:** every consequential call is recorded (device, scope, operation, target, result) in a local append-only log on each host, and copied to the hub.

**Discovery**

- DNS-SD `_glassdeck._tcp` (Android `NsdManager`) replaces the /24 sweep, which stays as a fallback.
- Discovery results are **untrusted** until the pinned key matches, which keeps today's "never send the secret to the wrong machine" property.
- Tailscale addresses are used when the tablet is on the tailnet.

**Windows host fixes that apply even before the port** (ROADMAP Phase 0): S2, S5, S6, S7, S9, S10, S12, S15.

---

## 6. Privilege separation

### 6.1 Linux

| Process | Runs as | Does |
|---|---|---|
| `glassdeck-session` | `systemd --user` in the graphical session | Portals (ScreenCast, RemoteDesktop), PipeWire audio, windows (through the Shell extension or compositor IPC), app launch, MPRIS, notifications, lock |
| `glassdeckd` | system service, dedicated `glassdeck` user, `ProtectSystem=strict`, `NoNewPrivileges`, sandboxed | Network endpoint, telemetry, systemd services (polkit rule allows only listed units), journald (`systemd-journal` group), hub module |
| `glassdeck-helper` | root, socket-activated, idle-exits | Allowlisted operations only, with typed arguments: set hwmon PWM within safe bounds, start or stop a time-limited capture, list sockets with PIDs, Docker operations through an **allowlisted API subset** |

**Docker socket access is root-equivalent,** so the agent never gets the `docker` group. Container operations go through the helper's allowlist (list, inspect, stats, logs, start, stop, restart for listed containers).

### 6.2 Windows

| Process | Runs as | Does |
|---|---|---|
| `glassdeckd.exe` | user, at log-on (as today) | Network endpoint, apps, windows, audio, capture of the virtual display, input |
| `GlassDeck Hardware` service | virtual service account (or LocalSystem only if the driver needs it) | **LibreHardwareMonitorLib in-process** (.NET), which replaces LHM's open web server on localhost (S8). Exposed on a named pipe that only the agent's user can open. Safe-bounds checks on duty cycle. |
| `GlassDeck Input` (later) | service | Input onto the secure desktop (UAC prompts, lock screen), which `SendInput` from the user session can't reach |

The cooling loop runs in the hardware service on its own timer, **independent of any network request** (fixes T1). It keeps the 85 °C override, the floors and GIGABYTE drift hand-back, and returns headers to the BIOS when the service stops.

---

## 7. Extra Display (inside the Displays page)

**Goal:** a real extended monitor on the tablet, not a mirror.

**As built, this went another way; [DISPLAY.md](DISPLAY.md) describes what exists.** On GNOME the agent uses Mutter's own ScreenCast and RemoteDesktop D-Bus APIs (no portal, so no dialog), encodes H.264 with ffmpeg/NVENC and sends it over GlassDeck's own stream socket, not WebRTC. Input is released after 5 s without word from the deck, and the monitor goes after 10 s. On Windows (Tao's PC) the PowerShell server drives Virtual Display Driver and ffmpeg (DISPLAY.md §11). The plan as written on 2026-12-03 follows.

**GNOME Wayland (first target)**

1. Through `ashpd`, open a RemoteDesktop session and select keyboard, pointer and touchscreen devices.
2. Add ScreenCast with source type **VIRTUAL**, `persist_mode=2`, so after the first consent dialog the session restores without asking again. The dialog **is** the privacy indicator required by the brief.
3. Mutter creates a virtual monitor and gives back a PipeWire node.
4. `pipewiresrc` → `nvh264enc` (RTX 3060; `vah264enc` on the N95) → `webrtcbin`.
5. Input comes back over a WebRTC data channel and is sent to `NotifyPointerMotionAbsolute(stream)`, `NotifyTouch*` and `NotifyKeyboardKeycode`.

Spike X1 must verify, before committing:

- Does the virtual monitor take the stream's requested size and refresh?
- Does it show in Settings → Displays and can it be arranged left, right, above or below (through `DisplayConfig`)?
- Do windows return to the real monitors when it is removed?
- What is the latency end to end?

If GNOME can't do one of these, the capability reports `degraded` with the reason. It never pretends.

**Windows (D5)**

- An IddCx driver creates the monitor with the requested modes, controlled by the agent through the driver's control interface.
- The agent captures it like any monitor, using DXGI Desktop Duplication, and encodes with NVENC, AMF or QSV through Media Foundation or GStreamer `d3d11`/`nvcodec`.
- Arrangement, scaling and orientation go through the CCD API.
- **The risk is signing.** A kernel-mode-adjacent UMDF driver needs Microsoft attestation signing, which requires an EV code-signing certificate (yearly cost). Test-signing mode instead lowers system security and **stops Vanguard/FACEIT games from launching**, which is unacceptable on a gaming PC.
- So the first step is to evaluate existing **signed** open-source IddCx drivers. Their signing status and licence must be confirmed before adopting one.

**Other desktops**

- KDE: the portal's VIRTUAL source or KWin's virtual output.
- Sway: `create_output` with screencopy.
- X11: EVDI or "unsupported".

Each is reported per host.

**The tablet side**

- A **native** full-screen surface (SurfaceView + MediaCodec low-latency decode), not the WebView. It sends touch, trackpad-mode gestures, Bluetooth keyboard and mouse events, and modifier and shortcut keys.
- **Adaptive bitrate** with resolution and frame-rate presets.

**Safety**

- The agent tracks every key and button the tablet holds down.
- Heartbeat every 250 ms:
  - after **1 s** without one, **release all inputs**
  - after **10 s**, remove the virtual monitor and restore the saved arrangement
- **Emergency disconnect** is always on screen on the tablet. On the host there is a tray or panel item, plus a global shortcut where the GlobalShortcuts portal exists (verify on GNOME 50).

**Benchmark:** compare against Sunshine/Moonlight for latency. Use it as a fallback only if the licence decision (D7) allows.

---

## 8. Cyber Networking: where the data really comes from

Every view labels each item **confirmed** (observed directly), **inferred** (deduced, and the method is shown), **historical** (from the store, with its time) or **simulated** (Lab only).

| Feature | Real sources | Honest limits |
|---|---|---|
| Hosts and inventory | Agents. ARP/NDP tables, DHCP leases (if the router exposes them), mDNS/SSDP passive listening, optional ping sweep (opt-in), Tailscale `status --json` (tailnet already holds the i7 and N95) | Devices without agents show only what the network reveals |
| Physical topology | **LLDP** (`lldpd` on agents) and **SNMP** (LLDP-MIB, BRIDGE-MIB, IF-MIB) from managed switches and routers | Unmanaged switches and most ISP routers expose nothing, so links are drawn as "same L2 segment (inferred)", **never as invented cables** |
| Logical topology | Docker/Podman networks and containers, systemd units, VMs (Proxmox/libvirt API when present), Tailscale overlay, listening ports ↔ connections between known hosts | n/a |
| Live traffic animation | Per-interface counters from agents, per-connection bytes from conntrack (Linux) or ETW (Windows) | Only on links with a real counter behind them. Otherwise the link is static. |
| Services and dependencies | systemd `Requires=`/`After=`, Compose `depends_on`, observed connections (A talks to B:5432), user-declared edges | Each edge shows its source |
| Security Centre | journald (sshd failures, sudo), Windows Security log, ufw/nft logs, listening-port inventory compared with a baseline, new-device alerts from discovery. **Zeek and Suricata as optional connectors** that read their EVE/JSON logs. | No home-made IDS engine |
| Packet analysis | Helper-run capture with a BPF filter, time and size limits, and a **visible banner on the tablet plus a notification on the host**. Dissected with `tshark -T ek` on the hub (an install suggestion; not present now). Summaries in-app, pcap download. | Capture always needs the `capture.packets` scope granted on the host |
| WAN monitoring | Hub probes along the path: NIC → gateway → first ISP hop → public resolvers → chosen endpoints. DNS timing, loss, latency. Public IP from a user-chosen echo service. Throughput on demand (iperf3 between LAN hosts; internet tests opt-in). | A fault is pinned to a segment only when the probes along the path agree |
| History and time machine | Hub SQLite: raw samples kept 48 h, 1-min rollups 30 days, 15-min rollups 1 year. Inventory and topology stored as **append-only change events**, so the state at time T can be rebuilt. | Gaps are drawn as gaps |
| Change visualisation | Before/after snapshots of configs GlassDeck manages (unit files, Compose files, firewall rules). Diff, backup, and rollback where the change is reversible. | Only for what GlassDeck itself changes or watches |
| Network Lab | Design canvas (always). **Simulation through containerlab** (Docker is already here) running FRR and Linux nodes. Optional GNS3 or EVE-NG connectors. | Without a backend the Lab says **"Design only, not simulated"** |

**Visualisation**

- 2D topology with Cytoscape.js (canvas, saved layouts, groups, physical and logical layers), tuned for 1024×640.
- Time-series charts with uPlot.
- 3D waits until 2D is complete and a real need shows up.

---

## 9. Modules and integrations

The four kinds:

- **Core:** connection, capabilities, Home, Media, My Apps, Displays (with Extra Display), Cyber Networking, Settings.
- **Optional modules:** first-party and shipped in the app, but off until enabled: Audio Studio, Gaming, Productivity, Files, Hardware Studio, Cameras, Devices, Control Centre. Each can add a page, widgets and palette commands, **only when its capabilities are available**.
- **Integrations:** connectors to outside systems: Docker, Home Assistant, Zeek, Suricata, SNMP, GNS3, Proxmox, Steam, OpenRGB, NVR (Frigate), calendar (CalDAV).
- **Host-specific capabilities:** §4.

Each module or integration has a manifest:

- `id`, `version`
- the capabilities it needs
- **the permission scopes it asks for**
- its configuration schema and where credentials live (host keyring)
- health check, and how to uninstall or revoke

Integrations run **out of process** behind the agent. Each gets a token limited to its scopes, and **everything goes through the agent's authorisation and audit log**. The tablet never downloads and runs code: UI modules ship inside the signed app.

**Dashboards**

- A widget registry: each widget declares its data subscriptions and size range.
- Layouts are stored per tablet and synced to the hub when there is one.

**Command palette**

- An index built from the capability documents, hub inventory (hosts, services, containers), app lists and module commands.
- Each action carries a risk level: read, benign, consequential or destructive. The risk level drives confirmation and scope checks.
- No free-text AI interpretation: the palette matches names and fills in parameters.

---

## 10. Android app (D2)

- **Gradle + Kotlin**, keeping `android/build.sh` until Gradle produces an identical, **same-key** APK.
- **CI signs with a key stored as a repository secret** (fixes S15).
- Pages load through `WebViewAssetLoader` from `https://appassets.androidplatform.net`, which gives a secure context (and `crypto.subtle`, so `hmac.js` can be retired).
- The UI talks to native code through `addWebMessageListener`, restricted to that origin. The old `addJavascriptInterface` bridge and `setAllowFileAccess` go away.
- Native code holds the host registry (several PCs), Keystore identities, OkHttp WebSockets with pinned certificates, `NsdManager` discovery, Wake-on-LAN, and the Extra Display activity.
- **Migration:** the app keeps a legacy-mode client for PCs still on 0.2.x. When a host supports v1, the app offers to re-pair with a QR code, and keeps the layout.

---

## 11. UI (D6)

- TypeScript + Vite + Preact. JSX escapes by default, which removes the S13 class of risk.
- One store per host, plus the hub.
- Pages are moved over one at a time, each checked at 1024×640 and 640×1024 (DPR 2.5).
- The current Aether look stays: dark, sharp corners, no glows. Cyber Networking can push further visually, but every moving element is tied to a real data source.
