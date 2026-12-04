/* Dashboards: pages of widgets the person arranges themselves (ROADMAP
   Phase 5). Widgets sit on a 6-column grid; each can be added, removed,
   moved and resized. Several dashboards can be saved. They're kept on this
   deck (store 'deckBoards'), and are shared through the hub when the PC offers
   hub.boards (ui/deck-boards-sync.js, docs/HUB.md §3).

   Other files add widget kinds with:

     deckWidget({ type, label, cap, w, h, minW, minH, render })

     type    'cpu'; saved in the dashboard, so don't rename one
     label   shown in the add sheet
     cap     the capability it needs (null: always)
     w, h    the size it starts at, in cells; minW/minH the smallest (1)
     render  render(el): fill el. May return a cleanup function.

   The layout model (DeckBoards) has no DOM in it, so dev/widgets.test.mjs
   can run it in node. */
'use strict';

const WG_COLS = 6;
const WG_MAX_H = 4;
const DECK_WIDGETS = new Map();

function deckWidget(w) {
  if (!w || !w.type || typeof w.render !== 'function') throw new Error('deckWidget needs { type, label, render }');
  DECK_WIDGETS.set(w.type, Object.assign({ label: w.type, cap: null, w: 2, h: 1, minW: 1, minH: 1 }, w));
}

/** The dashboards and their layout. `save(boards)` is called after each change. */
class DeckBoards {
  constructor(saved, save = () => {}) {
    this.save = save;
    const ok = saved && Array.isArray(saved.boards) && saved.boards.length;
    this.boards = ok ? saved.boards.map((b) => ({ id: String(b.id), name: String(b.name || 'Dashboard'), widgets: (b.widgets || []).filter(DeckBoards.valid) })) : [{ id: 'b1', name: 'Dashboard', widgets: [] }];
    this.current = ok && this.boards.some((b) => b.id === saved.current) ? saved.current : this.boards[0].id;
    this.seq = Math.max(0, ...this.boards.flatMap((b) => [b, ...b.widgets]).map((x) => Number(String(x.id).replace(/\D/g, '')) || 0));
  }

  static valid(w) {
    return w && w.type && [w.x, w.y, w.w, w.h].every(Number.isInteger) && w.x >= 0 && w.y >= 0 && w.w >= 1 && w.h >= 1 && w.x + w.w <= WG_COLS && w.h <= WG_MAX_H;
  }

  static overlap(a, b) {
    return a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h;
  }

  toJSON() { return { boards: this.boards, current: this.current }; }
  commit() { this.save(this.toJSON()); }
  nextId(p) { this.seq += 1; return `${p}${this.seq}`; }

  board(id = this.current) { return this.boards.find((b) => b.id === id); }
  widget(id) { return this.board().widgets.find((w) => w.id === id); }

  /** True if rect r fits on the current board without covering another widget. */
  fits(r, ignore = null) {
    if (r.x < 0 || r.y < 0 || r.w < 1 || r.h < 1 || r.x + r.w > WG_COLS || r.h > WG_MAX_H) return false;
    return !this.board().widgets.some((o) => o.id !== ignore && DeckBoards.overlap(r, o));
  }

  /** The first free spot for a w×h widget, reading row by row. */
  spot(w, h) {
    w = Math.min(w, WG_COLS);
    for (let y = 0; ; y++) for (let x = 0; x + w <= WG_COLS; x++) if (this.fits({ x, y, w, h })) return { x, y };
  }

  add(type, def = DECK_WIDGETS.get(type) || {}) {
    const w = Math.min(def.w || 2, WG_COLS), h = Math.min(def.h || 1, WG_MAX_H);
    const it = { id: this.nextId('w'), type, ...this.spot(w, h), w, h };
    this.board().widgets.push(it);
    this.commit();
    return it;
  }

  remove(id) {
    const b = this.board(), n = b.widgets.length;
    b.widgets = b.widgets.filter((w) => w.id !== id);
    if (b.widgets.length !== n) this.commit();
  }

  /** Moves by (dx, dy) cells. Returns false, changing nothing, if it doesn't fit. */
  move(id, dx, dy) { return this.place(id, (w) => ({ ...w, x: w.x + dx, y: w.y + dy })); }

  /** Grows or shrinks by (dw, dh) cells, not below the kind's minimum. */
  resize(id, dw, dh) {
    return this.place(id, (w) => {
      const def = DECK_WIDGETS.get(w.type) || {};
      return { ...w, w: Math.max(def.minW || 1, w.w + dw), h: Math.max(def.minH || 1, w.h + dh) };
    });
  }

  place(id, f) {
    const w = this.widget(id);
    if (!w) return false;
    const r = f(w);
    if ((r.x === w.x && r.y === w.y && r.w === w.w && r.h === w.h) || !this.fits(r, id)) return false;
    Object.assign(w, { x: r.x, y: r.y, w: r.w, h: r.h });
    this.commit();
    return true;
  }

  /** Pulls widgets up into empty rows above them, so the board has no gaps. */
  compact() {
    const ws = [...this.board().widgets].sort((a, b) => a.y - b.y || a.x - b.x);
    let moved = false;
    for (const w of ws) while (w.y > 0 && this.fits({ ...w, y: w.y - 1 }, w.id)) { w.y -= 1; moved = true; }
    if (moved) this.commit();
    return moved;
  }

  addBoard(name) {
    const b = { id: this.nextId('b'), name: String(name || '').trim() || `Dashboard ${this.boards.length + 1}`, widgets: [] };
    this.boards.push(b);
    this.current = b.id;
    this.commit();
    return b;
  }

  renameBoard(id, name) {
    const b = this.board(id), n = String(name || '').trim();
    if (!b || !n) return false;
    b.name = n;
    this.commit();
    return true;
  }

  /** Deletes a dashboard. The last one can't go. */
  removeBoard(id) {
    if (this.boards.length < 2 || !this.board(id)) return false;
    this.boards = this.boards.filter((b) => b.id !== id);
    if (this.current === id) this.current = this.boards[0].id;
    this.commit();
    return true;
  }

  use(id) {
    if (!this.board(id) || this.current === id) return false;
    this.current = id;
    this.commit();
    return true;
  }
}

if (typeof module !== 'undefined') module.exports = { DeckBoards, deckWidget, DECK_WIDGETS, WG_COLS, WG_MAX_H };

/* ---- the built-in widgets ------------------------------------------------ */

if (typeof deckPage === 'function') {
  const teleMeter = (label, pick, sub) => (el) => {
    const hist = [];
    el.innerHTML = `<b class="c-title">${esc(label)}</b><span class="wg-big">–</span><span class="hint"></span><div class="wg-spark"></div>`;
    const big = el.querySelector('.wg-big'), hint = el.querySelector('.hint'), spark = el.querySelector('.wg-spark');
    return deckOnTele((t) => {
      if (!t || t.error) { big.textContent = '–'; hint.textContent = t && t.error ? t.error : ''; return; }
      const v = pick(t);
      hist.push(v); if (hist.length > 60) hist.shift();
      big.textContent = v == null ? '–' : `${Math.round(v)}%`;
      hint.textContent = sub(t);
      spark.innerHTML = deckSpark(hist);
    });
  };
  const memPct = (t) => (t.memory && t.memory.total_bytes ? (100 * t.memory.used_bytes) / t.memory.total_bytes : null);

  deckWidget({ type: 'cpu', label: 'Processor', cap: 'system.telemetry', w: 2, h: 1,
    render: teleMeter('Processor', (t) => (t.cpu || {}).util_pct, (t) => ((t.cpu || {}).temp_c != null ? `${Math.round(t.cpu.temp_c)}°C` : '')) });
  deckWidget({ type: 'memory', label: 'Memory', cap: 'system.telemetry', w: 2, h: 1,
    render: teleMeter('Memory', memPct, (t) => (t.memory ? `${fmtBytes(t.memory.used_bytes)} of ${fmtBytes(t.memory.total_bytes)}` : '')) });
  deckWidget({ type: 'gpu', label: 'Graphics', cap: 'system.telemetry', w: 2, h: 1,
    render: teleMeter('Graphics', (t) => ((t.gpus || [])[0] || {}).util_pct, (t) => { const g = (t.gpus || [])[0]; return g ? `${g.name || ''}${g.temp_c != null ? ` · ${Math.round(g.temp_c)}°C` : ''}` : 'No graphics card reported'; }) });
  deckWidget({ type: 'network', label: 'Network', cap: 'system.telemetry', w: 2, h: 1, render(el) {
    el.innerHTML = '<b class="c-title">Network</b><div class="deck-kvs"></div>';
    const box = el.querySelector('.deck-kvs');
    return deckOnTele((t) => {
      const up = ((t && t.net) || []).filter((n) => n.up);
      box.innerHTML = up.length ? up.map((n) => `<div class="deck-kv"><span>${esc(n.iface)}</span><b>↓ ${fmtRate(n.rx_bps)} ↑ ${fmtRate(n.tx_bps)}</b></div>`).join('') : '<span class="hint">No connection up</span>';
    });
  } });
  deckWidget({ type: 'uptime', label: 'Uptime', cap: 'system.telemetry', w: 1, h: 1, render(el) {
    el.innerHTML = '<b class="c-title">Up</b><span class="wg-big">–</span>';
    const big = el.querySelector('.wg-big');
    return deckOnTele((t) => { big.textContent = t && t.uptime_s != null ? fmtUptime(t.uptime_s) : '–'; });
  } });
  deckWidget({ type: 'clock', label: 'Clock', cap: null, w: 2, h: 1, render(el) {
    el.innerHTML = '<span class="wg-big wg-clock"></span><span class="hint"></span>';
    const big = el.querySelector('.wg-big'), day = el.querySelector('.hint');
    const tick = () => {
      const d = new Date();
      big.textContent = d.toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' });
      day.textContent = d.toLocaleDateString([], { weekday: 'long', day: 'numeric', month: 'long' });
    };
    tick();
    const t = setInterval(tick, 10000);
    return () => clearInterval(t);
  } });
  deckWidget({ type: 'note', label: 'Note', cap: null, w: 2, h: 2, render(el, item) {
    const key = `deckNote:${item.id}`;
    el.innerHTML = '<b class="c-title">Note</b><textarea class="wg-note" aria-label="Note" placeholder="Write something…"></textarea>';
    const ta = el.querySelector('textarea');
    ta.value = store.get(key, '');
    ta.addEventListener('input', () => store.set(key, ta.value));
  } });

  deckPage({ id: 'boards', label: 'Dashboards', parent: 'home', icon: DECK_ICONS.apps, cap: null, order: 5, render: deckRenderBoards });
}

/* ---- the page ------------------------------------------------------------ */

function deckRenderBoards(sec) {
  // the hub's copy, when this PC runs one; otherwise dashboards stay on this deck
  const hubCap = typeof deckCap === 'function' && deckCap('hub.boards');
  const sync = hubCap && hubCap.status !== 'unsupported' && typeof BoardSync === 'function'
    ? new BoardSync(deckCall, store.get('deckBoardsSync', null), (st) => store.set('deckBoardsSync', st)) : null;
  const applyRemote = (boards) => {
    const fresh = new DeckBoards({ boards, current: model.current }, () => {});
    model.boards = fresh.boards; model.current = fresh.current; model.seq = Math.max(model.seq, fresh.seq);
    store.set('deckBoards', model.toJSON());
    if (!editing) draw();
  };
  const model = new DeckBoards(store.get('deckBoards', null), (s) => {
    store.set('deckBoards', s);
    if (sync) sync.schedule(s.boards, applyRemote);
  });
  let editing = false, picked = null, stops = [];
  const usable = (def) => !def.cap || (deckCap(def.cap) && deckCap(def.cap).status !== 'unsupported');
  const stopAll = () => { stops.forEach((f) => { try { f(); } catch (e) { console.error(e); } }); stops = []; };

  function draw() {
    stopAll();
    const b = model.board();
    const tabs = model.boards.map((x) => `<button type="button" class="wg-tab${x.id === b.id ? ' on' : ''}" data-board="${esc(x.id)}">${esc(x.name)}</button>`).join('');
    const rows = Math.max(1, ...b.widgets.map((w) => w.y + w.h));
    sec.innerHTML = `
      <div class="wg-bar">
        <div class="wg-tabs" role="tablist">${tabs}</div>
        <div class="wg-acts">
          ${editing ? `<button type="button" class="btn" data-act="add">Add widget</button>
            <button type="button" class="btn" data-act="newboard">New dashboard</button>
            <button type="button" class="btn" data-act="rename">Rename</button>
            ${model.boards.length > 1 ? '<button type="button" class="btn danger" data-act="delboard">Delete dashboard</button>' : ''}` : ''}
          <button type="button" class="btn${editing ? ' primary' : ''}" data-act="edit">${editing ? 'Done' : 'Edit'}</button>
        </div>
      </div>
      ${editing ? (picked && model.widget(picked) ? `
        <div class="wg-tools" role="toolbar" aria-label="Arrange ${esc((DECK_WIDGETS.get(model.widget(picked).type) || {}).label || 'widget')}">
          <span class="hint">Move</span>
          <button type="button" class="btn" data-mv="-1,0" aria-label="Move left">←</button>
          <button type="button" class="btn" data-mv="0,-1" aria-label="Move up">↑</button>
          <button type="button" class="btn" data-mv="0,1" aria-label="Move down">↓</button>
          <button type="button" class="btn" data-mv="1,0" aria-label="Move right">→</button>
          <span class="hint">Size</span>
          <button type="button" class="btn" data-rs="-1,0" aria-label="Narrower">−W</button>
          <button type="button" class="btn" data-rs="1,0" aria-label="Wider">+W</button>
          <button type="button" class="btn" data-rs="0,-1" aria-label="Shorter">−H</button>
          <button type="button" class="btn" data-rs="0,1" aria-label="Taller">+H</button>
          <button type="button" class="btn danger" data-act="remove">Remove</button>
        </div>` : '<p class="hint wg-tip">Tap a widget to move, resize or remove it.</p>') : ''}
      <div class="wg-grid${editing ? ' editing' : ''}" style="--rows:${rows}">
        ${b.widgets.length ? '' : `<div class="card deck-card wg-empty"><b class="c-title">This dashboard is empty</b><p class="deck-p">${editing ? 'Tap Add widget to put something on it.' : 'Tap Edit, then Add widget.'}</p></div>`}
      </div>`;
    const grid = sec.querySelector('.wg-grid');
    for (const w of b.widgets) {
      const def = DECK_WIDGETS.get(w.type);
      const cell = document.createElement('div');
      cell.className = `card deck-card wg-cell${picked === w.id ? ' picked' : ''}`;
      cell.dataset.id = w.id;
      cell.style.gridArea = `${w.y + 1} / ${w.x + 1} / span ${w.h} / span ${w.w}`;
      const body = document.createElement('div');
      body.className = 'wg-body';
      cell.appendChild(body);
      if (!def) body.innerHTML = `<b class="c-title">Unknown widget</b><span class="hint">${esc(w.type)}</span>`;
      else if (!usable(def)) body.innerHTML = `<b class="c-title">${esc(def.label)}</b><span class="hint">Not on this PC</span>`;
      else {
        try { const f = def.render(body, w); if (typeof f === 'function') stops.push(f); }
        catch (e) { body.innerHTML = `<b class="c-title">${esc(def.label)}</b><span class="hint">${esc(e.message)}</span>`; }
      }
      grid.appendChild(cell);
    }
  }

  function addSheet() {
    const defs = [...DECK_WIDGETS.values()].filter(usable);
    const s = openSheet(`<h2>Add a widget</h2><p class="sub">It goes in the first free space. Tap it to move or resize it.</p>
      <div class="wg-pick">${defs.map((d) => `<button type="button" class="btn" data-type="${esc(d.type)}">${esc(d.label)}</button>`).join('')}</div>`);
    s.querySelector('.wg-pick').addEventListener('click', (e) => {
      const t = e.target.closest('[data-type]');
      if (!t) return;
      picked = model.add(t.dataset.type).id;
      closeSheet();
      draw();
    });
  }

  /** Asks for a dashboard name; then(name) runs with a non-empty one. */
  function nameSheet(title, value, then) {
    const s = openSheet(`<h2>${esc(title)}</h2><input type="text" maxlength="32" value="${esc(value)}" data-name>
      <div class="row"><button class="btn" data-save>Save</button><button class="btn ghost" data-close>Cancel</button></div>`);
    s.querySelectorAll('[data-close]').forEach((b) => b.addEventListener('click', closeSheet));
    const input = s.querySelector('[data-name]');
    setTimeout(() => { input.focus(); input.select(); }, 250);
    const save = () => { const n = input.value.trim(); if (!n) return; closeSheet(); then(n); };
    s.querySelector('[data-save]').addEventListener('click', save);
    input.addEventListener('keydown', (e) => { if (e.key === 'Enter') save(); });
  }

  sec.addEventListener('click', (e) => {
    const el = e.target.closest('button, .wg-cell');
    if (!el) return;
    if (el.dataset.board) { if (model.use(el.dataset.board)) { picked = null; draw(); } return; }
    const act = el.dataset.act;
    if (act === 'edit') { editing = !editing; picked = null; if (!editing) model.compact(); draw(); return; }
    if (act === 'add') { addSheet(); return; }
    if (act === 'newboard') { nameSheet('New dashboard', `Dashboard ${model.boards.length + 1}`, (n) => { model.addBoard(n); picked = null; draw(); }); return; }
    if (act === 'rename') { nameSheet('Rename dashboard', model.board().name, (n) => { if (model.renameBoard(model.current, n)) draw(); }); return; }
    if (act === 'delboard') {
      const id = model.current;
      confirmSheet(`Delete "${model.board().name}"?`, 'Its widgets go with it. Your other dashboards stay.', 'Delete', true)
        .then((yes) => { if (yes && sec.isConnected && model.removeBoard(id)) { picked = null; draw(); } });
      return;
    }
    if (act === 'remove') { model.remove(picked); picked = null; draw(); return; }
    if (el.dataset.mv || el.dataset.rs) {
      const [a, c] = (el.dataset.mv || el.dataset.rs).split(',').map(Number);
      const ok = el.dataset.mv ? model.move(picked, a, c) : model.resize(picked, a, c);
      if (ok) draw(); else toast("There's no room there.", true);
      return;
    }
    if (editing && el.classList.contains('wg-cell')) { picked = picked === el.dataset.id ? null : el.dataset.id; draw(); }
  });

  draw();
  if (sync) sync.pull(model.boards).then((b) => { if (b) applyRemote(b); }).catch(() => { /* hub away: this deck's copy stands */ });
  return stopAll;
}
