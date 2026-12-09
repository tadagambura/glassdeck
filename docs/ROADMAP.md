# GlassDeck: roadmap and status

Follows the brief's priority order. **A phase isn't done until its features work end to end on real hardware**. A page that only draws doesn't count. The design is in [ARCHITECTURE.md](ARCHITECTURE.md); the starting point is in [AUDIT.md](AUDIT.md).

Status key: ☐ not started · ◐ in progress or partly done · ☑ done (verified on hardware) · ☒ removed or not adopted

**Status on 2026-12-09:** Tada closed this phase of GlassDeck with no new features: Tada's deck (Phase 1, most of Phase 4, parts of Phase 3) is finished and in daily use, and Tao's PC and tablet were updated on 2026-12-09. Finished work is summed up below; PR numbers and the docs have the details.

## Open items

- **Flaky Windows CI check.** *PC server, Extra Display stream (Windows)* failed once on main at `72d4a74` (2026-12-09, a docs-only change): "a port that stays busy is explained" took 6363 ms to report port 8789 busy; `dev/display-pc-check.mjs` allows 3000 ms. It passed on the runs before and after. If it fails again, look at how long the server waits before it explains the busy port.
- **The 4 December crash** (gnome-shell, signal 11, 2 s after Extra Display closed, 21 s after a wake) is still unexplained. What is known, and the rules to follow until it's understood, are in [DISPLAY.md](DISPLAY.md) §9.
- Extra Display: pulling the EliteBook's Wi-Fi mid-drag hasn't been tried by hand (DISPLAY.md §7). Latency with the adaptive bitrate isn't measured.
- Phase 0's hardening of Tao's PC server is still open (below), apart from the pinned and checked downloads.
- D7: the repository has no licence yet.

---

## Phase 0: harden what exists on Tao's Windows PC + tablet, no protocol change

Put on hold on 2026-12-03 so Tada's deck could come first. Tao's PC has since gained lights, sound and Extra Display directly in `pc/`, but these fixes from the audit are still open:

| | Work | Fixes |
|---|---|---|
| ☐ | Handle requests on a runspace pool and run the cooling loop on its own timer, so no request can stall the fans | T1 |
| ◐ | Tests for the fan logic **before** touching cooling. `dev/cooling.test.ps1` (in CI) covers restarts, sleep and Control Center taking over, with a pretend LibreHardwareMonitor; the floors, ramp limits and the 85 °C override aren't covered | T9, AUDIT §10.1 |
| ☐ | Firewall rule on the Private profile only. URL ACL limited to the installing user's SID. | S6, S7 |
| ☐ | Replace `*` CORS with the app's own origin (after the `WebViewAssetLoader` switch). Drop `Allow-Private-Network`. | S5 |
| ☐ | Icons fetched with the header and shown as blob URLs. Server stops accepting `?pin=`. | S2 |
| ☐ | Limit JSON body size. Constant-time PIN compare. Bound and expire the failure table. | S4, S10 |
| ☑ | Installer: LibreHardwareMonitor and OpenRGB at pinned versions with **SHA-256 checks**, in a folder only admins can change (#191, #194). LibreHardwareMonitor 0.9.6 uses PawnIO, not WinRing0 | S9 |
| ☐ | Android: `allowBackup=false`. CI signs with the real key from a repository secret (needs the owner to add the secret). | S12, S15 |
| ☐ | Local audit log for kill, power, uninstall, close-all and end-task | S14 |
| ☐ | Add a repository LICENSE (owner's choice, D7) | AUDIT §1 |

---

## Phase 1: Tada's deck — protocol v1, Linux agent on the i7, EliteBook deck app

**Done** (D1 Rust, D2 Tauri deck on Windows 11, D3 code + words; [PROTOCOL.md](PROTOCOL.md), [LINUX-AGENT.md](LINUX-AGENT.md), [DECK.md](DECK.md)): the agent core (mutual TLS, WebSocket JSON-RPC, capabilities, scopes, audit log), the Linux agent on the i7 (telemetry, processes, systemd services, power, apps and windows, audio, soundboard, MPRIS), pairing by code and four words with grants and revoke, and the EliteBook deck app (pinned mTLS, DPAPI identity, discovery, Wake-on-LAN, LAN fallback), built in CI. Spike X1 (GNOME virtual monitor) answered yes, and spike X2 picked Virtual Display Driver for Windows (ARCHITECTURE D5). The agent also builds and runs on Windows (the EliteBook).

Not done:

| | Work |
|---|---|
| ◐ | `protocol/` JSON Schemas with a CI check (`protocol/v1/check_modules.py`). No generated TypeScript or Rust types |
| ☐ | Linux packaging as a `.deb` with a system service, polkit rules and a `glassdeck` user. Today it's a `systemd --user` unit, the login unit and `agent/packaging/deploy.sh` |
| ☐ | Signing for the deck app's installer, and an auto-updater |
| ☐ | Android tablet client on protocol v1 (Gradle/Kotlin, `WebViewAssetLoader`, Keystore identity). Tao's tablet still uses the legacy app |
| ☒ | UI on TypeScript/Vite/Preact (D6, not adopted: `ui/` stays plain JS) |

**Exit, as reached:** the EliteBook pairs with the i7 over mutual TLS and shows live data. Switching to Tao's Windows PC from the same deck isn't done (the `legacy-http` translation, DECK.md §2).

---

## Phase 2: Windows agent onto the new core

Not started for Tao's PC, which keeps the PowerShell server (ARCHITECTURE §3). Nothing in `pc/` uses the agent.

| | Work |
|---|---|
| ☐ | `glassdeckd.exe` serves v1 and proxies to the legacy server on `127.0.0.1` |
| ☐ | Port feature by feature: apps, windows/displays, audio, soundboard, health, power. Each one passes the rewritten CI parity test on real Windows. |
| ☐ | `GlassDeck Hardware` service: LibreHardwareMonitorLib in-process, cooling loop, named-pipe API. LHM's open web server is retired (S8). |
| ☐ | CCD API for display configuration (refresh rate, scaling, arrangement) |
| ☐ | Signed installer with an upgrade path that keeps `config.json` and the layout. (The PowerShell installer already updates in place with a way back, #179.) |

---

## Phase 3: Cyber Networking, part 1 — the hub and the homelab

Details and per-step status: [CYBER.md](CYBER.md) §3, [HUB.md](HUB.md), [REGISTRY.md](REGISTRY.md) §9.

| | Work |
|---|---|
| ◐ | Hub module on the i7: SQLite history with rollups and the event timeline for its own PC (built, off until Tada turns it on). Registry and check-in built (#96, #104). Store-and-forward from other agents isn't (#106 closed) |
| ◐ | An agent on the **N95**, which wakes and shuts down Archie for the deck (`net.wake`, `net.shutdown`). The Inspiron and full management from the deck aren't done |
| ◐ | Services: systemd list and control in the agent (`gd-mod-services`). The deck's Services page was removed; Windows SCM isn't built |
| ◐ | Docker: read-only networks and containers in `gd-mod-net`. No control |
| ☑ | Network maps: Device, Home and Mobile Network Maps, Connections, Hosts, with provenance labels |
| ☐ | Remote terminal (PTY or ConPTY) behind the host-granted `terminal` scope |
| ◐ | History: CPU and memory charts from the hub. The time slider isn't built |

**Exit:** not reached. Only the i7 and the N95 are reachable from the deck, and history covers the hub's own PC.

---

## Phase 4: Extra Display

Details: [DISPLAY.md](DISPLAY.md).

| | Work |
|---|---|
| ☑ | GNOME Wayland: Mutter virtual monitor, NVENC/x264 over GlassDeck's own stream, input through RemoteDesktop, heartbeat release, other screens kept exactly, frames over 64 KiB, adaptive bitrate and quality presets, the pointer on an empty Extra Display (#197, confirmed by Tada 2026-12-09) |
| ☑ | EliteBook deck: touch, pen, mouse and keyboard; a circled X held for 1 s ends it (#202). The deck's Trackpad and Keyboard buttons were removed in #202 |
| ☑ | Displays › Monitors: arrangement with a 15 s keep/revert, saved layouts (#110). Brightness over DDC/CI is in the agent (#109); the deck has no brightness control, by Tada's choice |
| ☑ | Displays › Remote Desktop: Archie's own desktop over RDP from anywhere, waking it through the N95 (DISPLAY.md §10) |
| ◐ | Windows (Tao's PC server): Virtual Display Driver, ffmpeg capture and encode, input, tested in CI (DISPLAY.md §11). Tao didn't install it (2026-12-09) |
| ◐ | Android tablet: MediaCodec, touch, trackpad mode, keyboard (DISPLAY.md §12). Tested against a pretend PC only |
| ☐ | KDE, Sway and X11 backends reported with an honest status |

**Exit:** latency measured on Linux (DISPLAY.md §7) ☑; the monitor disappears and windows come back ☑; pulling the Wi-Fi mid-drag leaves no stuck keys: checked by freezing the deck, not yet by pulling the Wi-Fi.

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
