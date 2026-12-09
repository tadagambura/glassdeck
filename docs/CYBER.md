# Cyber Networking: design and status

Cyber Networking is one of the deck's five top-level pages (Home, Media, My Apps, Displays, Cyber Networking). It is where the homelab is seen and run: the i7, the N95 and the Inspiron, and what they're connected to. Its backend is the hub on the i7 (docs/HUB.md).

**Real data only.** Every host, link and number comes from a source named on screen. Nothing animates unless a reading changed. A link is labelled **confirmed** (a source reported it) or **inferred** (deduced, with the reason shown). Nothing is drawn that no source reported. Missing data is shown as missing, not as zero.

> **Redesign 2026-12-04:** Services leaves this page; the main view is **Archie's Network** (Tada's devices, from the registry), and the map below is the **Network Map** of the wider home network. See docs/REGISTRY.md.

> **As built (2026-12-09):** the tabs are **Device Network Map** (Tada's own machines, linked by LAN and Tailscale), **Home Network Map** (the router and everything on the home network), **Mobile Network Map** (the deck's own network when it's away), **Connections** and **Hosts** (`ui/deck-netmap.js`, `ui/deck-netconns.js`, `ui/deck-hosts.js`). The registry's own Archie's Network page wasn't built (REGISTRY.md §9). Status of each step is in §3.

## 1. The three views

### 1.1 Network Map (2D, interactive)

The map has nodes and links, drawn on a canvas you can pan and zoom, with a side panel for the selected item.

| What | Source (per host agent) | Label |
|---|---|---|
| The hosts running agents (i7, N95, Inspiron) | the hub's inventory: each agent's hello and facts | confirmed |
| Tailscale peers and their tailnet links | `tailscaled`'s local API (`/status`: peers, online, last seen, direct or DERP relay) | confirmed; "via relay" when DERP |
| Docker networks and containers | the Docker Engine API on the local socket, read-only: networks, containers, attachments, IPs | confirmed |
| LAN neighbours | `/proc/net/arp` (or the netlink neighbour table): IP, MAC, interface, state | confirmed that it's on the link; the name is a hint from reverse DNS (private IPv4 only, looked up in the background, labelled "DNS name"), else the address. Only known hosts and paired PCs make a device Tada's, and their names win |
| mDNS services | Avahi over D-Bus (`org.freedesktop.Avahi`), where it's running | confirmed |
| The default gateway | the routing table | confirmed |
| "Same LAN" links between hosts | two hosts with addresses in the same subnet on an up interface | inferred: "same subnet 192.168.1.0/24" |

Layout: hosts sit in the middle, grouped by network (LAN, the tailnet, each Docker bridge). The person can drag nodes, and the hub saves the positions per map (the HUB.md document pattern). Physical and logical layers can be switched on and off. Every node and link in the panel shows its source and when it was last seen.

### 1.2 Hosts (per-host management)

Each host has a card, and a detail view behind it:

- **Health:** uptime, processor, memory, disks and network from `system.telemetry`, plus history from the hub (gaps are drawn as gaps).
- **Power:** Wake-on-LAN (the deck sends it, or the hub relays it to a host that's asleep), reboot and shutdown. These are the existing `power.*` methods with their risk confirmations, and need the scopes granted.
- **Services:** planned as a tab here, but dropped in the 2026-12-04 redesign. The old Services page (`ui/deck-services.js`) was removed in 3997801.
- An offline host shows when it was last seen, and Wake-on-LAN if its MAC is known.

### 1.3 Connection tracing (for the selected machine)

- Live TCP and UDP sockets from `/proc/net/{tcp,tcp6,udp,udp6}`: local and remote address and port, and state. Each one is matched to its process through `/proc/<pid>/fd`. As the agent's user, that only covers the user's own processes. The rest is shown as "owned by another user", until the helper offers a root-read operation.
- Each remote address is matched against the map: a known host, a Tailscale peer, a container, a LAN neighbour, or "internet" with reverse DNS. That gives the click-through "this connection goes to the N95's Jellyfin container".
- Bytes per connection need eBPF or conntrack. They aren't in v1, and the page says so instead of making a number up.
- Optional on request: `tracepath` to a remote, run with fixed arguments, showing the hops it really got.

## 2. Backend pieces

| Piece | Where | Methods / topics | Scope / risk |
|---|---|---|---|
| `net` module (new crate `gd-mod-net`) | every agent | `net.neighbours` (ARP and routes), `net.tailscale` (local API), `net.connections`, `net.mdns` | `monitor.read` / Read |
| `docker` read-only | every agent with Docker | `docker.networks`, `docker.containers` (no start or stop in v1) | `monitor.read` / Read. Container control later goes through the helper allowlist (ROADMAP) |
| Hub inventory and history | the i7 | `hub.inventory`, `hub.history`, `hub.events` (topic), `hub.map_layout_get/put` | `hub.sync` / Read or Benign |
| Agent → hub reporting | N95, Inspiron | agents dial out to the hub with their own device key and push hello, telemetry rollups and net snapshots; store-and-forward while the hub is away | a host-to-hub pairing, done by Tada |

The hub stores inventory and net snapshots as **append-only change events** in SQLite (ARCHITECTURE §7: raw samples kept 48 h, 1-minute rollups 30 days). The map at time T is rebuilt from those events.

## 3. Build order (small PRs, each one working end to end)

1. ✅ **`gd-mod-net` on the i7:** neighbours, routes and Tailscale from the local API, with fixture tests captured from this i7.
2. ✅ **Docker read-only:** networks and containers from the socket. The i7's real containers are the test data.
3. ✅ **The Cyber Networking page, map v1, i7 only:** draw what 1 and 2 report with provenance labels, plus a panel, pan and zoom. Checked at 1024×640.
4. ✅ **Connection tracing** for the i7: `net.connections` plus the panel, matched to the map.
5. ✅ **Hosts view:** health, power and Wake-on-LAN (the Services page was dropped instead, REGISTRY.md). This uses the current direct connection, one PC at a time.
6. **Hub inventory and history** (SQLite, events, rollups) on the i7. The page reads the hub when there is one.
   - 6a (done): `gd-mod-hub` stores change events and samples in `<state>/hub/hub.db`, and serves `hub.inventory` (optionally `at` a past time), `hub.history` (raw within 48 h, minute rollups for 30 days, gaps left as gaps) and `hub.events`. It's fed through `ingest_snapshot` and `ingest_telemetry`.
   - 6b (done): glassdeckd's recorder (`recorder.rs`), only when the hub is on: telemetry every 10 s and `net.snapshot` every minute through the router as an internal `monitor.read` caller, and retention hourly.
   - 6c (charts done): the deck shows CPU and memory history for the PC in use when it offers `hub.history` (`ui/deck-history.js`). The time slider isn't built. Turning the hub on for real waits on Tada (config and `hub.sync` grants).
7. ☐ **Agents on the N95 and the Inspiron, reporting to the hub.** The pusher (#106) was closed unfinished on 2026-12-09 (ROADMAP). Installing them and pairing them with the hub **wait on Tada's go-ahead**.
8. ☐ **Map layouts saved on the hub, and the time slider.**

Steps 1 to 6 only need the i7. Step 7 is where Tada's approval comes in.

## 4. Look

- Dark, high contrast, a "network operations" feel without noise. Each kind of node has a colour: hosts, the tailnet, Docker and unknown LAN devices. Confirmed links are solid; inferred links are dashed and labelled.
- A small, quiet live-change pulse on a node only when its data really changed. There's no fake traffic animation.
- Touch first: 44 px targets, pinch to zoom, tap for the panel. It's designed for 1024×640 first (the MatePad) and also covers the EliteBook.
