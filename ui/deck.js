/* The Windows deck app's own screens (GD.kind === 'tauri', docs/DECK.md §3).

   - Adding a PC: its address and code, the four words, then approval on the PC.
   - The list of paired PCs: switch between them, forget one.
   - The page list in the sidebar, and Home: what the PC offers (its
     capabilities, with honest notes) and live readings from system.telemetry.

   Other pages live in their own files (ui/deck-<page>.js, listed in
   index.html after this one) and register themselves:

     deckPage({ id, label, icon, cap, order, render })

     id      'health'; the page's section gets class "deck-page deck-health"
     label   shown in the sidebar and as the page title
     icon    SVG markup, e.g. SVG.heart
     cap     the capability that must not be 'unsupported' for the page to
             show (null: always). Without a connection only cap-less pages show.
     showUnsupported  true: show the page even when cap is 'unsupported', so
             it can say why (it still hides if the PC lacks the module)
     order   Home 0, Health 10, Processes 20, Sound 30, Media 40, Apps 50, Power 60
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

/** Adds a page to the sidebar (see the top of this file). */
function deckPage(p) {
  if (!p || !p.id || typeof p.render !== 'function') throw new Error('deckPage needs { id, label, render }');
  const i = DECK_PAGES.findIndex((x) => x.id === p.id);
  if (i >= 0) DECK_PAGES.splice(i, 1);
  DECK_PAGES.push(Object.assign({ label: p.id, icon: '', cap: null, order: 100 }, p));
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
    first with `ask` = { title, text, ok }, then calls again with the token.
    Resolves to null if the person says no. Always pass `ask` for a
    destructive method: the PC's own message is a generic one. */
async function deckCall(method, params = {}, ask = null) {
  if (!DECK.host) throw new GdError({ kind: 'unknown_host', message: 'No PC is paired yet.' });
  try {
    return await GD.call(DECK.host.id, method, params);
  } catch (e) {
    if (e.code !== GD.CODES.confirm_required || !e.data || !e.data.confirm_token) throw e;
    const a = ask || { title: 'Are you sure?', text: e.message, ok: 'Do it' };
    if (!(await confirmSheet(a.title, a.text, a.ok, true))) return null;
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
  attachPress($('#pcCta'), { scale: false, tap: deckCta });
  $('#ambient').addEventListener('pointerdown', (e) => { e.preventDefault(); e.stopPropagation(); hideAmbient(); });
  document.addEventListener('pointerdown', poke, true);
  poke();

  DECK.booted = true;
  if (S.prefs.homeOnStart) DECK.page = 'home';
  deckKiosk();
  deckNav();
  deckShow('connecting');
  try {
    await deckLoadHosts();
  } catch (e) {
    deckShow('broken', e.message);
    return;
  }
  if (DECK.host) deckConnect();
  else { deckShow('none'); deckPairSheet(true); }
}

function deckNav() {
  const nav = $('#tabs');
  nav.innerHTML = deckPages().map((p) => `<button class="ni" type="button" role="tab" data-page="${esc(p.id)}">${p.icon}<span>${esc(p.label)}</span></button>`).join('')
    + `<div class="sec">PCs</div>
    <button class="ni" type="button" data-pcs>${SVG.monitor}<span>Paired PCs</span></button>
    <button class="ni" type="button" data-add><span class="deck-plus">+</span><span>Add a PC</span></button>
    <button class="ni" type="button" data-this>${SVG.gear}<span>This deck</span></button>`;
  nav.querySelectorAll('[data-page]').forEach((b) => b.addEventListener('click', () => deckGo(b.dataset.page)));
  nav.querySelector('[data-pcs]').addEventListener('click', deckHostsSheet);
  nav.querySelector('[data-add]').addEventListener('click', () => deckPairSheet(false));
  nav.querySelector('[data-this]').addEventListener('click', deckSettingsSheet);
  deckMarkNav();
}

function deckMarkNav() {
  $('#tabs').querySelectorAll('[data-page]').forEach((b) => {
    const on = b.dataset.page === DECK.page;
    b.classList.toggle('on', on);
    b.setAttribute('aria-selected', String(on));
  });
}

function deckLeave() {
  const f = DECK.cleanup;
  DECK.cleanup = null;
  if (f) { try { f(); } catch (e) { console.error(e); } }
}

/** Shows page `id`, or the first page if it can't show for this PC. */
function deckGo(id) {
  const pages = deckPages();
  const p = pages.find((x) => x.id === id) || pages[0];
  if (!p) return;
  deckLeave();
  DECK.page = p.id;
  store.set('deckPage', p.id);
  $('#pageTitle').textContent = p.label;
  deckMarkNav();
  const pager = $('#pager');
  pager.innerHTML = '';
  const sec = document.createElement('section');
  sec.className = `page deck-page deck-${p.id}`;
  pager.appendChild(sec);
  const failed = (e) => { sec.innerHTML = `<div class="card deck-card deck-wide"><b class="c-title">This page couldn't load</b><p class="deck-p">${esc(e && e.message ? e.message : e)}</p></div>`; };
  let out;
  try { out = p.render(sec); } catch (e) { failed(e); return; }
  Promise.resolve(out).then((f) => {
    if (typeof f !== 'function') return;
    if (DECK.page === p.id && sec.isConnected) DECK.cleanup = f;
    else f();
  }, failed);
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

/** Connects to the current PC: hello, then live telemetry if it has any. */
async function deckConnect() {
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
    if (DECK.host === host) deckShow('offline', e.message);
    return;
  }
  deckShow('online');
  deckNav();
  deckGo(DECK.page);
  const tele = deckCap('system.telemetry');
  if (!DECK.stop && (!tele || tele.status !== 'unsupported')) {
    try {
      DECK.stop = await GD.subscribe(host.id, 'system.telemetry', {}, (data) => {
        deckTele(data);
      }, (status, err) => {
        if (status === 'reconnecting') deckShow('offline', 'The connection dropped. Reconnecting…');
        else if (status === 'live') deckShow('online');
        else if (status === 'ended') { DECK.stop = null; if (err) toast(err.message, true); }
      });
    } catch (e) {
      // the PC may not offer it, or this deck may lack the scope: Home says so
      deckTele({ error: e.message });
    }
  }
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

deckPage({ id: 'home', label: 'Home', icon: SVG.home, cap: null, order: 0, render: deckRenderHome });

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
  try { DECK.hosts = await GD.hosts(); } catch (e) { toast(e.message, true); return; }
  const s = openSheet(`<h2>Paired PCs</h2><p class="sub">This deck can control these PCs.</p>
    <div class="deck-hosts">${DECK.hosts.map((h, i) => `<div class="deck-host${DECK.host && h.id === DECK.host.id ? ' cur' : ''}">
      <span class="status lv-${h.online ? 'ok' : ''}"><i></i></span>
      <div><b>${esc(h.name)}</b><span class="hint">${esc(h.addr)}</span></div>
      ${DECK.host && h.id === DECK.host.id ? '<span class="hint">In use</span>' : `<button class="btn ghost" type="button" data-use="${i}">Use</button>`}
      <button class="btn ghost" type="button" data-forget="${i}">Forget</button></div>`).join('') || '<p class="hint">None yet.</p>'}</div>
    <div class="row"><button class="btn" type="button" data-add>Add a PC</button></div>`);
  s.querySelector('[data-add]').addEventListener('click', () => deckPairSheet(false));
  s.querySelectorAll('[data-use]').forEach((b) => b.addEventListener('click', () => {
    deckUse(DECK.hosts[+b.dataset.use]);
    closeSheet();
    deckConnect();
  }));
  s.querySelectorAll('[data-forget]').forEach((b) => b.addEventListener('click', async () => {
    const h = DECK.hosts[+b.dataset.forget];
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
// Wake-on-LAN, then keep trying to connect while the PC starts (about 90 s).
let deckWaking = null;
async function deckWake() {
  const host = DECK.host;
  if (!host || deckWaking) return;
  try {
    await GD.wake(host.id);
  } catch (e) { toast(e.message, true); return; }
  toast(`Waking ${host.name}… It can take a minute.`);
  $('#offlineWhy').textContent = `Sent the wake signal to ${host.name}. Waiting for it to start…`;
  const until = Date.now() + 90000;
  deckWaking = setInterval(async () => {
    if (DECK.host !== host || DECK.hello || Date.now() > until) {
      clearInterval(deckWaking);
      deckWaking = null;
      if (DECK.host === host && !DECK.hello) deckShow('offline', `${host.name} didn't wake. Is Wake-on-LAN on in its BIOS?`);
      return;
    }
    // ask quietly, so the banner keeps saying it's waiting; connect for real once it answers
    try { await GD.hello(host.id); } catch (e) { return; }
    clearInterval(deckWaking);
    deckWaking = null;
    if (DECK.host === host) deckConnect();
  }, 6000);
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
