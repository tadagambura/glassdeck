/* The command palette (ROADMAP Phase 5): one search box across the paired
   PCs, the deck's pages and the PC's module methods. Ctrl+K (or ⌘K) or the
   search button in the header opens it.

   How much it asks first follows each action's risk (PROTOCOL.md §3):
     read     nothing to confirm: going to a page or another PC
     control  Benign methods (play/pause, launch an app, lock): one tap to confirm
     power    Destructive methods and process.kill (sleep, restart, shut
              down, end a process): hold the button to confirm

   The PC lists each method's risk in session.hello (`methods`); PAL_METHODS
   holds the labels, and the risks used for older PCs that don't send them.
   dev/palette.test.mjs checks each one against protocol/v1. The
   matching and ordering (palMatch, palRank) have no DOM, so the test can
   run them in node. */
'use strict';

const PAL_HOLD_MS = 1200;

/** Methods the palette can run without asking for anything else first.
    schema: the method's params type in protocol/v1/<module>.schema.json. */
const PAL_METHODS = [
  { method: 'media.play_pause', schema: 'media:ControlParams', cap: 'media.mpris', label: 'Play or pause', words: 'music resume stop', risk: 'control' },
  { method: 'media.next', schema: 'media:ControlParams', cap: 'media.mpris', label: 'Next track', words: 'skip music song', risk: 'control' },
  { method: 'media.prev', schema: 'media:ControlParams', cap: 'media.mpris', label: 'Previous track', words: 'back music song', risk: 'control' },
  { method: 'power.lock', schema: 'power:LockParams', cap: 'power.lock', label: 'Lock the PC', words: 'screen', risk: 'control' },
  { method: 'power.cancel', schema: 'power:CancelParams', cap: 'power.lock', label: 'Cancel a planned restart or shutdown', words: 'abort stop', risk: 'control' },
  { method: 'power.suspend', schema: 'power:SuspendParams', cap: 'power.suspend', label: 'Put the PC to sleep', words: 'suspend', risk: 'power' },
  { method: 'power.reboot', schema: 'power:RebootParams', cap: 'power.reboot', label: 'Restart the PC', words: 'reboot', risk: 'power' },
  { method: 'power.shutdown', schema: 'power:ShutdownParams', cap: 'power.shutdown', label: 'Shut down the PC', words: 'power off turn off', risk: 'power' },
];
/** Methods the palette runs once per thing it lists (an app, a process). */
const PAL_LISTED = [
  { method: 'apps.launch', schema: 'apps:LaunchParams', cap: 'apps.launch', risk: 'control' },
  { method: 'process.end', schema: 'process:EndParams', cap: 'process.list', risk: 'power' },
  { method: 'services.start', schema: 'services:ActParams', cap: 'services', risk: 'power' },
  { method: 'services.stop', schema: 'services:ActParams', cap: 'services', risk: 'power' },
  { method: 'services.restart', schema: 'services:ActParams', cap: 'services', risk: 'power' },
];

/** The palette's risk for `method`. A PC that lists its methods in
    session.hello (`methods: [{ method, scope, risk }]`) decides: destructive
    and consequential are held, benign is tapped, read needs nothing. Returns
    null when that PC doesn't have the method. Older PCs don't list them, so
    `fallback` (from PAL_METHODS) is used. */
function palRisk(method, hello, fallback) {
  const list = hello && Array.isArray(hello.methods) ? hello.methods : null;
  if (!list) return fallback;
  const m = list.find((x) => x && x.method === method);
  if (!m) return null;
  return { destructive: 'power', consequential: 'power', benign: 'control', read: 'read' }[m.risk] || fallback || 'power';
}

/** How a risk level is confirmed: 'none', 'tap' or 'hold'. */
const palConfirm = (risk) => (risk === 'power' ? 'hold' : risk === 'control' ? 'tap' : 'none');

const palNorm = (s) => String(s || '').toLowerCase().normalize('NFKD').replace(/[̀-ͯ]/g, '');

/** Scores how well `query` matches `text` (higher is better), or -1 for no
    match. Every query word must start a word in the text, or appear in it. */
function palMatch(query, text) {
  const q = palNorm(query).split(/\s+/).filter(Boolean);
  if (!q.length) return 0;
  const t = palNorm(text);
  const words = t.split(/[^a-z0-9]+/).filter(Boolean);
  let score = 0;
  for (const w of q) {
    if (words.some((x) => x === w)) score += 3;
    else if (words.some((x) => x.startsWith(w))) score += 2;
    else if (t.includes(w)) score += 1;
    else return -1;
  }
  return score;
}

/** Items that match `query`, best first, then by kind and label. */
function palRank(items, query, limit = 50) {
  const kind = { page: 0, host: 1, action: 2, app: 3, service: 4, process: 5 };
  return items
    .map((it) => ({ it, s: Math.max(palMatch(query, it.label) * 2, palMatch(query, `${it.label} ${it.words || ''} ${it.group || ''}`)) }))
    .filter((x) => x.s >= 0)
    .sort((a, b) => b.s - a.s || (kind[a.it.kind] ?? 9) - (kind[b.it.kind] ?? 9) || a.it.label.localeCompare(b.it.label))
    .slice(0, limit)
    .map((x) => x.it);
}

if (typeof module !== 'undefined') module.exports = { PAL_METHODS, PAL_LISTED, PAL_HOLD_MS, palConfirm, palRisk, palMatch, palRank };

/* ---- in the deck --------------------------------------------------------- */

if (typeof deckPage === 'function') {
  document.addEventListener('keydown', (e) => {
    if ((e.ctrlKey || e.metaKey) && !e.altKey && e.key.toLowerCase() === 'k') { e.preventDefault(); deckPalette(); }
  });
  // the header button; the deck's header is static markup in index.html
  const addButton = () => {
    const me = document.getElementById('me');
    if (!me || document.getElementById('palBtn')) return;
    me.insertAdjacentHTML('beforebegin', `<button class="round glass pal-btn" id="palBtn" type="button" aria-label="Search and commands (Ctrl+K)" title="Search and commands (Ctrl+K)">
      <svg viewBox="0 0 24 24"><path d="M15.5 14h-.79l-.28-.27A6.5 6.5 0 1 0 14 15.5l.27.28v.79l5 4.99L20.49 19zm-6 0a4.5 4.5 0 1 1 0-9 4.5 4.5 0 0 1 0 9z"/></svg></button>`);
    document.getElementById('palBtn').addEventListener('click', () => deckPalette());
  };
  if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', addButton); else addButton();
}

/** Everything the palette can offer right now. Lists (apps, processes) come
    from the PC and arrive later through `more`. */
function palItems() {
  const can = (cap) => { const c = cap && deckCap(cap); return !cap || (!!c && c.status !== 'unsupported'); };
  const items = deckPages().map((p) => ({ kind: 'page', label: p.label, group: 'Page', risk: 'read', run: () => deckGo(p.id) }));
  for (const h of DECK.hosts || []) {
    if (DECK.host && h.id === DECK.host.id) continue;
    items.push({ kind: 'host', label: `Switch to ${h.name}`, group: 'PC', words: 'pc computer host', risk: 'read', run: () => { deckUse(h); store.set('deckHost', h.id); deckConnect(); } });
  }
  if (DECK.host && DECK.hello) {
    for (const m of PAL_METHODS) {
      const risk = palRisk(m.method, DECK.hello, m.risk);
      if (risk && can(m.cap)) items.push({ kind: 'action', label: m.label, group: DECK.host.name, words: m.words, risk, method: m.method, params: {} });
    }
  }
  return items;
}

async function palMore() {
  const out = [];
  const can = (cap) => { const c = deckCap(cap); return !!c && c.status !== 'unsupported'; };
  if (!DECK.host || !DECK.hello) return out;
  const riskOf = (method) => palRisk(method, DECK.hello, PAL_LISTED.find((m) => m.method === method).risk);
  const appRisk = riskOf('apps.launch'), endRisk = riskOf('process.end');
  const jobs = [];
  if (appRisk && can('apps.launch')) jobs.push(deckCall('apps.list').then((r) => {
    for (const a of (r && r.apps) || []) out.push({ kind: 'app', label: `Open ${a.name}`, group: 'App', words: a.id, risk: appRisk, method: 'apps.launch', params: { id: a.id } });
  }).catch(() => {}));
  if (endRisk && can('process.list')) jobs.push(deckCall('process.list').then((r) => {
    const ps = ((r && r.processes) || []).filter((p) => !p.protected).sort((a, b) => (b.cpu_pct || 0) - (a.cpu_pct || 0)).slice(0, 40);
    for (const p of ps) out.push({ kind: 'process', label: `End ${p.name}`, group: `Process ${p.pid}`, words: 'kill quit close stop', risk: endRisk, method: 'process.end', params: { pid: p.pid, start_ticks: p.start_ticks } });
  }).catch(() => {}));
  const svcRisk = { start: riskOf('services.start'), stop: riskOf('services.stop'), restart: riskOf('services.restart') };
  if (can('services') && (svcRisk.start || svcRisk.restart)) jobs.push(deckCall('services.list', { bus: 'all' }).then((r) => {
    for (const u of (r && r.units) || []) {
      const short = u.name.replace(/\.service$/, '');
      const on = u.active === 'active';
      const verbs = on ? [['restart', 'Restart'], ['stop', 'Stop']] : [['start', 'Start']];
      for (const [v, l] of verbs) {
        if (!svcRisk[v] || (u.protected && v !== 'start')) continue;
        out.push({ kind: 'service', label: `${l} ${short}`, group: `${u.bus === 'user' ? 'Your' : 'System'} service · ${u.active}`, words: `service systemd ${u.description || ''}`,
          risk: svcRisk[v], method: `services.${v}`, params: { name: u.name, bus: u.bus } });
      }
    }
  }).catch(() => {}));
  await Promise.all(jobs);
  return out;
}

/** Calls a method the person already confirmed in the palette. If the PC
    still asks (a Destructive method), the hold already counted as yes. */
async function palCall(method, params) {
  try {
    return await GD.call(DECK.host.id, method, params);
  } catch (e) {
    if (e.code !== GD.CODES.confirm_required || !e.data || !e.data.confirm_token) throw e;
    return GD.call(DECK.host.id, method, Object.assign({}, params, { $confirm: e.data.confirm_token }));
  }
}

function deckPalette() {
  if (document.getElementById('palQ')) return;
  let items = palItems(), shown = [], sel = 0;
  const s = openSheet(`<div class="pal">
      <input type="search" id="palQ" placeholder="Search pages, PCs and actions" aria-label="Search pages, PCs and actions" autocomplete="off" spellcheck="false">
      <div class="pal-list" role="listbox" aria-label="Results"></div>
      <p class="hint pal-foot">↑↓ to choose · Enter to run · Esc to close</p></div>`, { wide: true });
  const q = s.querySelector('#palQ'), list = s.querySelector('.pal-list');
  const badge = { control: '<span class="pal-risk control">Tap to confirm</span>', power: '<span class="pal-risk power">Hold to confirm</span>' };

  const draw = () => {
    shown = palRank(items, q.value);
    sel = Math.min(sel, Math.max(0, shown.length - 1));
    list.innerHTML = shown.length ? shown.map((it, i) => `<button type="button" class="pal-item${i === sel ? ' on' : ''}" role="option" aria-selected="${i === sel}" data-i="${i}">
        <span class="pal-label">${esc(it.label)}</span><span class="hint">${esc(it.group || '')}</span>${badge[it.risk] || ''}</button>`).join('')
      : `<p class="deck-p pal-none">Nothing matches "${esc(q.value)}".</p>`;
    const on = list.querySelector('.on');
    if (on) on.scrollIntoView({ block: 'nearest' });
  };

  const run = async (it) => {
    if (!it) return;
    if (!it.method) { closeSheet(); it.run(); return; }
    const how = palConfirm(it.risk);
    if (how === 'tap' && !(await palAsk(it, false))) return;
    if (how === 'hold' && !(await palAsk(it, true))) return;
    try {
      const r = await palCall(it.method, it.params);
      toast(it.method === 'process.end' && r && r.how === 'killed' ? `${it.label.replace(/^End /, '')} didn't close, so it was stopped` : `Done: ${it.label}`);
    } catch (e) { toast(deckErrText(e), true); }
  };

  q.addEventListener('input', () => { sel = 0; draw(); });
  q.addEventListener('keydown', (e) => {
    if (e.key === 'ArrowDown') { e.preventDefault(); sel = Math.min(sel + 1, shown.length - 1); draw(); }
    else if (e.key === 'ArrowUp') { e.preventDefault(); sel = Math.max(sel - 1, 0); draw(); }
    else if (e.key === 'Enter') { e.preventDefault(); run(shown[sel]); }
    else if (e.key === 'Escape') { e.preventDefault(); closeSheet(); }
  });
  list.addEventListener('click', (e) => { const b = e.target.closest('[data-i]'); if (b) run(shown[Number(b.dataset.i)]); });

  draw();
  setTimeout(() => q.focus(), 50);
  palMore().then((more) => { if (q.isConnected && more.length) { items = items.concat(more); draw(); } });
}

/** Asks before an action: one tap, or a hold of PAL_HOLD_MS. Resolves true for yes. */
function palAsk(it, hold) {
  return new Promise((resolve) => {
    let done = false;
    const finish = (v) => { if (done) return; done = true; resolve(v); };
    const text = hold ? 'Hold the button until it fills. Let go to stop.' : 'Tap to go ahead.';
    const s = openSheet(`<h2>${esc(it.label)}?</h2><p class="sub">${esc(it.group || '')}</p><p class="deck-p">${esc(text)}</p>
      <div class="row"><button class="btn ${hold ? 'danger pal-hold' : ''}" type="button" data-ok>${hold ? '<i class="pal-fill"></i><span>Hold to confirm</span>' : 'Go ahead'}</button>
      <button class="btn ghost" type="button" data-no>Cancel</button></div>`, { onClose: () => finish(false) });
    const ok = s.querySelector('[data-ok]');
    s.querySelector('[data-no]').addEventListener('click', () => closeSheet());
    const yes = () => { finish(true); closeSheet(); };
    if (!hold) { ok.addEventListener('click', yes); setTimeout(() => ok.focus(), 50); return; }
    let timer = null;
    const fill = ok.querySelector('.pal-fill');
    const start = (e) => {
      if (timer || (e.type === 'keydown' && e.key !== 'Enter' && e.key !== ' ')) return;
      if (e.type === 'keydown' && e.repeat) return;
      e.preventDefault();
      fill.style.transition = `transform ${PAL_HOLD_MS}ms linear`;
      fill.style.transform = 'scaleX(1)';
      timer = setTimeout(yes, PAL_HOLD_MS);
    };
    const stop = () => {
      if (!timer) return;
      clearTimeout(timer); timer = null;
      fill.style.transition = 'transform 150ms ease-out';
      fill.style.transform = 'scaleX(0)';
    };
    ok.addEventListener('pointerdown', start);
    ['pointerup', 'pointerleave', 'pointercancel'].forEach((t) => ok.addEventListener(t, stop));
    ok.addEventListener('keydown', start);
    ok.addEventListener('keyup', stop);
    ok.addEventListener('contextmenu', (e) => e.preventDefault());
  });
}
