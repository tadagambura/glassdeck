# GlassDeck: implementation roadmap

Follows the brief's priority order. Each phase ends with a working, tested product, and **a phase isn't done until its features work end to end on real hardware**. A page that only draws doesn't count. The design is in [ARCHITECTURE.md](ARCHITECTURE.md); the starting point is in [AUDIT.md](AUDIT.md).

Status key: ☐ not started · ◐ in progress · ☑ done (verified on hardware) · ☒ removed

---

## Phase 0: stabilise and harden what exists (Windows + tablet), no protocol change

**On hold** (owner, 2026-12-03): Tao's side stays as it is for now. Tada's deck (Phase 1) comes first.

| | Work | Fixes |
|---|---|---|
| ☐ | Handle requests on a runspace pool and run the cooling loop on its own timer, so no request can stall the fans | T1 |
| ☐ | Unit tests (Pester) for curve maths, ramp limits, floors, the 85 °C override and drift hand-back, **before** touching cooling | T9, AUDIT §10.1 |
| ☐ | Firewall rule on the Private profile only. URL ACL limited to the installing user's SID. | S6, S7 |
| ☐ | Replace `*` CORS with the app's own origin (after the `WebViewAssetLoader` switch). Drop `Allow-Private-Network`. | S5 |
| ☐ | Icons fetched with the header and shown as blob URLs. Server stops accepting `?pin=`. | S2 |
| ☐ | Limit JSON body size. Constant-time PIN compare. Bound and expire the failure table. | S4, S10 |
| ☐ | Installer: pin LHM and OpenRGB versions with **SHA-256 checks**, and confirm the LHM build uses PawnIO, not WinRing0 | S9 |
| ☐ | Android: `allowBackup=false`. CI signs with the real key from a repository secret (needs the owner to add the secret). | S12, S15 |
| ☐ | Local audit log for kill, power, uninstall, close-all and end-task | S14 |
| ☐ | Add a repository LICENSE (owner's choice, D7) | AUDIT §1 |

**Exit:** CI green on real Windows, the tablet updates in place, and fans are verified to follow curves while a slow request is running.

---

## Phase 1: Tada's deck — protocol v1, Linux agent on the i7, EliteBook deck app

**Current phase.** D1 Rust, D2 Tauri deck on Windows 11, D3 code + words. Interfaces are in [PROTOCOL.md](PROTOCOL.md).

Work is split between two sessions:
- **Core:** `protocol/`, `gd-core`, pairing, `gd-client`.
- **Modules:** the `gd-mod-*` crates, their UI pages, and the Tauri shell.

| | Work |
|---|---|
| ☐ | `protocol/` JSON Schemas, type generation for TypeScript and Rust, CI check that generated code is current |
| ☐ | Agent core: mutual TLS, WebSocket JSON-RPC, capability documents, scopes, audit log, structured logging, config with schema and migrations |
| ☐ | **Linux agent on the i7:** telemetry (procfs, hwmon including `nct6687`, NVML), processes, systemd services (read), power (logind), apps (XDG), audio (PipeWire), MPRIS |
| ☐ | Linux packaging: `.deb` with systemd units (system service + user service + socket-activated helper), polkit rules, a `glassdeck` user |
| ☐ | Pairing by one-time code + four matching words. Revoke, rotate, renew. |
| ☐ | **Deck app (EliteBook, Windows 11):** Tauri shell around the web UI. `gd-client` (Rust) does pinned mutual TLS, DPAPI-stored identity, host registry, DNS-SD discovery and Wake-on-LAN. Built and signed in CI on `windows-latest`. |
| ☐ | Android tablet client (later, when the tablet is bought): Gradle/Kotlin, `WebViewAssetLoader`, Keystore identity, legacy client kept for 0.2.x PCs |
| ☐ | UI: TypeScript/Vite/Preact scaffold. Home and Health running on capability-driven data from **either** OS. |
| ☐ | **Spike X1 (GNOME virtual monitor):** open a portal VIRTUAL stream on this i7 and record resolution, arrangement, window recovery and latency. *This briefly adds a monitor to the desktop, so it runs only with a go-ahead.* |
| ☐ | **Spike X2 (Windows IddCx):** check the signing status, licence and control interface of existing signed IddCx drivers on the Windows test PC |

**Exit:** the tablet pairs with the i7 over mutual TLS, shows live data and switches between the i7 and the Windows PC (still legacy). Tests cover the security boundaries: an unpaired device, a revoked device, a scope not granted, a replayed command, an oversized message.

---

## Phase 2: Windows agent onto the new core

Depends on Phase 1.

| | Work |
|---|---|
| ☐ | `glassdeckd.exe` serves v1 and proxies to the legacy server on `127.0.0.1` |
| ☐ | Port feature by feature: apps, windows/displays, audio, soundboard, health, power. Each one passes the rewritten CI parity test on real Windows. |
| ☐ | `GlassDeck Hardware` service: LibreHardwareMonitorLib in-process, cooling loop, named-pipe API. LHM's open web server is retired (S8). |
| ☐ | CCD API for display configuration (refresh rate, scaling, arrangement) |
| ☐ | Signed installer with an upgrade path that keeps `config.json` and the layout |

**Exit:** the legacy server can be switched off with no loss of features. Fans are verified on the GIGABYTE B550M.

---

## Phase 3: Cyber Networking, part 1 — the hub and the homelab

Depends on Phase 1. Can run alongside Phase 2.

| | Work |
|---|---|
| ☐ | Hub module on the i7: agent registration, inventory, SQLite history with rollups, event timeline, store-and-forward from agents |
| ☐ | Agents on the **N95** and **Inspiron**. Wake-on-LAN, reboot and shutdown with confirmation and scopes. Uptime and resources. |
| ☐ | Services: systemd and Windows SCM. Start, stop, restart, enable, disable. Logs, resources, dependencies, grouping, failure notifications. |
| ☐ | Docker/Compose through the helper allowlist (the i7's existing containers are real test data) |
| ☐ | Network Map v1: hosts, Tailscale overlay, Docker networks, ARP/mDNS neighbours. Physical and logical layers with provenance labels. Saved maps and layouts. |
| ☐ | Remote terminal (PTY or ConPTY) behind the host-granted `terminal` scope, with a visible session and an audit trail |
| ☐ | Infrastructure history views and the time slider (the state is rebuilt from recorded events only) |

**Exit:** all three homelab machines can be managed from the tablet, and history survives a hub restart.

---

## Phase 4: Extra Display

Depends on X1, X2 and D5.

| | Work |
|---|---|
| ◐ | GNOME Wayland: Mutter virtual monitor, NVENC/x264 encode over GlassDeck's own stream (not WebRTC), input through RemoteDesktop, heartbeat release, emergency disconnect. Verified on the i7 + EliteBook: other screens kept exactly (portrait RTK), placed left of main by default (#80, #87), video frames over 64 KiB (#93). Adaptive bitrate and quality presets merged (#101), not yet checked on the deck. |
| ◐ | Windows deck (Tada's EliteBook, touchscreen): touch, pen, mouse and keyboard ☑; trackpad mode (#98) and on-screen keyboard with sticky modifiers (#99) merged, not yet tried on the touchscreen |
| ◐ | Displays › Monitors: arrangement with 15 s keep/revert ☑ (read-only checked; first real change is Tada's); brightness over DDC/CI (#109) and saved layouts (#110) in review, checked live on the i7 with the agent's code only |
| ☐ | Android native display activity: MediaCodec low latency, touch, trackpad mode, Bluetooth keyboard and mouse, modifier keys, adaptive bitrate |
| ☐ | Windows: chosen IddCx driver, DXGI capture, hardware encode, CCD arrangement |
| ☐ | KDE, Sway and X11 backends reported with an honest status |

**Exit:**

- Latency is measured and recorded. *(Linux: done, DISPLAY.md §7)*
- Pulling the Wi-Fi mid-drag leaves no stuck keys.
- The monitor disappears and windows come back.

---

## Phase 5: dashboards and command palette

| | Work |
|---|---|
| ☒ | Widget registry (#59). Removed on 2026-12-05 at Tada's request: its widgets duplicated the Sys Health cards. Sys Health now has one card per metric, with its gauge inside. The hub's `hub.boards` store is still in the agent, but no deck uses it. |
| ☑ | Command palette across hosts, services and modules, with confirmation driven by each action's risk level |

---

## Phase 6: Cyber Networking, part 2 — security, packets, WAN, physical discovery

| | Work |
|---|---|
| ☐ | Security Centre: connection tracing per host, listening-port baseline, auth failures, new-device alerts, configurable rules |
| ☐ | Zeek and Suricata connectors (optional installs) |
| ☐ | Packet capture through the helper with a visible indicator and time limit. tshark dissection on the hub. |
| ☐ | WAN monitoring: path probes, DNS timing, public IP, history, fault localisation |
| ☐ | LLDP (`lldpd`) and SNMP discovery. Confirmed and inferred links drawn differently. |
| ☐ | Service dependency explorer with downstream-impact view |
| ☐ | Change visualisation and rollback for configs GlassDeck manages |

---

## Phase 7: optional modules, in order of value

1. Audio Studio, which grows out of today's Sound page
2. Hardware Studio (OpenRGB, fan curves, power)
3. Gaming (Steam integration, PresentMon/MangoHud frame times where available)
4. Files (scoped roots, encrypted transfers)
5. Devices (USB, Bluetooth, battery)
6. Productivity (CalDAV, tasks, timers)
7. Cameras (through Frigate or another NVR, never home-made)
8. Control Centre (Home Assistant)

## Phase 8: advanced

- Network Lab with containerlab (then GNS3/EVE-NG connectors)
- 3D views where they earn their place

## Closed without merging (2026-12-09)

Closed on 2026-12-09, when Tada asked for GlassDeck to be finished with no new features. Each branch is kept on GitHub, so it can be reopened and brought up to date with main.

| PR | Branch | What it was | Why closed |
|---|---|---|---|
| #106 | `hub-pusher` | Agents report history to the hub over the uplink | Unfinished draft; it also needs a controller pairing that was never done. |
| #107 | `devices-usb` | Device Studio, part 1: USB list | Parked draft (Phase 7, Devices); one check failing. |
| #108 | `devices-bt` | Device Studio, part 2: Bluetooth via BlueZ | Parked draft, stacked on #107; one check failing. |
| #113 | `net-names` | Names for network neighbours from reverse DNS | A new feature, five days behind main, untested on today's agent. |

---

## Main risks

| Risk | Impact | Mitigation |
|---|---|---|
| GNOME's virtual monitor can't be arranged or sized as needed | Extra Display degraded on the primary target | Spike X1 in Phase 1, before any UI work. Report `degraded` honestly. KDE and Sway as alternatives. |
| IddCx driver signing | Windows Extra Display blocked, or anti-cheat broken | Spike X2. Signed third-party driver first. Never test-signing on the gaming PC. |
| GNOME Wayland has no API for managing other apps' windows | Displays page on Linux needs a Shell extension | Ship and maintain a small extension. Check it against each GNOME release. Capability shows `needs_setup` until installed. |
| Fan-control regression | Hardware safety | Unit tests first. The loop runs separately from requests. Bounds enforced in the helper. BIOS hand-back on any failure. |
| Migrating the paired tablet | Lost layout, or locked out | Legacy client kept. Re-pair offered, never forced. Layout carried over. |
| Scope: the brief is several person-years of work | Half-built features everywhere | One phase at a time, each ending end-to-end tested. The status in this file is kept current. |
| Licensing of GPL tools | Distribution limits | Decide D7 early. Run GPL tools as separate processes. |
| Packet capture or terminal misuse | Privacy and security | Host-granted scopes only, visible indicators, time limits, audit log |
