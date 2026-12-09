# Archie's Network: the device registry, check-in and recovery

> **Status (2026-12-09):** the backend is built: `gd-mod-registry` (#96) and the agent's uplink to the controller, `glassdeck controller pair` (#104). The registry module is off unless the config turns it on (`modules.registry.enabled`); the check-in runs once `glassdeck controller pair <ip:port>` has been done on an agent (kept in `<state>/uplink.json`). The deck's Archie's Network page and the admin, recovery and autostart steps (§9, steps 5-8) weren't built; Cyber Networking shows three network maps instead (CYBER.md). The design below is kept for when it's picked up again.

Cyber Networking has two views (Tada's brief, 2026-12-04):

1. **Archie's Network** (the main page): Tada's own devices as an organisational hierarchy. Archie (the i7, `Archie-MS-7D46`) is the root, the **Administration** branch holds the EliteBook, and **Associates** holds the N95, the Inspiron and anything registered later.
2. **Network Map**: the wider home network (internet, router, booster, household devices), drawn from observations (docs/CYBER.md §1.1).

The two are never merged into one graph. In Archie's Network an organisational edge ("Archie → Associates → N95") is drawn differently from a network edge ("N95 ↔ Inspiron talk to each other"), and the organisational one never implies a connection.

This document covers the backend that makes Archie's Network real: a persistent **registry** of devices, an authenticated **check-in** from each device, **reconciliation** of intended against observed state, and **recovery** after a power cut. The Services page is removed from Cyber Networking. Service control stays reachable per host from Hosts.

## 1. Three roles, separately placed

| Role | What it does | Today | Can move to |
|---|---|---|---|
| **Controller** | holds the registry, receives check-ins, reconciles, runs recovery | a `glassdeckd` with `modules.registry.enabled` | any always-on machine with `glassdeckd` |
| **Admin console** | the deck UI where Tada registers, approves and configures devices | the EliteBook (Tauri deck) | any paired deck |
| **Display** | the screen showing GlassDeck | the EliteBook | a tablet |

None of the three is hardcoded. The controller is set once on each agent with `glassdeck controller pair <ip:port>`, which keeps it in `<state>/uplink.json` (the plan was a `registry.controller` config value; the build went this way). The deck finds the controller as the paired PC whose hello lists the `registry` capability.

**Where the controller runs (Tada, 2026-12-04): the N95, permanently.** It's always on and runs Linux. It runs the registry **and** the hub (history, dashboard sync) together, and comes back by itself after a power cut. The i7 is switched on by hand, so it can't be the controller. The EliteBook is purely the portable touch deck and Extra Display. The N95 also runs Archie's always-on audio, so its agent disables the audio, soundboard, media, display and apps modules (`modules.<id>.enabled = false`) and never touches PipeWire.

Agents reach the controller through one **uplink** (`glassdeckd`): a single pairing (`glassdeck controller pair`, the same code-and-words ceremony as a deck, using the agent's own key), then one pinned connection. That connection carries both `registry.checkin` and the hub's `hub.report` (store-and-forward, built by the hub's owner). Everything is keyed by the caller's key fingerprint.

## 2. What is stored (persistent, survives power loss)

SQLite at `<state>/registry/registry.db`, WAL mode, `synchronous=FULL`, one transaction per change. Nothing lives only in memory. Every table keeps **intended** (what Tada said) apart from **observed** (what a device reported, with a timestamp and source).

- **devices**: `id` (the SPKI fingerprint of the device's agent key, a persistent identity that survives IP changes), `name`, `role` (`root` / `admin` / `associate`), `parent` (organisational), `trust` (`discovered` / `pending` / `registered` / `revoked`), `location` label, `notes`, `created_at`, `registered_by`.
- **interfaces**: per device: `mac`, `name`, `kind`, and the intended address: `reserved_ip` (a router DHCP reservation) or `static_ip` (set on the device), kept distinct.
- **expectations**: per device: agents and services that should be running (`glassdeckd`, `tailscaled`...), and whether the controller may restart each one (default: no).
- **links**: registered relationships with provenance. `org` (hierarchy), `net-observed` (from net.connections or neighbour data, with first and last seen), and `net-registered` (Tada said so, e.g. "Archie is wired to the booster"). Physical links can't be discovered, so they're only ever `net-registered`, and they're labelled that way.
- **infrastructure**: router, booster and access points as nodes with no agent: name, kind, MAC if known, and how they're known.
- **checkins**: the last report per device: time, addresses, interfaces, gateway, DNS, SSID, a health summary, and the agent version. Each check-in stores a summary, not the full history (history is the hub's job).
- **events**: append-only log of state changes (came online, went offline, IP changed, discrepancy found or cleared, recovery step tried, its result).

## 3. Trust and check-in

States: **discovered** (seen on the network, e.g. a neighbour MAC; no rights) → **pending** (an agent checked in with a key the controller doesn't know) → **registered** (Tada approved it in the admin console) → optionally **revoked**.

- An agent's identity is its device key (the SPKI fingerprint of its client certificate), never its IP or hostname.
- **Registered agents** check in over the normal protocol v1 transport: mutual TLS with both keys pinned, like a paired deck. They need only the `registry.checkin` scope.
- **Unknown agents** can't complete today's pinned mTLS, which only accepts paired devices. The controller therefore offers a separate **check-in listener**. It accepts any client certificate, but only for the single method `registry.checkin`. Each request is size-capped (16 KiB) and rate-limited per source IP (6 per minute), and the key is stored as `pending`, with everything it says about itself marked *claimed*. Any other method on that listener is refused, and a test covers it. Approving the key (Tada, a destructive action needing a fresh confirmation) pins it, so it moves to the normal transport.
- The agent pins the controller's key the first time it sees it (trust on first use), and shows the fingerprint so Tada can compare it in the admin console. A changed controller key stops check-ins until Tada re-approves it.
- Check-in carries: the hostname, OS, the agent version, interfaces with MAC, addresses and kind, the default gateway, DNS, the SSID and signal where on Wi-Fi, a health summary, and which expected services are running.
- Timing: on agent start, then every 60 s. Backoff to 5 min when the controller is unreachable, with jitter so a whole house of machines doesn't retry in lockstep after a power cut.
- Status derived on the controller, never stored as a fact: **online** (checked in within 3 intervals), **stale** (within 15 min), **offline** (longer, or never since the controller started, shown with the last-seen time), **not checked in yet** (registered, no check-in ever).
- Detail on demand: clicking a device asks that device's own agent for `system.telemetry` and `net.snapshot` live, through the deck's existing direct connection. The check-in holds a summary only.

Least privilege: a check-in may only write its own device's observed row. The controller never runs commands on a device because of a check-in. Restarts (§5) are separate methods with their own scope, `registry.recover`, granted per device by Tada.

## 4. Reconciliation

On every check-in, and every minute for the whole registry, the controller compares intended with observed and records **discrepancies**, each with a kind, the evidence, when it was first seen, and whether it's cleared:

- `ip-mismatch`: the device's address differs from its reservation or static IP (e.g. the reservation hasn't been entered on the router yet).
- `missing`: registered, but no check-in within the offline threshold.
- `service-down`: an expected agent or service isn't running.
- `changed-interface`: a new MAC, or an expected one is gone.
- `gateway-changed`, `dns-changed`: against the last good check-in.
- `unknown-key-claims-name`: a pending key claims a registered device's hostname. This is shown as a security warning.

A discrepancy is information first. Nothing is overwritten automatically.

## 5. Recovery after a power cut

Sequence, each step logged as an event:

1. The router and booster come back. Nothing for GlassDeck to do except wait; the controller's network check is "do I have a default route and can I reach the gateway".
2. The controller machine boots, and `glassdeckd` starts (systemd on Linux, a Task Scheduler task at boot on Windows, §6). It loads the registry from disk.
3. A **recovery window** opens (default 10 min): devices not yet checked in show as *waiting*, not as *missing*.
4. The agents on each device start at boot by themselves and check in with backoff. They never depend on the controller to start.
5. Each check-in is reconciled (§4).
6. At the end of the window, the controller writes a **recovery report**: who came back, who didn't, and the open discrepancies.
7. Automatic correction, only where Tada has enabled it per device and per service: restart an expected service through the device's own agent (the existing `services.*` methods), at most 3 tries with backoff, then escalate to "needs Tada". Wake-on-LAN for a registered device that's expected to be on (per device: `always_on`), at most twice.
8. What can't be automated is listed with its procedure. Examples: the router lost its reservations (re-enter them, §7), or a device's BIOS doesn't power on after AC loss (set "restore on AC power loss" in the BIOS).

Nothing here needs the internet. Discovery, check-in and recovery are LAN-only. Tailscale is used when present, never required.

### Resilience cases

| Case | Behaviour |
|---|---|
| Controller offline | agents keep running and keep retrying; the decks fall back to direct per-PC connections (as today); Archie's Network shows "controller unreachable, last known state at <time>" from the deck's cached copy |
| Archie offline | marked offline with its last-seen time; the hierarchy still draws (Archie is a registered root, not a live dependency) |
| Router or booster restart | check-ins fail for a while; the devices go stale, then come back; addresses are re-checked against reservations |
| Device changes IP | identity is the key, so it's the same device; `ip-mismatch` is raised if it has a reservation |
| `glassdeckd` crash | systemd `Restart=on-failure` / the Windows task's restart-on-failure; the registry is on disk with WAL |
| No internet | no effect on anything above |

## 6. Autostart

- **The deck (display role):** the Tauri app registers itself to start at sign-in (`HKCU\...\Run`), with an option in its settings. That's per user, and needs no admin rights.
- **The controller** is the N95 (systemd `--user` with lingering, `Restart=on-failure`), so it needs nothing on Windows.

## 7. DHCP reservations

Reservations live on the router. GlassDeck doesn't assume access to its admin page.

- `registry.dhcp_plan` reads the subnet, the gateway and the neighbour table from `net.snapshot` on the controller, plus every registered device's MAC. It proposes one address per registered interface, **outside** the router's DHCP pool, and checks each one against every address currently seen in the neighbour table. The pool range isn't discoverable from a client, so Tada enters it once (it's on the router's LAN page). Until then the plan says "pool unknown" and proposes nothing.
- The output is a table to type into the router: device, interface, MAC, the proposed IP, and why it's safe. The UI says clearly that a **reservation** is set on the router and the device stays on DHCP, while a **static IP** is set on the device itself. Reservations are recommended.
- Once entered, the plan's addresses become the intended `reserved_ip`s, and reconciliation reports any device that doesn't get its address.

## 8. API (module `registry`, protocol v1)

| Method | Risk | Scope | Does |
|---|---|---|---|
| `registry.list` | Read | `monitor.read` | devices, links, infrastructure, derived status, open discrepancies |
| `registry.device` | Read | `monitor.read` | one device: intended, the last check-in, events |
| `registry.checkin` | Benign | `registry.checkin` (agents only) | an agent reports itself; returns its trust state |
| `registry.approve` / `registry.revoke` | Destructive (fresh confirmation) | `registry.admin` | trust changes |
| `registry.update` | Consequential (audited) | `registry.admin` | name, role, parent, location, expectations, registered links |
| `registry.remove` | Destructive (fresh confirmation) | `registry.admin` | forget a device (its events stay) |
| `registry.dhcp_plan` | Read | `monitor.read` | §7 |
| `registry.recovery` | Read | `monitor.read` | the last recovery report |
| topic `registry.changed` | | `monitor.read` | pushed on any state change |

## 9. Build order (small PRs)

1. ✅ Network Map: LAN devices under the router, typed links (#91).
2. ✅ This document; Cyber nav: Services removed. (The nav later became the three network maps, CYBER.md.)
3. ✅ `gd-mod-registry` (builds on Linux and Windows from the first PR): schema, the store, trust states, reconciliation and the plan, with tests that cover restart, power loss (killed mid-write), an IP change, an unknown key and a stale device. Off unless config enables it.
4. ✅ Check-in client in `glassdeckd` (`uplink.rs`): the controller from `uplink.json` (`glassdeck controller pair`), backoff with jitter, and tests against a real controller in-process.
5. ☐ The deck: the Archie's Network page (the hierarchy graph, branches that expand and collapse, the device window with Health and Network tabs from the device's own agent), the mock, and node tests at 1024×640.
6. ☐ The admin flows: approve or revoke, add or remove, registered links and infrastructure (booster), the DHCP plan page.
7. ☐ Recovery: the window, the report, opt-in restarts, Wake-on-LAN, and a scripted test suite (§10).
8. ☐ The deck's own autostart on the EliteBook (§6, display role only).

Installing agents on the N95 and the Inspiron, pairing, grants and choosing the controller's host are **Tada's steps**. Each PR says so where it applies.

## 10. Recovery tests

Automated (in CI, with real `glassdeckd` processes and temp state directories): a controller restart; one agent restart; all agents restarting at once; the controller killed with `SIGKILL` mid-write, then the database checked; a device returning with a new IP; a device returning with a new MAC; an unknown key; and the controller down while the agents keep retrying.

Manual on the real machines, done with Tada: pulling the router's power, then the booster's; cutting the internet with the LAN up; and a full power cut. Each is to get a checklist and its expected result in `docs/RECOVERY-TESTS.md` (not written yet).
