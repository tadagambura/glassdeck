/* Dashboards synced through the hub (docs/HUB.md §3): one document of
   dashboards shared by every deck paired with the PC that runs the hub.
   - On opening Dashboards, hub.boards_get. If the hub has a newer rev, its copy
     replaces ours; edits made here while the hub was away are kept as well.
   - After each change (debounced ~1 s), hub.boards_put with the last synced rev.
   - On a conflict (another deck saved first) the hub's copy wins. A dashboard
     this deck changed differently is kept as "<name> (this deck)", so nothing is
     lost silently; then the merged result is saved.
   - Without a hub (no hub.boards capability) or while it's unreachable,
     dashboards stay on this deck as before. Which dashboard is on screen is
     always per deck. */
'use strict';

const SYNC_MAX_BOARDS = 32;
const sameJSON = (a, b) => JSON.stringify(a) === JSON.stringify(b);

/** Merges this deck's boards into the hub's. base is the boards at the last
    sync (null if never synced). Returns the boards to keep. */
function boardsMerge(hub, mine, base) {
  const out = (hub || []).map((b) => JSON.parse(JSON.stringify(b)));
  const baseById = new Map((base || []).map((b) => [b.id, b]));
  const ids = new Set(out.map((b) => b.id));
  for (const b of mine || []) {
    const h = out.find((x) => x.id === b.id);
    const was = baseById.get(b.id);
    if (h && sameJSON(h, b)) continue;                 // same on both
    if (was && sameJSON(was, b)) continue;             // unchanged here: the hub's version (or its delete) wins
    if (out.length >= SYNC_MAX_BOARDS) break;
    if (!h && !was) { out.push(b); ids.add(b.id); continue; } // new on this deck
    // changed here, and changed or deleted on the hub: keep ours alongside
    let id = `${b.id}d`;
    while (ids.has(id)) id += 'd';
    ids.add(id);
    out.push({ ...b, id: id.slice(0, 40), name: `${b.name} (this deck)`.slice(0, 64) });
  }
  return out;
}

class BoardSync {
  /** call(method, params) → Promise; state { rev, base } is saved through keep(). */
  constructor(call, state, keep = () => {}) {
    this.call = call;
    this.rev = (state && state.rev) || 0;
    this.base = (state && state.base) || null;
    this.keep = keep;
    this.timer = null;
  }

  _saved(doc) {
    this.rev = doc.rev;
    this.base = doc.boards;
    this.keep({ rev: this.rev, base: this.base });
  }

  /** Brings local boards up to date with the hub. Returns the boards to use,
      or null when nothing changed here. */
  async pull(local) {
    const doc = await this.call('hub.boards_get', {});
    if (doc.rev === 0) {                         // nothing on the hub yet: ours goes up
      await this.push(local);
      return null;
    }
    if (doc.rev === this.rev && sameJSON(local, this.base)) return null;
    const localEdits = this.base ? !sameJSON(local, this.base) : !(local.length === 1 && !local[0].widgets.length);
    if (!localEdits) { this._saved(doc); return doc.boards; }
    const merged = boardsMerge(doc.boards, local, this.base);
    this.rev = doc.rev;
    if (sameJSON(merged, doc.boards)) { this._saved(doc); return doc.boards; }
    return (await this.push(merged)) || merged;
  }

  /** Saves boards to the hub. On a conflict, merges and tries once more.
      Returns the boards now on the hub if they differ from what was sent. */
  async push(boards, retry = true) {
    const r = await this.call('hub.boards_put', { base_rev: this.rev, boards });
    if (r.saved) { this._saved(r.doc); return null; }
    const merged = boardsMerge(r.doc.boards, boards, this.base);
    this.rev = r.doc.rev;
    if (!retry) { this._saved(r.doc); return r.doc.boards; }
    return (await this.push(merged, false)) || merged;
  }

  /** push after things settle; onRemote(boards) if the hub's copy changed ours. */
  schedule(boards, onRemote, ms = 1000) {
    clearTimeout(this.timer);
    this.timer = setTimeout(() => {
      this.push(boards).then((b) => { if (b && onRemote) onRemote(b); }).catch(() => { /* offline: next change or visit retries */ });
    }, ms);
  }
}

if (typeof module !== 'undefined') module.exports = { BoardSync, boardsMerge, SYNC_MAX_BOARDS };
