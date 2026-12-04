# The hub (Phase 3)

The hub is the optional part of GlassDeck that spans machines. Decks still talk to each PC directly for anything interactive (ARCHITECTURE D4). The hub keeps what should outlive one deck or one PC: settings shared between decks first, then inventory, history and the audit copy.

This document covers the first step: **syncing dashboards between decks**. The later parts are listed at the end so the first step doesn't block them.

## 1. Where it runs

- The hub is **`glassdeckd` with the hub module switched on** (ARCHITECTURE §2). There is no second binary or second protocol.
- It runs on the **N95**. The N95 is always on (it's Archie's ears), and the i7 is turned on by hand, so a hub on the i7 would vanish whenever the i7 is off. ARCHITECTURE §2 said the i7; this supersedes it.
- The module is turned on in the agent config (`"hub": { "enabled": true }`). It's off by default, so every other PC's agent stays as it is.
- Its data is in the agent's state directory, as `hub/boards.json`. Phase 3 history moves to SQLite (`hub/hub.db`, ARCHITECTURE §7). Dashboards stay a small JSON document, because they're one document per user, not a time series.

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
| `hub.boards_put` | Benign | Takes `{ base_rev, boards }`. Saves only if `base_rev` is still the current `rev`, then returns the new `rev`. If another deck saved in between, it returns `conflict` with the current document and nothing is saved. |

Sync on the deck:

1. On start, and when the Dashboards page opens, `boards_get`. If the hub's `rev` is newer than the one the deck last synced, the hub's copy replaces the local one. Local edits made while the hub was unreachable are kept first (step 3).
2. After each change, debounced to about one second, `boards_put` with the last synced `rev`.
3. On `conflict`, the newer document wins. The deck keeps its own version as a dashboard named "<name> (this deck)" when it differs, so nothing is lost silently, then saves the merged result.
4. When the hub can't be reached, the deck works from its local copy and tries again next time. A dashboard never fails to load because of the hub.

Widget contents that belong to one deck stay on that deck in this step. One example is a note widget's text, saved per widget id.

Limits: the document is at most 256 KiB, with at most 32 dashboards and 64 widgets each. The hub validates it against a schema (`protocol/v1/hub.schema.json`), as with every method.

## 4. Later in Phase 3 (not in this step)

- Agent registration and inventory: agents dial out to the hub, so the N95 needs no inbound hole on other machines.
- SQLite history with rollups, the event timeline, and store-and-forward from agents (ARCHITECTURE §7).
- A copy of each PC's audit log.
- Commands relayed through the hub, signed end to end.
- Other per-user settings (palette favourites, layouts) in the same document pattern as dashboards.

## 5. Skeleton plan (small PRs)

1. This document.
2. `protocol/v1/hub.schema.json` and a `gd-mod-hub` crate: `boards_get` and `boards_put` over a JSON file, with compare-and-set and an atomic write (temp file, then rename). The module stays unregistered unless the config enables it. Tests cover rev, conflict, limits and a restart.
3. The deck: sync in `deck-widgets.js`, following §3 above. The mock serves `hub.boards` with a fake hub, and node tests cover conflicts and offline use.
4. Turning it on for real on the N95 needs the agent there, plus pairing and a `hub.sync` grant from Tada, so it waits on Tada.
