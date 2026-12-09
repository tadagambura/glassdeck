# The hub (Phase 3)

The hub is the optional part of GlassDeck that spans machines. Decks still talk to each PC directly for anything interactive (ARCHITECTURE D4). The hub is the backend of the **Cyber Networking** page (docs/CYBER.md): inventory, history and the event timeline for the homelab. It also keeps settings shared between decks.

This document covers where the hub runs, how decks reach it, and its first piece: **syncing dashboards between decks**. Inventory and history are in §4 and docs/CYBER.md.

> **Status (2026-12-09):** the agent side is built (`gd-mod-hub`: `hub.boards_*`, and history in `hub/hub.db` with the recorder, CYBER.md step 6). The deck no longer uses dashboard sync, because the dashboards were removed on 2026-12-05 (ROADMAP Phase 5). The hub is off on every PC until Tada turns it on (§5 step 4).

## 1. Where it runs

- The hub is **`glassdeckd` with the hub module switched on** (ARCHITECTURE §2). There is no second binary or second protocol.
- It runs on the **i7**, as ARCHITECTURE §2 says and Tada's brief confirms. The N95 and the Inspiron run plain agents that report to it. The i7 is turned on by hand, so while it's off the deck falls back to talking to each PC directly, and history has a gap that is drawn as a gap.
- Every agent registers the module, but it's **off** unless the agent config turns it on (`"modules": { "hub": { "enabled": true } }`). While it's off, its capability is `unsupported` and its methods say so, so other PCs' agents behave as before.
- Its data is in the agent's state directory: `hub/boards.json`, and history in SQLite (`hub/hub.db`, CYBER.md step 6). Dashboards stay a small JSON document, because they're one document per user, not a time series.

## 2. How decks reach it and authenticate

**Nothing new.** A deck pairs with the hub the same way it pairs with any PC: code, four words, SPKI pins on both sides (PROTOCOL §4). After that:

- Every call to the hub uses the deck's existing **per-device mTLS key** and the hub's pinned certificate, the same as any other PC.
- The hub knows the deck as a paired device, with an expiry and grants like anywhere else. Revoking the deck on the hub cuts off its sync.
- Hub methods have their own **scope, `hub.sync`**, granted on the hub (`glassdeck devices grant <deck> hub.sync`). This design doesn't change the default grant at pairing. Defaults and pairing wait on Tada.
- To the deck, the hub is a paired PC whose hello lists the **`hub.boards` capability**. If a deck has paired with a PC like that, it syncs. If not, dashboards stay on the deck, as they do today.

Later, commands relayed *through* the hub to other PCs are signed end to end with the deck's key (ARCHITECTURE §5), so a compromised hub can't issue them. Dashboard sync doesn't relay commands, so it doesn't need that yet.

## 3. What it stores and syncs: dashboards

One document per hub, shared by every deck Tada pairs with it. It holds the `DeckBoards` JSON the deck already saves (`{ boards: [...], current }`), without `current`: the dashboard on screen is per deck.

| Method | Risk | Does |
|---|---|---|
| `hub.boards_get` | Read | Returns `{ rev, boards, updated_at, updated_by }`. `rev` is 0 before anything has been saved. |
| `hub.boards_put` | Benign | Takes `{ base_rev, boards }`. Saves only if `base_rev` is still the current `rev`, and returns `{ saved: true, doc }` with the new `rev`. If another deck saved in between, it returns `{ saved: false, doc }` with the hub's copy, and nothing is saved. |

Sync on the deck:

1. On start, and when the Dashboards page opens, `boards_get`. If the hub's `rev` is newer than the one the deck last synced, the hub's copy replaces the local one. Local edits made while the hub was unreachable are kept first (step 3).
2. After each change, debounced to about one second, `boards_put` with the last synced `rev`.
3. On `conflict`, the newer document wins. The deck keeps its own version as a dashboard named "<name> (this deck)" when it differs, so nothing is lost silently, then saves the merged result.
4. When the hub can't be reached, the deck works from its local copy and tries again next time. A dashboard never fails to load because of the hub.

Widget contents that belong to one deck stay on that deck in this step. One example is a note widget's text, saved per widget id.

Limits: the document is at most 256 KiB, with at most 32 dashboards and 64 widgets each. The hub validates it against a schema (`protocol/v1/hub.schema.json`), as with every method.

## 4. The rest of Phase 3

- Agent registration and inventory: agents on the N95 and the Inspiron dial out, so they need no open inbound port. The registry's check-in over the uplink is built (REGISTRY.md); the pusher that sends history to the hub (#106) was closed unfinished.
- ✅ SQLite history with rollups and the event timeline, for the hub's own PC (CYBER.md step 6). ☐ Store-and-forward from other agents.
- A copy of each PC's audit log.
- Commands relayed through the hub, signed end to end.
- Other per-user settings (palette favourites, layouts) in the same document pattern as dashboards.

## 5. Skeleton plan (small PRs)

1. This document.
2. `protocol/v1/hub.schema.json` and a `gd-mod-hub` crate: `boards_get` and `boards_put` over a JSON file, with compare-and-set and an atomic write (temp file, then rename). Off unless the config turns it on. Tests cover rev, conflict, limits and a restart.
3. The deck: sync in `deck-widgets.js`, following §3 above. *(Removed on 2026-12-05 with the dashboards. See ROADMAP Phase 5. The agent side is unchanged.)*
4. Turning it on for real means setting `modules.hub.enabled` on the i7, and each deck needs a `hub.sync` grant. Pairing and grants wait on Tada.
