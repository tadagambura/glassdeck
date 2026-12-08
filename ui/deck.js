/* The Windows deck app's own screens (GD.kind === 'tauri', docs/DECK.md §3).

   - Adding a PC: its address and code, the four words, then approval on the PC.
   - The list of paired PCs: switch between them, forget one.
   - The page list in the sidebar, and Home: what the PC offers (its
     capabilities, with honest notes) and live readings from system.telemetry.

   Other pages live in their own files (ui/deck-<page>.js, listed in
   index.html after this one) and register themselves:

     deckPage({ id, label, icon, cap, order, parent, render })

     id      'health'; the page's section gets class "deck-page deck-health"
     label   shown in the sidebar and as the page title
     icon    SVG markup, e.g. SVG.heart
     cap     the capability that must not be 'unsupported' for the page to
             show (null: always). Without a connection only cap-less pages show.
     showUnsupported  true: show the page even when cap is 'unsupported', so
             it can say why (it still hides if the PC lacks the module)
     parent  the main page it is a tab of: 'home', 'media', 'apps', 'displays'
             or 'cyber' (DECK_MAIN). Without one it is an optional module,
             listed under More and never in the main navigation.
     order   tab order inside its main page
     render  render(section): fill the section. May return (or resolve to) a
             cleanup function, run when the page is left or the PC changes:
             stop subscriptions and timers there.

   Pages call the PC with deckCall(), read capabilities with deckCap(), and
   follow the shared telemetry with deckOnTele(fn) instead of subscribing
   again. This file and the pages load after app.js and use its helpers
   ($, esc, SVG, store, toast, openSheet, ...). In the deck app, app.js
   starts deckBoot() instead of boot() once every script has loaded. */
'use strict';

const DECK = {
  hosts: [],
  knownBy: {},  // per PC id, the PCs it can power on (deckScan, deck-refresh.js)
  host: null,   // { id, name, addr, online }
  hello: null,  // session.hello: { host: { id, facts }, device, capabilities }
  stop: null,   // stops the telemetry subscription
  tele: null,   // the last system.telemetry reading, or { error }
  teleFns: new Set(),
  page: store.get('deckPage', 'home'),
  cleanup: null, // the shown page's cleanup
  booted: false,
};

const DECK_PAGES = [];

/* The deck's main navigation is exactly these five (Tada's brief). Every
   page registered with deckPage() lives inside one of them as a tab, by its
   `parent`; swiping sideways moves between them. Optional modules go under
   "More", never in the main list. */
const DECK_MAIN = [
  { id: 'home', label: 'Home', icon: SVG.home },
  { id: 'media', label: 'Media', icon: SVG.volup },
  { id: 'apps', label: 'My Apps', icon: SVG.task },
  { id: 'displays', label: 'Displays', icon: SVG.monitor },
  { id: 'cyber', label: 'Cyber Networking', icon: SVG.gear },
];

/** Adds a page to the sidebar (see the top of this file). */
function deckPage(p) {
  if (!p || !p.id || typeof p.render !== 'function') throw new Error('deckPage needs { id, label, render }');
  const i = DECK_PAGES.findIndex((x) => x.id === p.id);
  if (i >= 0) DECK_PAGES.splice(i, 1);
  if (p.parent && !DECK_MAIN.some((m) => m.id === p.parent)) throw new Error(`deckPage ${p.id}: parent must be one of ${DECK_MAIN.map((m) => m.id).join(', ')}`);
  // a page with no parent is an optional module: it goes under More
  DECK_PAGES.push(Object.assign({ label: p.id, icon: '', cap: null, order: 100, parent: null }, p, { more: !p.parent || !!p.more }));
  DECK_PAGES.sort((a, b) => a.order - b.order);
  if (DECK.booted) deckNav();
}

/** Pages that can show for the current PC. */
function deckPages() {
  return DECK_PAGES.filter((p) => {
    if (!p.cap) return true;
    const c = deckCap(p.cap);
    return !!c && (p.showUnsupported || c.status !== 'unsupported');
  });
}

/** Calls fn(reading) on every system.telemetry reading (a reading may be
    { error } when the PC won't send it). Returns a function that stops. */
function deckOnTele(fn) {
  DECK.teleFns.add(fn);
  if (DECK.tele) fn(DECK.tele);
  return () => DECK.teleFns.delete(fn);
}

function deckTele(reading) {
  DECK.tele = reading;
  DECK.teleFns.forEach((fn) => { try { fn(reading); } catch (e) { console.error(e); } });
}

const CAP_STATUS = { available: ['ok', 'Available'], degraded: ['warn', 'Partly available'], needs_setup: ['warn', 'Needs setup'], unsupported: ['bad', 'Not on this PC'] };

/** Calls a method on the current PC. A destructive one (code -32004) asks
    for the PIN first with `ask` = { title, text, ok } (deck-pin.js), then
    calls again with the token.
    Resolves to null if the person says no. Always pass `ask` for a
    destructive method: the PC's own message is a generic one. */
async function deckCall(method, params = {}, ask = null) {
  if (!DECK.host) throw new GdError({ kind: 'unknown_host', message: 'No PC is paired yet.' });
  try {
    return await GD.call(DECK.host.id, method, params);
  } catch (e) {
    if (e.code !== GD.CODES.confirm_required || !e.data || !e.data.confirm_token) throw e;
    const a = ask || { title: 'Are you sure?', text: e.message, ok: 'Do it' };
    if (!(await pinConfirm(a.title, a.text, a.ok))) return null;
    return GD.call(DECK.host.id, method, Object.assign({}, params, { $confirm: e.data.confirm_token }));
  }
}

function deckCap(id) {
  return ((DECK.hello && DECK.hello.capabilities) || []).find((c) => c.id === id) || null;
}

async function deckBoot() {
  $('#ver').textContent = `v${VERSION.replace(/\.0$/, '')}`;
  document.body.classList.add('deck-app');
  wirePrefs(document);
  applyPrefs();
  tickClock();
  setInterval(tickClock, 1000 * 15);

  let scrimDown = false;
  $('#scrim').addEventListener('pointerdown', () => { scrimDown = true; });
  $('#scrim').addEventListener('click', () => {
    if (!scrimDown) return;
    scrimDown = false;
    closeMenu();
    if ($('#sheet').dataset.dismiss) closeSheet();
  });
  $('#status').addEventListener('click', deckHostsSheet);
  $('#me').addEventListener('click', deckHostsSheet);
  $('#retryBtn').addEventListener('click', () => deckConnect());
  $('#wakeBtn').addEventListener('click', deckWake);
  $('#refreshBtn').addEventListener('click', deckRefreshAll);
  attachPress($('#pcCta'), { scale: false, tap: deckCta });
  $('#ambient').addEventListener('pointerdown', (e) => { e.preventDefault(); e.stopPropagation(); hideAmbient(); });
  document.addEventListener('pointerdown', poke, true);
  poke();

  DECK.booted = true;
  if (S.prefs.homeOnStart) DECK.page = 'home';
  deckKiosk();
  deckNav();
  deckSwipe($('#pager'));
  deckShow('connecting');
  try {
    await deckLoadHosts();
  } catch (e) {
    deckShow('broken', e.message);
    return;
  }
  deckMarkNav();
  if (DECK.host) deckConnect();
  else { deckShow('none'); deckPairSheet(true); }
}

/** The tabs of main page `mainId` that can show for this PC, in order. */
function deckTabs(mainId) {
  return deckPages().filter((p) => p.parent === mainId && !p.more);
}

/** The main page a page id belongs to ('home' for anything unknown). */
function deckMainOf(id) {
  if (DECK_MAIN.some((m) => m.id === id)) return id;
  const p = DECK_PAGES.find((x) => x.id === id);
  return (p && p.parent) || 'home';
}

function deckNav() {
  const nav = $('#tabs');
  const more = deckPages().filter((p) => p.more);
  nav.innerHTML = DECK_MAIN.map((m) => `<button class="ni" type="button" role="tab" data-page="${esc(m.id)}">${m.icon}<span>${esc(m.label)}</span></button>`).join('')
    + (more.length ? `<button class="ni" type="button" data-more>${SVG.gear}<span>More</span></button>` : '')
    + `<div class="sec">PCs</div>
    <button class="ni" type="button" data-pcs>${SVG.monitor}<span>Paired PCs</span></button>
    <button class="ni" type="button" data-add><span class="deck-plus">+</span><span>Add a PC</span></button>
    <button class="ni" type="button" data-this>${SVG.gear}<span>This deck</span></button>`;
  nav.querySelectorAll('[data-page]').forEach((b) => b.addEventListener('click', () => deckGo(b.dataset.page)));
  const mb = nav.querySelector('[data-more]');
  if (mb) mb.addEventListener('click', deckMoreSheet);
  nav.querySelector('[data-pcs]').addEventListener('click', deckHostsSheet);
  nav.querySelector('[data-add]').addEventListener('click', () => deckPairSheet(false));
  nav.querySelector('[data-this]').addEventListener('click', deckSettingsSheet);
  deckMarkNav();
}

/** Optional modules: listed here, never in the main navigation. */
function deckMoreSheet() {
  const more = deckPages().filter((p) => p.more);
  const sh = openSheet(`<h3>More</h3><div class="list">${more.map((p) => `<button class="btn" type="button" data-go="${esc(p.id)}">${esc(p.label)}</button>`).join('')}</div>`);
  if (!sh) return;
  sh.querySelectorAll('[data-go]').forEach((b) => b.addEventListener('click', () => { closeSheet(); deckGo(b.dataset.go); }));
}

function deckMarkNav() {
  const main = deckMainOf(DECK.page);
  $('#refreshBtn').hidden = main !== 'home' || !DECK.host;
  $('#tabs').querySelectorAll('[data-page]').forEach((b) => {
    const on = b.dataset.page === main;
    b.classList.toggle('on', on);
    b.setAttribute('aria-selected', String(on));
  });
}

function deckLeave() {
  const f = DECK.cleanup;
  DECK.cleanup = null;
  if (f) { try { f(); } catch (e) { console.error(e); } }
}

/** Shows a main page (its last-used tab) or a tab by id. */
function deckGo(id) {
  const main = DECK_MAIN.find((m) => m.id === deckMainOf(id)) || DECK_MAIN[0];
  const tabs = deckTabs(main.id);
  const more = deckPages().find((p) => p.id === id && p.more);
  const p = more || tabs.find((x) => x.id === id) || tabs.find((x) => x.id === store.get('deckTab:' + main.id, '')) || tabs[0] || null;
  deckLeave();
  DECK.page = p ? p.id : main.id;
  store.set('deckPage', DECK.page);
  if (p && !more) store.set('deckTab:' + main.id, p.id);
  $('#pageTitle').textContent = more ? p.label : main.label;
  deckMarkNav();
  const pager = $('#pager');
  pager.innerHTML = '';
  // the main page's tabs sit in the header, next to its title (the pager
  // scrolls sideways, so it can only hold the page itself)
  let strip = document.getElementById('deckSubtabs');
  if (strip) strip.remove();
  if (!more && tabs.length > 1) {
    strip = document.createElement('div');
    strip.id = 'deckSubtabs';
    strip.className = 'seg deck-subtabs';
    strip.setAttribute('role', 'tablist');
    strip.innerHTML = tabs.map((t) => `<button type="button" role="tab" data-tab="${esc(t.id)}" class="${t === p ? 'on' : ''}" aria-selected="${t === p}">${esc(t.label)}</button>`).join('');
    strip.querySelectorAll('[data-tab]').forEach((b) => b.addEventListener('click', () => deckGo(b.dataset.tab)));
    $('#pageTitle').insertAdjacentElement('afterend', strip);
  }
  const sec = document.createElement('section');
  sec.className = `page deck-page deck-${p ? p.id : main.id}`;
  pager.appendChild(sec);
  if (!p) {
    sec.innerHTML = `<div class="card deck-card deck-wide"><b class="c-title">${esc(main.label)}</b><p class="deck-p">${DECK.hello ? 'This PC offers nothing here yet.' : 'Connect to a PC to use this page.'}</p></div>`;
    return;
  }
  const failed = (e) => { sec.innerHTML = `<div class="card deck-card deck-wide"><b class="c-title">This page couldn't load</b><p class="deck-p">${esc(e && e.message ? e.message : e)}</p></div>`; };
  let out;
  try { out = p.render(sec); } catch (e) { failed(e); return; }
  Promise.resolve(out).then((f) => {
    if (typeof f !== 'function') return;
    if (DECK.page === p.id && sec.isConnected) DECK.cleanup = f;
    else f();
  }, failed);
}

/** Next (+1) or previous (-1) main page, wrapping. */
function deckStep(dir) {
  const i = DECK_MAIN.findIndex((m) => m.id === deckMainOf(DECK.page));
  deckGo(DECK_MAIN[(i + dir + DECK_MAIN.length) % DECK_MAIN.length].id);
}

/** Swiping isn't page navigation while the deck is a monitor, a sheet is
    open, or the finger started on something that drags. */
function deckSwipeOff(target) {
  if (DECK.page === 'display' || (typeof deckDisplayOn !== 'undefined' && deckDisplayOn)) return true;
  if (document.querySelector('.sheet.open, #scrim.on')) return true;
  return !!(target && target.closest && target.closest('input, textarea, select, [data-noswipe], .slider, canvas'));
}

/** Horizontal swipe on the page area moves between the five main pages. */
function deckSwipe(el) {
  let s = null;
  el.addEventListener('pointerdown', (e) => {
    s = e.isPrimary && !deckSwipeOff(e.target) ? { x: e.clientX, y: e.clientY, t: e.timeStamp } : null;
  });
  el.addEventListener('pointercancel', () => { s = null; });
  el.addEventListener('pointerup', (e) => {
    if (!s) return;
    const dx = e.clientX - s.x, dy = e.clientY - s.y, dt = e.timeStamp - s.t;
    s = null;
    if (deckIsSwipe(dx, dy, dt)) deckStep(dx < 0 ? 1 : -1);
  });
}

/** Far enough, mostly sideways, and quick. */
function deckIsSwipe(dx, dy, dt) {
  return Math.abs(dx) >= 80 && Math.abs(dx) > 2 * Math.abs(dy) && dt <= 700;
}

async function deckLoadHosts() {
  DECK.hosts = await GD.hosts();
  const want = store.get('deckHost', '');
  DECK.host = DECK.hosts.find((h) => h.id === want) || DECK.hosts[0] || null;
}

function deckUse(host) {
  if (typeof endDeckDisplay === 'function') endDeckDisplay(); // a display belongs to one PC
  deckLeave();
  if (DECK.stop) { DECK.stop(); DECK.stop = null; }
  DECK.host = host;
  DECK.hello = null;
  DECK.tele = null;
  store.set('deckHost', host ? host.id : '');
}

/** The first other paired PC that answers hello, or null. */
async function deckFallbackHost(cur) {
  let hosts = [];
  try { hosts = await GD.hosts(); } catch (e) { return null; }
  for (const h of hosts) {
    if (h.id === cur.id) continue;
    try { await GD.hello(h.id); return h; } catch (e) { /* off too */ }
  }
  return null;
}

/** Connects to the current PC: hello, then live telemetry if it has any.
    If it doesn't answer, falls back once to another paired PC that does. */
async function deckConnect(fallback = true) {
  const host = DECK.host;
  if (!host) return;
  deckShow('connecting');
  try {
    const hello = await GD.hello(host.id);
    if (DECK.host !== host) return;
    DECK.hello = hello;
    // the deck has just learned the PC's MACs, if it didn't know them
    if (hello.host && Array.isArray(hello.host.macs) && hello.host.macs.length) host.can_wake = true;
  } catch (e) {
    if (DECK.host !== host) return;
    deckShow('offline', e.message);
    // this PC is off: fall back to another paired PC that answers (the N95 is always on)
    if (fallback) {
      const other = await deckFallbackHost(host);
      if (other && DECK.host === host) {
        toast(`${host.name} isn't answering. Using ${other.name}.`);
        deckUse(other);
        return deckConnect(false);
      }
    }
    return;
  }
  deckShow('online');
  deckNav();
  deckGo(DECK.page);
  const tele = deckCap('system.telemetry');
  if (!DECK.stop && (!tele || tele.status !== 'unsupported')) DECK.stop = deckReadings(host);
}

/** Follows the PC's live readings until the returned function is called. Only a
    refusal by the PC ends it: if the connection drops at any point, even before
    the first reading, it asks again (after 2 s, then less often, up to 30 s). */
function deckReadings(host) {
  const REFUSED = [-32601, -32602, -32001, -32002, -32003];
  let stop = null, timer = 0, dead = false, wait = 2000, dropped = false;
  const down = () => { dropped = true; deckShow('offline', 'The connection dropped. Reconnecting…'); };
  const up = () => { if (dropped) { dropped = false; deckShow('online'); } };
  const over = (err) => {
    stop = null;
    if (err) deckTele({ error: err.message }); // Home and Sys Health say so
    if (err && err.kind === 'rpc' && REFUSED.includes(err.code)) { DECK.stop = null; return; }
    if (err && err.kind !== 'rpc') down();
    timer = setTimeout(start, wait);
    wait = Math.min(wait * 2, 30000);
  };
  async function start() {
    let ended = false;
    try {
      const s = await GD.subscribe(host.id, 'system.telemetry', {}, (data) => {
        if (dead) return;
        wait = 2000;
        deckTele(data);
      }, (status, err) => {
        if (dead) return;
        if (status === 'reconnecting') down();
        else if (status === 'live') up();
        else if (status === 'ended') { ended = true; over(err); }
      });
      if (dead) s();
      else if (!ended) { stop = s; up(); }
    } catch (e) { if (!dead) over(e); }
  }
  start();
  return () => { dead = true; clearTimeout(timer); if (stop) stop(); };
}

/** The sidebar card, the header and the offline bar for a connection state. */
function deckShow(state, why = '') {
  const h = DECK.host;
  const name = h ? h.name : 'No PC yet';
  const facts = DECK.hello && DECK.hello.host && DECK.hello.host.facts;
  $('#eyebrowPc').textContent = h ? h.name : 'GlassDeck';
  $('#meName').textContent = name;
  $('#meHost').textContent = h ? h.addr : 'Tap to add a PC';
  $('#pcTitle').textContent = name;
  $('#status .label').textContent = name;
  const online = state === 'online';
  for (const el of [$('#status'), $('#me')]) {
    el.classList.toggle('on', online);
    el.classList.toggle('off', !online && !!h);
  }
  const sub = {
    connecting: 'Connecting…',
    online: facts ? [facts.os, facts.desktop && facts.desktop.kind !== 'none' ? facts.desktop.kind : ''].filter(Boolean).join(' · ') : 'Connected',
    offline: why || "Can't reach the PC.",
    none: 'Pair this deck with a PC.',
    broken: why,
  }[state];
  $('#pcSub').textContent = sub || '';
  const cta = $('#pcCta');
  const lock = deckCap('power.lock');
  cta.dataset.mode = state === 'online' ? (lock && lock.status === 'available' ? 'lock' : 'pcs')
    : state === 'none' ? 'add' : state === 'broken' ? 'none' : 'retry';
  cta.textContent = { lock: 'Lock PC', pcs: 'Paired PCs', add: 'Add a PC', retry: 'Retry', none: '' }[cta.dataset.mode];
  cta.hidden = cta.dataset.mode === 'none';
  $('#offline').hidden = state !== 'offline';
  $('#wakeBtn').hidden = !(state === 'offline' && h && h.can_wake);
  $('#offlineWhy').textContent = why;
  if (state === 'broken' || state === 'none') {
    deckLeave();
    deckNav();
    deckRenderEmpty(state, why);
  }
}

async function deckCta() {
  const m = $('#pcCta').dataset.mode;
  if (m === 'add') deckPairSheet(false);
  else if (m === 'retry') deckConnect();
  else if (m === 'pcs') deckHostsSheet();
  else if (m === 'lock') {
    try { await deckCall('power.lock'); toast('Locked'); } catch (e) { toast(e.message, true); }
  }
}

// ------------------------------------------------------------------ Home
function deckRenderEmpty(state, why) {
  const pager = $('#pager');
  $('#pageTitle').textContent = 'Home';
  pager.innerHTML = state === 'broken'
    ? `<section class="page deck-page deck-home"><div class="card deck-card deck-wide"><b class="c-title">The deck couldn't start</b><p class="deck-p">${esc(why)}</p></div></section>`
    : `<section class="page deck-page deck-home"><div class="card deck-card deck-wide"><b class="c-title">No PC yet</b>
        <p class="deck-p">On the PC, run <code>glassdeck pair</code>. It shows its address and a 6-digit code to type here.</p>
        <div class="row"><button class="btn" type="button" data-add>Add a PC</button></div></div></section>`;
  const add = pager.querySelector('[data-add]');
  if (add) add.addEventListener('click', () => deckPairSheet(false));
}

/** A tab that says plainly it isn't built yet: no made-up data. */
function deckNotYet(title, text) {
  return (sec) => { sec.innerHTML = `<div class="card deck-card deck-wide"><b class="c-title">${esc(title)}</b><p class="deck-p">${esc(text)}</p><span class="hint">Not built yet.</span></div>`; return null; };
}
deckPage({ id: 'mynet', label: 'Device Network Map', parent: 'cyber', cap: null, order: 0, render: deckNotYet('Device Network Map', "Tada's computers, linked by LAN and Tailscale, show here.") });
deckPage({ id: 'network', label: 'Home Network Map', parent: 'cyber', cap: null, order: 10, render: deckNotYet('Home Network Map', 'The router and everything on the home network show here.') });
deckPage({ id: 'mobile', label: 'Mobile Network Map', parent: 'cyber', cap: null, order: 15, render: deckNotYet('Mobile Network Map', "This deck's own network shows here when it's away from home.") });

deckPage({ id: 'overview', label: 'Overview', parent: 'home', cap: null, order: 30, render: deckRenderHome });

function deckRenderHome(sec) {
  const hello = DECK.hello;
  if (!hello) { sec.innerHTML = '<div class="card deck-card deck-wide"><b class="c-title">Connecting…</b></div>'; return null; }
  const facts = (hello.host && hello.host.facts) || {};
  const dev = hello.device || {};
  const caps = (hello.capabilities || []).slice().sort((a, b) => a.id.localeCompare(b.id));
  const desk = facts.desktop || {};
  const row = (k, v) => (v ? `<div class="deck-kv"><span>${esc(k)}</span><b>${esc(v)}</b></div>` : '');
  sec.innerHTML = `
    <div class="card deck-card"><b class="c-title">${esc(DECK.host.name)}</b><span class="c-sub">${esc(DECK.host.addr)}</span>
      <div class="deck-kvs">${row('System', facts.os_version || facts.os)}
        ${row('Desktop', desk.kind && desk.kind !== 'none' ? [desk.kind, desk.version, desk.server].filter(Boolean).join(' ') : '')}
        ${row('This deck', dev.name)}${row('Allowed', (dev.scopes || []).join(', '))}</div></div>
    <div class="card deck-card"><b class="c-title">Live</b><span class="c-sub">system.telemetry</span><div class="deck-live" data-live></div></div>
    <div class="card deck-card deck-wide"><b class="c-title">What this PC offers</b>
      <ul class="deck-caps">${caps.map((c) => {
        const [lv, label] = CAP_STATUS[c.status] || ['', c.status];
        return `<li><span class="status lv-${lv}"><i></i><em>${esc(label)}</em></span><b>${esc(c.id)}</b>${c.note ? `<span class="hint">${esc(c.note)}</span>` : ''}</li>`;
      }).join('') || '<li><span class="hint">The PC lists no capabilities.</span></li>'}</ul></div>`;
  const live = sec.querySelector('[data-live]');
  deckRenderLive(live, DECK.tele);
  return deckOnTele((t) => deckRenderLive(live, t));
}

const fmtPct = (v) => (v == null ? 'unavailable' : `${Math.round(v)}%`);
const fmtTemp = (v) => (v == null ? '' : ` · ${Math.round(v)}°C`);
const fmtGB = (b) => (b == null ? '?' : `${(b / 1073741824).toFixed(1)} GB`);

function deckRenderLive(el, t) {
  if (!el) return;
  if (!t) { el.innerHTML = '<span class="hint">Waiting for the PC…</span>'; return; }
  if (t.error) { el.innerHTML = `<span class="hint">${esc(t.error)}</span>`; return; }
  const cpu = t.cpu || {};
  const mem = t.memory || {};
  const memPct = mem.used_bytes != null && mem.total_bytes ? (100 * mem.used_bytes) / mem.total_bytes : null;
  const rows = [
    ['Processor', fmtPct(cpu.util_pct) + fmtTemp(cpu.temp_c)],
    ['Memory', memPct == null ? 'unavailable' : `${fmtPct(memPct)} · ${fmtGB(mem.used_bytes)} of ${fmtGB(mem.total_bytes)}`],
    ...(t.gpus || []).map((g) => [g.name || 'Graphics', fmtPct(g.util_pct) + fmtTemp(g.temp_c)]),
  ];
  el.innerHTML = rows.map(([k, v]) => `<div class="deck-kv"><span>${esc(k)}</span><b>${esc(v)}</b></div>`).join('');
}

// ------------------------------------------------------- this deck
// Full screen and "keep the screen on" are on unless turned off: the deck
// usually sits on a desk in tablet mode. With a keyboard, holding Esc for two
// seconds leaves full screen too.
const deckPref = (k) => S.prefs[k] !== false;

function deckKiosk() {
  GD.app.fullscreen(deckPref('deckFull')).catch((e) => console.warn(e.message));
  GD.app.keepAwake(deckPref('deckAwake')).catch((e) => console.warn(e.message));
  let held = null;
  document.addEventListener('keydown', (e) => {
    if (e.key !== 'Escape' || e.repeat || held || !deckPref('deckFull')) return;
    held = setTimeout(() => {
      held = null;
      deckSetKiosk('deckFull', false);
      toast('Left full screen. Turn it back on in This deck.');
    }, 2000);
  });
  document.addEventListener('keyup', (e) => {
    if (e.key === 'Escape' && held) { clearTimeout(held); held = null; }
  });
}

function deckSetKiosk(k, on) {
  S.prefs[k] = on;
  savePrefs();
  (k === 'deckFull' ? GD.app.fullscreen(on) : GD.app.keepAwake(on)).catch((e) => toast(e.message, true));
}

function deckSettingsSheet() {
  const row = (k, label) => `<label class="switch"><span>${label}</span><input type="checkbox" data-kiosk="${k}" ${deckPref(k) ? 'checked' : ''}></label>`;
  const s = openSheet(`<h2>This deck</h2><p class="sub">How GlassDeck behaves on this screen.</p>
    ${row('deckFull', 'Full screen (hold Esc for 2 seconds to leave)')}
    ${row('deckAwake', 'Keep the screen on while GlassDeck is in front')}
    ${PREF_ROWS.flatMap(([, rows]) => rows).filter(([k]) => k === 'homeOnStart' || k === 'animate').map(([k, n]) => `<label class="switch"><span>${n}</span><input type="checkbox" data-pref="${k}"></label>`).join('')}
    <label class="switch"><span>Dim to a clock when idle</span><input type="checkbox" data-pref="dim"></label>`);
  s.querySelectorAll('[data-kiosk]').forEach((i) => i.addEventListener('change', () => deckSetKiosk(i.dataset.kiosk, i.checked)));
  wirePrefs(s);
}

// ------------------------------------------------------------ PC list
async function deckHostsSheet() {
  let hosts;
  try { hosts = DECK.hosts = await GD.hosts(); } catch (e) { toast(e.message, true); return; }
  const s = openSheet(`<h2>Paired PCs</h2><p class="sub">This deck can control these PCs.</p>
    <div class="deck-hosts">${hosts.map((h, i) => `<div class="deck-host${DECK.host && h.id === DECK.host.id ? ' cur' : ''}">
      <span class="status lv-${h.online ? 'ok' : ''}" data-dot="${i}"><i></i></span>
      <div><b>${esc(h.name)}</b><span class="hint">${esc(h.via || h.addr)}</span></div>
      ${DECK.host && h.id === DECK.host.id ? '<span class="hint">In use</span>' : `<button class="btn ghost" type="button" data-use="${i}">Use</button>`}
      <button class="btn ghost" type="button" data-forget="${i}">Forget</button></div>`).join('') || '<p class="hint">None yet.</p>'}</div>
    <div class="row"><button class="btn" type="button" data-add>Add a PC</button></div>`);
  // the list above only knows about open sessions: ask, then correct the dots
  deckScan().then((r) => s.querySelectorAll('[data-dot]').forEach((d) => {
    const h = r.hosts.find((x) => x.id === hosts[+d.dataset.dot].id);
    d.classList.toggle('lv-ok', !!h && h.online);
  }), (e) => console.warn(e.message));
  s.querySelector('[data-add]').addEventListener('click', () => deckPairSheet(false));
  s.querySelectorAll('[data-use]').forEach((b) => b.addEventListener('click', () => {
    deckUse(hosts[+b.dataset.use]);
    closeSheet();
    deckConnect();
  }));
  s.querySelectorAll('[data-forget]').forEach((b) => b.addEventListener('click', async () => {
    const h = hosts[+b.dataset.forget];
    const ok = await confirmSheet(`Forget ${h.name}?`,
      'This deck stops connecting to it. The PC keeps its record of this deck until you run `glassdeck devices revoke` there.', 'Forget', true);
    if (!ok) { deckHostsSheet(); return; }
    try {
      await GD.forget(h.id);
      toast(`Forgot ${h.name}`);
      if (DECK.host && DECK.host.id === h.id) deckUse(null);
      await deckLoadHosts();
      if (DECK.host) { deckUse(DECK.host); deckConnect(); } else { deckShow('none'); }
    } catch (e) { toast(e.message, true); }
  }));
}

// ----------------------------------------------------------------- wake
// Power the PC on (through a PC at home if one answers, deck-refresh.js), then
// keep asking while it starts. The banner says it's waiting; connect once it answers.
let deckWaking = false;
async function deckWake() {
  const host = DECK.host;
  if (!host || deckWaking) return;
  deckWaking = true;
  const gone = () => DECK.host !== host || !!DECK.hello;
  try {
    $('#offlineWhy').textContent = `Waking ${host.name}…`;
    const by = await deckPowerOn(host);
    if (gone()) return;
    $('#offlineWhy').textContent = `${by || 'This deck'} sent the wake signal to ${host.name}. Waiting for it to start…`;
    const up = await deckWaitFor(host.id, 120000, gone);
    if (gone()) return;
    if (up) deckConnect();
    else deckShow('offline', wakeFailText(host.name, by));
  } catch (e) {
    toast(deckErrText(e), true);
    if (!gone()) deckShow('offline', `Couldn't send the wake signal to ${host.name}.`);
  } finally { deckWaking = false; }
}

// ------------------------------------------------------------- pairing
async function deckPairSheet(firstRun) {
  let name = '';
  try { name = await GD.deviceName(); } catch (e) { /* the field stays empty */ }
  let busy = false;
  // Look once; the form is redrawn after a mistake and shows the same list.
  let found = null;
  let findErr = '';
  const looking = GD.discover().then((f) => { found = f; }, (e) => { found = []; findErr = e.message; });
  const foundHtml = () => {
    if (found === null) return '<p class="hint deck-found-wait"><span class="deck-spin sm"></span>Looking for PCs on this network…</p>';
    if (!found.length) return `<p class="hint">${esc(findErr || 'No PC answered on this network. Type its address below.')}</p>`;
    return found.map((f, i) => `<button class="deck-found" type="button" data-found="${i}" ${f.paired ? 'disabled' : ''}>
      ${SVG.monitor}<span><b>${esc(f.name)}</b><small>${esc(f.addrs[0])}${f.paired ? ' · already paired' : ''}</small></span></button>`).join('');
  };
  const form = (err = '', vals = {}) => {
    const s = openSheet(`<h2>Add a PC</h2>
      <p class="sub">On the PC, run <code>glassdeck pair</code>. It shows a 6-digit code.</p>
      <label>On this network</label><div class="deck-founds" data-founds>${foundHtml()}</div>
      <label>PC address</label><input type="text" data-addr placeholder="192.168.1.20" autocomplete="off" spellcheck="false" value="${esc(vals.addr || '')}">
      <label>Code</label><input type="tel" data-code placeholder="6 digits" maxlength="6" inputmode="numeric" autocomplete="off" value="${esc(vals.code || '')}">
      <label>This deck's name on the PC</label><input type="text" data-name maxlength="32" value="${esc(vals.name != null ? vals.name : name)}">
      <p class="deck-err" data-err ${err ? '' : 'hidden'}>${esc(err)}</p>
      <div class="row"><button class="btn" type="button" data-go>Pair</button>${firstRun ? '' : '<button class="btn ghost" type="button" data-close>Cancel</button>'}</div>`,
    { dismiss: !firstRun, onClose: () => { if (busy) GD.cancelPair().catch(() => {}); } });
    s.querySelectorAll('[data-close]').forEach((b) => b.addEventListener('click', closeSheet));
    const wireFound = () => s.querySelectorAll('[data-found]').forEach((b) => b.addEventListener('click', () => {
      const f = found[+b.dataset.found];
      s.querySelector('[data-addr]').value = f.addrs[0];
      s.querySelectorAll('[data-found]').forEach((o) => o.classList.toggle('on', o === b));
      s.querySelector('[data-code]').focus();
    }));
    wireFound();
    if (found === null) {
      looking.then(() => {
        const box = s.querySelector('[data-founds]');
        if (!box || !s.isConnected) return;
        box.innerHTML = foundHtml();
        wireFound();
        // one PC, nothing typed yet: fill it in
        const open = found.filter((f) => !f.paired);
        const addr = s.querySelector('[data-addr]');
        if (open.length === 1 && !addr.value) {
          addr.value = open[0].addrs[0];
          box.querySelector(`[data-found="${found.indexOf(open[0])}"]`).classList.add('on');
        }
      });
    }
    const get = () => ({ addr: s.querySelector('[data-addr]').value.trim(), code: s.querySelector('[data-code]').value.trim(), name: s.querySelector('[data-name]').value.trim() });
    const go = () => {
      const v = get();
      if (!v.addr) { s.querySelector('[data-addr]').focus(); return; }
      if (!/^\d{6}$/.test(v.code)) { form('The code is the 6 digits the PC shows.', v); return; }
      run(v);
    };
    s.querySelector('[data-go]').addEventListener('click', go);
    s.querySelectorAll('input').forEach((i) => i.addEventListener('keydown', (e) => { if (e.key === 'Enter') go(); }));
    setTimeout(() => { const f = s.querySelector(vals.addr ? '[data-code]' : '[data-addr]'); if (f) f.focus(); }, 250);
  };
  const step = (html) => openSheet(html, { dismiss: false, onClose: () => { if (busy) GD.cancelPair().catch(() => {}); } });

  const run = async (v) => {
    busy = true;
    step('<h2>Add a PC</h2><p class="sub">Talking to the PC…</p><div class="deck-spin"></div>');
    try {
      const host = await GD.pair(v.addr, v.code, v.name, {
        onWords: (words) => new Promise((resolve) => {
          const s = step(`<h2>Do these words match?</h2>
            <p class="sub">The PC shows four words too. Pair only if they're the same, in the same order.</p>
            <div class="deck-words">${words.map((w) => `<span>${esc(w)}</span>`).join('')}</div>
            <div class="row"><button class="btn" type="button" data-yes>They match</button><button class="btn ghost" type="button" data-no>They don't</button></div>`);
          s.querySelector('[data-yes]').addEventListener('click', () => resolve(true));
          s.querySelector('[data-no]').addEventListener('click', () => resolve(false));
        }),
        onStatus: (stage) => {
          if (stage === 'approve_on_pc') {
            step('<h2>Approve on the PC</h2><p class="sub">Type <b>y</b> where you ran <code>glassdeck pair</code>.</p><div class="deck-spin"></div>');
          }
        },
      });
      busy = false;
      closeSheet();
      toast(`Paired with ${host.name}`);
      await deckLoadHosts();
      deckUse(DECK.hosts.find((h) => h.id === host.id) || host);
      deckConnect();
    } catch (e) {
      busy = false;
      form(e.message, v);
    }
  };
  form();
}
