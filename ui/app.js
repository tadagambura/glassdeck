/* GlassDeck tablet UI. Talks to the GlassDeck server on the PC.
   window.Native (from the Android app) is optional: the page also runs in a
   normal browser for development. */
'use strict';

const VERSION = '0.3.0';
const DEFAULT_PORT = 8787;
const BUNDLED = new Set(Object.keys(window.ICONS || {}));
const N = window.Native || null;

const $ = (s, el = document) => el.querySelector(s);
const esc = (s) => String(s == null ? '' : s).replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

const store = {
  get(k, d) { try { const v = localStorage.getItem('gd.' + k); return v == null ? d : JSON.parse(v); } catch (e) { return d; } },
  set(k, v) { localStorage.setItem('gd.' + k, JSON.stringify(v)); },
};

const S = {
  host: store.get('host', ''),
  pin: store.get('pin', ''),
  mac: store.get('mac', ''),
  pcId: store.get('pcId', ''),
  pairKey: store.get('pairKey', ''),
  verified: false,
  pcName: store.get('pcName', ''),
  layout: store.get('layout', null),
  state: null,
  health: null,
  online: false,
  fails: 0,
  page: store.get('page', 0),
  prefs: Object.assign({ animate: true, dimMin: 5, lastDim: 5, tablet: {}, haptics: true, homeOnStart: false, clockTemps: true, spin: true, toolsOpen: true },
    store.get('prefs', {})),
  netHist: [],
};
const savePrefs = () => store.set('prefs', S.prefs);
if (GD.legacy) GD.legacy.configure({ host: () => S.host, pin: () => S.pin, port: DEFAULT_PORT });

// ------------------------------------------------------------------ icons
const SVG = {
  prev: '<svg viewBox="0 0 24 24"><path d="M6 6h2v12H6zm3.5 6 8.5 6V6z"/></svg>',
  play: '<svg viewBox="0 0 24 24"><path d="M7 5v14l6-7zm7 0h3v14h-3z"/></svg>',
  next: '<svg viewBox="0 0 24 24"><path d="M16 6h2v12h-2zM6 18l8.5-6L6 6z"/></svg>',
  voldown: '<svg viewBox="0 0 24 24"><path d="M5 9v6h4l5 5V4L9 9zm11.5 3A4.5 4.5 0 0 0 14 8v8a4.5 4.5 0 0 0 2.5-4z"/></svg>',
  mute: '<svg viewBox="0 0 24 24"><path d="M16.5 12A4.5 4.5 0 0 0 14 8v2.2l2.45 2.45c.03-.2.05-.42.05-.65zM19 12c0 .94-.2 1.82-.54 2.64l1.51 1.51A8.8 8.8 0 0 0 21 12c0-4.28-3-7.86-7-8.77v2.06c2.89.86 5 3.54 5 6.71zM4.27 3 3 4.27 7.73 9H3v6h4l5 5v-6.73l4.25 4.25c-.67.52-1.42.93-2.25 1.18v2.06a9 9 0 0 0 3.69-1.81L19.73 21 21 19.73l-9-9zM12 4 9.91 6.09 12 8.18z"/></svg>',
  volup: '<svg viewBox="0 0 24 24"><path d="M3 9v6h4l5 5V4L7 9zm13.5 3A4.5 4.5 0 0 0 14 8v8a4.5 4.5 0 0 0 2.5-4zM14 3.23v2.06c2.89.86 5 3.54 5 6.71s-2.11 5.85-5 6.71v2.06c4.01-.91 7-4.49 7-8.77s-2.99-7.86-7-8.77z"/></svg>',
  lock: '<svg viewBox="0 0 24 24"><path d="M18 8h-1V6A5 5 0 0 0 7 6v2H6a2 2 0 0 0-2 2v10c0 1.1.9 2 2 2h12a2 2 0 0 0 2-2V10a2 2 0 0 0-2-2zm-6 9a2 2 0 1 1 0-4 2 2 0 0 1 0 4zm3.1-9H8.9V6a3.1 3.1 0 0 1 6.2 0z"/></svg>',
  sleep: '<svg viewBox="0 0 24 24"><path d="M12.3 2a9.9 9.9 0 1 0 9.6 12.4A8 8 0 0 1 12.3 2z"/></svg>',
  power: '<svg viewBox="0 0 24 24"><path d="M13 3h-2v10h2zm4.83 2.17-1.42 1.42A6.92 6.92 0 0 1 19 12a7 7 0 1 1-11.42-5.42L6.17 5.17A8.93 8.93 0 0 0 3 12a9 9 0 0 0 18 0c0-2.74-1.23-5.18-3.17-6.83z"/></svg>',
  fan: '<svg viewBox="0 0 24 24"><path d="M12 11a1 1 0 1 0 0 2 1 1 0 0 0 0-2zm.5-9C17 2 17.11 5.57 14.75 6.75c-.99.49-1.43 1.54-1.62 2.47.48.2.9.51 1.22.91 3.7-2 7.65-1.21 7.65 2.37 0 4.5-3.57 4.6-4.75 2.23-.5-.99-1.56-1.43-2.49-1.62-.2.49-.52.91-.92 1.23 1.99 3.69 1.2 7.66-2.38 7.66-4.5 0-4.6-3.58-2.24-4.76.98-.49 1.42-1.53 1.62-2.45-.49-.2-.92-.52-1.24-.92C5.92 14 2 13.2 2 9.62 2 5.12 5.56 5 6.74 7.37c.5.99 1.55 1.42 2.48 1.62.19-.48.51-.9.9-1.22C8.13 4.09 8.93.12 12.5 2z"/></svg>',
  closeAll: '<svg viewBox="0 0 24 24"><path d="M19 3H5a2 2 0 0 0-2 2v14c0 1.1.9 2 2 2h14a2 2 0 0 0 2-2V5a2 2 0 0 0-2-2zm0 16H5V8h14zM8.9 11.4l1.4-1.4 1.7 1.7 1.7-1.7 1.4 1.4-1.7 1.7 1.7 1.7-1.4 1.4-1.7-1.7-1.7 1.7-1.4-1.4 1.7-1.7z"/></svg>',
  monitor: '<svg viewBox="0 0 24 24"><path d="M21 3H3a2 2 0 0 0-2 2v11c0 1.1.9 2 2 2h7v2H8v2h8v-2h-2v-2h7a2 2 0 0 0 2-2V5a2 2 0 0 0-2-2zm0 13H3V5h18z"/></svg>',
  tablet: '<svg viewBox="0 0 24 24"><path d="M19 1H5a2 2 0 0 0-2 2v18c0 1.1.9 2 2 2h14a2 2 0 0 0 2-2V3a2 2 0 0 0-2-2zm-7 21a1.5 1.5 0 1 1 0-3 1.5 1.5 0 0 1 0 3zm7-4H5V4h14z"/></svg>',
  open: '<svg viewBox="0 0 24 24"><path d="M19 19H5V5h7V3H5a2 2 0 0 0-2 2v14c0 1.1.9 2 2 2h14a2 2 0 0 0 2-2v-7h-2zM14 3v2h3.59l-9.83 9.83 1.41 1.41L19 6.41V10h2V3z"/></svg>',
  restart: '<svg viewBox="0 0 24 24"><path d="M17.65 6.35A7.96 7.96 0 0 0 12 4a8 8 0 1 0 7.74 10h-2.08A6 6 0 1 1 12 6c1.66 0 3.14.69 4.22 1.78L13 11h7V4z"/></svg>',
  close: '<svg viewBox="0 0 24 24"><path d="M19 6.41 17.59 5 12 10.59 6.41 5 5 6.41 10.59 12 5 17.59 6.41 19 12 13.41 17.59 19 19 17.59 13.41 12z"/></svg>',
  kill: '<svg viewBox="0 0 24 24"><path d="M12 2a10 10 0 1 0 0 20 10 10 0 0 0 0-20zm5 13.59L15.59 17 12 13.41 8.41 17 7 15.59 10.59 12 7 8.41 8.41 7 12 10.59 15.59 7 17 8.41 13.41 12z"/></svg>',
  rename: '<svg viewBox="0 0 24 24"><path d="M3 17.25V21h3.75L17.81 9.94l-3.75-3.75zM20.71 7.04a1 1 0 0 0 0-1.41l-2.34-2.34a1 1 0 0 0-1.41 0l-1.83 1.83 3.75 3.75z"/></svg>',
  swap: '<svg viewBox="0 0 24 24"><path d="M6.99 11 3 15l3.99 4v-3H14v-2H6.99zM21 9l-3.99-4v3H10v2h7.01v3z"/></svg>',
  check: '<svg viewBox="0 0 24 24"><path d="M9 16.17 4.83 12l-1.42 1.41L9 19 21 7l-1.41-1.41z"/></svg>',
  remove: '<svg viewBox="0 0 24 24"><path d="M19 13H5v-2h14z"/></svg>',
  trash: '<svg viewBox="0 0 24 24"><path d="M6 19c0 1.1.9 2 2 2h8a2 2 0 0 0 2-2V7H6zM19 4h-3.5l-1-1h-5l-1 1H5v2h14z"/></svg>',
  chevron: '<svg viewBox="0 0 24 24"><path d="M10 6 8.59 7.41 13.17 12l-4.58 4.59L10 18l6-6z"/></svg>',
  heart: '<svg viewBox="0 0 24 24"><path d="M3.5 12h4l2-5 4 10 2-5h5" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/></svg>',
  files: '<svg viewBox="0 0 24 24"><path d="M10 4H4a2 2 0 0 0-2 2v12c0 1.1.9 2 2 2h16a2 2 0 0 0 2-2V8a2 2 0 0 0-2-2h-8z"/></svg>',
  task: '<svg viewBox="0 0 24 24"><path d="M3 13h2v7H3zm4-4h2v11H7zm4-5h2v16h-2zm4 8h2v8h-2zm4-3h2v11h-2z"/></svg>',
  home: '<svg viewBox="0 0 24 24"><path d="M10 20v-6h4v6h5v-8h3L12 3 2 12h3v8z"/></svg>',
  tools: '<svg viewBox="0 0 24 24"><path d="M4 6h10v2H4zm0 5h16v2H4zm0 5h7v2H4zm13-11h3v4h-3zm-4 10h3v4h-3z"/></svg>',
  down: '<svg viewBox="0 0 24 24"><path d="M7.41 8.59 12 13.17l4.59-4.58L18 10l-6 6-6-6z"/></svg>',
  gear: '<svg viewBox="0 0 24 24"><path d="M19.43 12.98a7.8 7.8 0 0 0 0-1.96l2.11-1.65a.5.5 0 0 0 .12-.64l-2-3.46a.5.5 0 0 0-.61-.22l-2.49 1a7.3 7.3 0 0 0-1.69-.98l-.38-2.65A.49.49 0 0 0 14 2h-4c-.25 0-.46.18-.49.42l-.38 2.65c-.61.25-1.17.59-1.69.98l-2.49-1a.5.5 0 0 0-.61.22l-2 3.46a.49.49 0 0 0 .12.64l2.11 1.65a7.9 7.9 0 0 0 0 1.96l-2.11 1.65a.5.5 0 0 0-.12.64l2 3.46c.12.22.39.3.61.22l2.49-1c.52.4 1.08.73 1.69.98l.38 2.65c.03.24.24.42.49.42h4c.25 0 .46-.18.49-.42l.38-2.65c.61-.25 1.17-.59 1.69-.98l2.49 1c.23.09.49 0 .61-.22l2-3.46a.5.5 0 0 0-.12-.64zM12 15.5a3.5 3.5 0 1 1 0-7 3.5 3.5 0 0 1 0 7z"/></svg>',
};

function base() {
  return S.host.includes(':') ? `http://${S.host}` : `http://${S.host}:${DEFAULT_PORT}`;
}

function iconUrl(q) {
  return `${base()}/icon?${q}&pin=${encodeURIComponent(S.pin)}`;
}

function isLight(hex) {
  const m = /^#?([0-9a-f]{6})$/i.exec(hex || '');
  if (!m) return false;
  const n = parseInt(m[1], 16);
  return (0.299 * (n >> 16) + 0.587 * ((n >> 8) & 255) + 0.114 * (n & 255)) > 200;
}

function glyphHTML(name, g) {
  if (g === 'files' || g === 'task' || g === 'gear') return `<span class="glyph">${SVG[g]}</span>`;
  if (g === 'prime') return '<span class="glyph" style="font-size:17px">prime</span>';
  const text = g || (name || '?').replace(/[^A-Za-z0-9+]/g, '').slice(0, 2) || '?';
  return `<span class="glyph">${esc(text)}</span>`;
}

function iconHTML(tile) {
  const color = tile.color || '#3A3A3C';
  const icon = tile.icon || 'pc';
  if (BUNDLED.has(icon)) {
    return `<div class="app-icon${isLight(color) ? ' light' : ''}" style="--c:${esc(color)}"><svg class="logo" viewBox="0 0 24 24"><path d="${window.ICONS[icon]}"/></svg></div>`;
  }
  if (icon.startsWith('glyph:')) {
    return `<div class="app-icon" style="--c:${esc(color)}">${glyphHTML(tile.name, icon.slice(6))}</div>`;
  }
  const src = tile.proc ? iconUrl('proc=' + encodeURIComponent(tile.proc))
    : tile.id ? iconUrl('id=' + encodeURIComponent(tile.id)) : iconUrl('app=' + encodeURIComponent(tile.appId));
  return `<div class="app-icon pc" style="--c:${esc(color)}"><img alt="" loading="lazy" src="${esc(src)}" data-name="${esc(tile.name)}"></div>`;
}

// A PC icon that fails to load becomes a coloured letter tile.
document.addEventListener('error', (e) => {
  const img = e.target;
  if (img.tagName !== 'IMG' || !img.closest('.app-icon.pc')) return;
  const box = img.parentElement;
  box.classList.remove('pc');
  box.innerHTML = glyphHTML(img.dataset.name);
}, true);

// -------------------------------------------------------------------- api
// The PC's original HTTP API. ui/transport.js (GD.legacy) sends it, with the PIN.
function api(path, opts = {}) {
  return GD.legacy.request(path, opts);
}

// ------------------------------------------------------------- feedback
function haptic(ms) {
  if (S.prefs.haptics === false) return;
  try { if (N && N.vibrate) N.vibrate(ms); else if (navigator.vibrate) navigator.vibrate(ms); } catch (e) { /* no haptics */ }
}

let toastTimer = null;
function toast(msg, err = false) {
  const el = $('#toast');
  el.textContent = msg;
  el.className = 'toast glass' + (err ? ' err' : '');
  el.hidden = false;
  el.style.animation = 'none'; void el.offsetWidth; el.style.animation = '';
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => { el.hidden = true; }, Math.max(err ? 4200 : 2400, String(msg).length * 55));
}

// ---------------------------------------------------------- press logic
// The tap fires on finger-up, not on the browser's click: inside the swipeable
// pager, click is lost when the finger wobbles, when it lifts just outside a
// tile that shrank under it, or when a swipe was still settling. The click
// the browser sends afterwards is swallowed, so whatever the tap opened under
// the finger doesn't get pressed too.
let swallowClickUntil = 0;
document.addEventListener('click', (e) => {
  if (Date.now() < swallowClickUntil) { swallowClickUntil = 0; e.stopPropagation(); e.preventDefault(); }
}, true);

function attachPress(el, { tap, long, scale = true }) {
  let timer = null, sx = 0, sy = 0, active = false, fired = false, moved = false, inner = false;
  const cancel = () => { active = false; clearTimeout(timer); el.classList.remove('pressed'); };
  el.addEventListener('pointerdown', (e) => {
    if (e.button > 0) return;
    active = true; fired = false; moved = false; sx = e.clientX; sy = e.clientY;
    // a press on a button inside this element (a key, a swatch) is that button's
    const c = e.target.closest && e.target.closest('button, input, label, select');
    inner = !!c && c !== el && el.contains(c);
    const r = el.getBoundingClientRect();
    el.style.setProperty('--px', `${e.clientX - r.left}px`);
    el.style.setProperty('--py', `${e.clientY - r.top}px`);
    if (scale) el.classList.add('pressed');
    if (long) {
      timer = setTimeout(() => {
        fired = true; active = false; el.classList.remove('pressed');
        haptic(22); long(e);
      }, 480);
    }
  });
  el.addEventListener('pointermove', (e) => {
    if (active && Math.hypot(e.clientX - sx, e.clientY - sy) > 12) { moved = true; cancel(); }
  });
  el.addEventListener('pointerup', (e) => {
    if (Math.hypot(e.clientX - sx, e.clientY - sy) > 12) moved = true;
    const go = active && !moved && !fired && !inner && !!tap;
    cancel();
    if (!go) return;
    swallowClickUntil = Date.now() + 600;
    el.classList.add('tapped');
    setTimeout(() => el.classList.remove('tapped'), 220);
    haptic(8); tap(e);
  });
  el.addEventListener('pointercancel', () => { moved = true; cancel(); });
  el.addEventListener('contextmenu', (e) => e.preventDefault());
  // after a long-press, swallow the click that follows (also on inner buttons)
  el.addEventListener('click', (e) => {
    if (fired) { e.stopPropagation(); e.preventDefault(); fired = false; }
  }, true);
}

// --------------------------------------------------------------- render
// Home (the control page) comes first, in the sidebar and in the pager.
function pagesOf() {
  const ps = (S.layout && S.layout.pages) || [];
  return ps.filter((p) => p.kind === 'control').concat(ps.filter((p) => p.kind !== 'control'));
}
// Older configs call Home "Control Centre"; a name he picked himself is kept.
function pageTitle(p) {
  return p.kind === 'control' && /^control cent(re|er)$/i.test(p.title || '') ? 'Home' : p.title;
}

function render() {
  const pager = $('#pager');
  pager.innerHTML = '';
  const pages = pagesOf();
  pages.forEach((page) => {
    const sec = document.createElement('section');
    sec.className = 'page';
    sec.dataset.page = page.id;
    sec.dataset.kind = page.kind;
    if (page.kind === 'displays') buildDisplays(sec);
    else if (page.kind === 'control') buildDashboard(sec, page);
    else if (page.kind === 'sound') buildSound(sec);
    else {
      const tiles = (page.tiles || []).slice();
      if (page.kind === 'apps') while (tiles.length < 12) tiles.push(null);
      tiles.forEach((tile, i) => sec.appendChild(makeTile(page, tile, i)));
    }
    pager.appendChild(sec);
  });
  buildNav(pages);
  requestAnimationFrame(() => goPage(Math.max(0, Math.min(S.page, pages.length - 1)), false));
  updateLive();
}

// --------------------------------------------------------------- sidebar
const TAB_ICON = {
  media: 'M12 2a10 10 0 1 0 0 20 10 10 0 0 0 0-20Zm-2 14.5v-9l6 4.5-6 4.5Z',
  control: 'M3 13h8V3H3v10Zm0 8h8v-6H3v6Zm10 0h8V11h-8v10Zm0-18v6h8V3h-8Z',
  displays: 'M21 2H3a2 2 0 0 0-2 2v12a2 2 0 0 0 2 2h7v2H8v2h8v-2h-2v-2h7a2 2 0 0 0 2-2V4a2 2 0 0 0-2-2Zm0 14H3V4h18v12Z',
  apps: 'M3 3v8h8V3H3Zm6 6H5V5h4v4Zm-6 4v8h8v-8H3Zm6 6H5v-4h4v4Zm4-16v8h8V3h-8Zm6 6h-4V5h4v4Zm-6 4v8h8v-8h-8Zm6 6h-4v-4h4v4Z',
  sound: 'M4 9v6h3l4 4V5L7 9H4Zm12 3a4 4 0 0 0-2-3.5v7A4 4 0 0 0 16 12Zm-2-8.8v2.1a7 7 0 0 1 0 13.4v2.1a9 9 0 0 0 0-17.6ZM19 6h2v12h-2z',
};
const narrow = () => window.matchMedia('(orientation: portrait), (max-width: 900px)').matches;

function buildNav(pages) {
  const nav = $('#tabs');
  nav.innerHTML = '';
  pages.forEach((page, pi) => {
    nav.appendChild(navItem(page, pi, page.kind === 'control'));
    if (pi === 0) nav.insertAdjacentHTML('beforeend', '<div class="sec">Main</div>');
  });
  const tools = [
    ['SYS HEALTH', 'heart', () => openHealth('perf')],
    ['Processes', 'task', () => openHealth('procs')],
    ['Fan curves', 'fan', () => curveSheet()],
    ['Settings', 'gear', () => settingsSheet(false)],
  ];
  const g = document.createElement('button');
  g.type = 'button';
  g.className = 'ni grp' + (S.prefs.toolsOpen ? '' : ' closed');
  g.innerHTML = `${SVG.tools}<span>Tools</span><svg class="chev" viewBox="0 0 24 24"><path d="M7.41 8.59 12 13.17l4.59-4.58L18 10l-6 6-6-6z"/></svg>`;
  g.addEventListener('click', () => {
    haptic(6);
    if (narrow()) { openMenu(g, '<div><b>Tools</b></div>', tools.map(([label, icon, action]) => ({ label, icon, action }))); return; }
    S.prefs.toolsOpen = !S.prefs.toolsOpen; savePrefs();
    g.classList.toggle('closed', !S.prefs.toolsOpen);
  });
  const sub = document.createElement('div');
  sub.className = 'sub';
  for (const [label, , action] of tools) {
    const b = document.createElement('button');
    b.type = 'button';
    b.textContent = label;
    b.addEventListener('click', () => { haptic(6); action(); });
    sub.appendChild(b);
  }
  nav.append(g, sub);
}

// One sidebar item per page: tap to go there, hold to rename it.
function navItem(page, pi, home) {
  const b = document.createElement('button');
  b.type = 'button';
  b.className = 'ni' + (home ? ' home' : '');
  b.dataset.pi = pi;
  b.setAttribute('role', 'tab');
  const d = TAB_ICON[page.id] || TAB_ICON[page.kind] || TAB_ICON.apps;
  b.innerHTML = (home ? `<span class="av">${SVG.home}</span>` : `<svg viewBox="0 0 24 24"><path d="${d}"/></svg>`) + `<span>${esc(pageTitle(page))}</span>`;
  attachPress(b, {
    tap: () => { haptic(6); goPage(pi); },
    long: () => renameSheet(pageTitle(page), (name) => ({ page: page.id, name })),
    scale: false,
  });
  return b;
}

// ------------------------------------------------------------- app tiles
function makeTile(page, tile, index) {
  const el = document.createElement('div');
  if (!tile) {
    el.className = 'tile empty';
    el.innerHTML = '<span class="plus">+</span><span class="label">Add app</span>';
    attachPress(el, { tap: () => pickApp(page, index) });
    return el;
  }
  el.className = 'tile' + (tile.span === 2 ? ' span2' : '');
  el.dataset.id = tile.id;
  const idle = hasProcess(tile) ? 'Not running' : 'Opens in the browser';
  el.innerHTML = `${iconHTML(tile)}<span class="go">${SVG.chevron}</span>
    <div class="t-meta"><span class="label">${esc(tile.name)}</span><span class="tstat"><i></i><em class="on">Running</em><em class="off">${idle}</em></span></div>`;
  attachPress(el, { tap: () => tapApp(tile), long: () => appMenu(el, page, tile, index) });
  return el;
}

// -------------------------------------------------------------- dashboard
// Home is laid out by what each tile is, not where it sits in the PC's
// config, so older configs still get the full dashboard.
function gaugeSVG() {
  return '<svg viewBox="0 0 100 100"><circle class="track" cx="50" cy="50" r="42"/><circle class="bar" cx="50" cy="50" r="42"/></svg>';
}

// Background art, drawn once: a twisted ribbon of fine lines, and a wave of dots.
const ART = {};
function art(kind) {
  if (ART[kind]) return ART[kind];
  const W = 720, H = 440;
  const c = document.createElement('canvas');
  c.width = W; c.height = H;
  const g = c.getContext('2d');
  if (kind === 'lines' || kind === 'mesh') {
    const n = kind === 'lines' ? 72 : 46;
    g.lineWidth = kind === 'lines' ? 1 : 1.2;
    for (let i = 0; i < n; i++) {
      const k = i / (n - 1);
      g.strokeStyle = `rgba(${175 + 35 * k | 0}, ${135 + 25 * k | 0}, 235, ${(0.04 + 0.16 * Math.sin(Math.PI * k)).toFixed(3)})`;
      g.beginPath();
      for (let x = -20; x <= W + 20; x += 6) {
        const u = x / W;
        const twist = kind === 'lines' ? Math.cos(u * Math.PI * 2.1 + 0.5) : Math.sin(u * Math.PI * 1.3 + 1.2);
        const y = H * 0.52 + Math.sin(u * Math.PI * 1.5 + 0.3) * H * 0.2 + (k - 0.5) * H * 0.55 * twist;
        if (x === -20) g.moveTo(x, y); else g.lineTo(x, y);
      }
      g.stroke();
    }
  } else {
    for (let x = 4; x < W; x += 9) {
      for (let y = 4; y < H; y += 9) {
        const crest = H * (0.58 + 0.24 * Math.sin((x / W) * Math.PI * 1.7 + 0.9));
        const d = (y - crest) / (H * 0.2);
        const a = Math.exp(-d * d) * (0.1 + 0.55 * (x / W));
        if (a < 0.03) continue;
        g.fillStyle = `rgba(${140 + (x / W) * 70 | 0}, 150, 255, ${a.toFixed(3)})`;
        g.beginPath(); g.arc(x, y, 1.4, 0, Math.PI * 2); g.fill();
      }
    }
  }
  ART[kind] = c.toDataURL();
  return ART[kind];
}

function dcard(area, cls, html, tile, artKind) {
  const el = document.createElement('div');
  el.className = `card ${cls}`;
  el.dataset.area = area;
  el.style.gridArea = area;
  el.innerHTML = (artKind ? '<div class="art"></div>' : '') + html;
  if (artKind) el.querySelector('.art').style.backgroundImage = `url(${art(artKind)})`;
  if (tile) el._tile = tile;
  return el;
}

const PREF_ROWS = [
  ['General', [['haptics', 'Haptic feedback'], ['homeOnStart', 'Open Home when GlassDeck starts'], ['animate', 'Moving background']]],
  ['Clock and motion', [['clockTemps', 'Temperatures on the clock'], ['spin', 'Spinning fan icons']]],
];

function buildDashboard(sec, page) {
  sec.classList.add('dash');
  const tiles = (page.tiles || []).filter(Boolean);
  const pick = (test, dflt) => tiles.find(test) || Object.assign({ virtual: true }, dflt);
  const T = {
    wel: pick((t) => t.widget === 'health', { id: 'health', widget: 'health', name: 'SYS HEALTH' }),
    cpu: pick((t) => t.widget === 'gauge' && t.metric === 'cpuTemp', { widget: 'gauge', name: 'Processor' }),
    gpu: pick((t) => t.widget === 'gauge' && t.metric === 'gpuTemp', { widget: 'gauge', name: 'Video Card' }),
    fan: pick((t) => t.widget === 'fanmode' || t.widget === 'fans', { widget: 'fanmode', name: 'Fans' }),
    aio: pick((t) => t.widget === 'aio', { widget: 'aio', name: 'AIO' }),
    rgb: pick((t) => t.widget === 'rgb', { widget: 'rgb', name: 'Lighting' }),
    snd: pick((t) => t.widget === 'playback', { widget: 'playback', name: 'Sound' }),
  };
  T.fan.widget = 'fanmode';
  const nice = (t, old, fresh) => (t.name && t.name !== old ? t.name : fresh);
  const hold = (el, tile) => (tile ? () => widgetMenu(el, tile) : null);
  const add = (el, tap, tile) => { attachPress(el, { tap, long: hold(el, tile), scale: !!tap }); sec.appendChild(el); return el; };
  const health = () => openHealth('perf');

  add(dcard('wel', 'welcome', `<div class="w-top"><small>Welcome back</small><h2 data-pc>${esc(pcLabel())}</h2></div>
    <ul class="checks">${[['temp', 'Temperatures'], ['health', 'Health'], ['cool', 'Cooling'], ['net', 'Network']]
      .map(([k, n]) => `<li data-k="${k}"><i></i><div><b>${n}</b><span>Waiting for the PC</span></div></li>`).join('')}</ul>
    <span class="pill-btn">${esc(T.wel.name || 'SYS HEALTH')}${SVG.chevron}</span>`, T.wel, 'lines'), health, T.wel);

  const stat = (area, title, ring, extra = '') => dcard(area, 'stat', `<div class="c-top"><div class="c-head"><b class="c-title">${esc(title)}</b>
      <span class="c-sub" data-sub>&nbsp;</span><span class="status" data-st><i></i><em>Waiting</em></span></div>
      ${ring ? `<div class="ring">${gaugeSVG()}<div class="rv"><b data-rv>--</b><small>${ring}</small></div></div>` : ''}</div>
    ${extra}<div class="util"><span data-ul>Utilisation</span><b data-uv>--</b></div><div class="ubar"><i data-ub></i></div>
    <span class="c-more">${SVG.chevron}</span>`);
  add(stat('cpu', nice(T.cpu, 'CPU', 'Processor'), 'Celsius'), health, T.cpu);
  add(stat('gpu', nice(T.gpu, 'GPU', 'Video Card'), 'Celsius'), health, T.gpu);
  add(stat('ram', 'RAM', null), health);
  add(stat('sto', 'Storage', null), health);

  const net = dcard('net', 'stat net', `<div class="c-head"><b class="c-title">Network</b><span class="c-sub" data-sub>&nbsp;</span>
      <span class="status" data-st><i></i><em>Waiting</em></span></div>
    <div class="rates"><span>↑ <b data-up>--</b></span><span>↓ <b data-down>--</b></span></div>
    <svg class="spark" viewBox="0 0 300 80" preserveAspectRatio="none" aria-hidden="true">
      <defs><linearGradient id="netFill" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#9d6cf5" stop-opacity=".55"/><stop offset="1" stop-color="#9d6cf5" stop-opacity="0"/></linearGradient></defs>
      <path class="fill" d=""/><path class="line" d=""/></svg>
    <span class="c-more">${SVG.chevron}</span>`);
  add(net, health);

  // Fans: live speeds, the mode buttons, and the curve editor one tap away
  const profiles = (S.layout.controls && S.layout.controls.fanProfiles) || [];
  const fan = dcard('fan', 'ctl w-fanmode', `<div class="c-row"><div class="c-head"><b class="c-title">${esc(T.fan.name)}</b><span class="c-sub" data-sub>&nbsp;</span></div>
      ${profiles.some((p) => p.points) ? `<button class="pill-btn" data-curves type="button">Curves${SVG.chevron}</button>` : ''}</div>
    <div class="fanrow"><div class="hint">Waiting for sensors…</div></div>
    <div class="seg">${profiles.map((p) => `<button data-p="${esc(p.id)}">${esc(p.name)}</button>`).join('')}</div>`, null, 'dots');
  fan.querySelectorAll('.seg button').forEach((b) => attachPress(b, { scale: false, tap: () => {
    fan.querySelectorAll('.seg button').forEach((x) => x.classList.toggle('on', x === b));
    control('fan', b.dataset.p);
  } }));
  const cv = fan.querySelector('[data-curves]');
  if (cv) attachPress(cv, { scale: false, tap: () => curveSheet() });
  add(fan, null, T.fan);

  const modes = (S.layout.controls && S.layout.controls.pumpModes) || [];
  const aio = dcard('aio', 'ctl w-aio', `<div class="c-row"><div class="c-head"><b class="c-title">${esc(T.aio.name)}</b><span class="c-sub" data-sub>&nbsp;</span></div>
      <button class="pill-btn" data-pump type="button">Pump${SVG.chevron}</button></div>
    <div class="aiostats"><span><b class="a-rpm">--</b><em>Pump rpm</em></span><span><b class="a-liq">--</b><em>Coolant</em></span><span><b class="a-pct">--</b><em>Pump speed</em></span></div>
    <div class="seg">${modes.map((m) => `<button data-m="${esc(m.id)}">${esc(m.name)}</button>`).join('')}</div>`, null, 'mesh');
  aio.querySelectorAll('.seg button').forEach((b) => attachPress(b, { scale: false, tap: () => {
    aio.querySelectorAll('.seg button').forEach((x) => x.classList.toggle('on', x === b));
    control('pump', b.dataset.m);
  } }));
  attachPress(aio.querySelector('[data-pump]'), { scale: false, tap: () => openMenu(aio, '<div><b>Which header is the pump?</b></div>', pumpHeaderItems()) });
  if (!modes.length) aio.querySelector('.seg').hidden = true;
  add(aio, null, T.aio);

  const rgb = dcard('rgb', 'ctl', `<div class="c-row"><div class="c-head"><b class="c-title">${esc(T.rgb.name)}</b><span class="c-sub" data-sub></span></div>
      <div class="lh-pills"><button class="pill-btn" data-headers type="button" hidden>Headers${SVG.chevron}</button><button class="pill-btn" data-effects type="button" hidden>Effects${SVG.chevron}</button></div></div>
    <div class="rgbbox">
      <div class="wheel" aria-label="Colour wheel"><i class="thumb"></i></div>
      <div class="rgbside">
        <div class="hexrow"><span class="prev"></span><input class="hexin" type="text" maxlength="7" spellcheck="false" autocomplete="off" autocapitalize="characters" aria-label="Hex colour"></div>
        <div class="rgbkeys"><button class="key setb" type="button">Set</button><button class="key offb" type="button">Off</button></div>
      </div>
    </div>`, null, 'dots');
  buildWheel(rgb);
  attachPress(rgb.querySelector('[data-headers]'), { scale: false, tap: () => lightsSheet() });
  attachPress(rgb.querySelector('[data-effects]'), { scale: false, tap: () => effectsSheet() });
  add(rgb, null, T.rgb);

  const snd = dcard('snd', 'ctl', `<div class="c-head"><b class="c-title">${esc(T.snd.name)}</b><span class="c-sub">Media keys on the PC</span></div>
    <div class="keys">${['prev', 'playpause', 'next', 'voldown', 'mute', 'volup'].map((k) => `<button class="key" data-k="${k}" aria-label="${k}">${SVG[k === 'playpause' ? 'play' : k]}</button>`).join('')}</div>`, null, 'dots');
  snd.querySelectorAll('.key').forEach((b) => attachPress(b, { scale: false, tap: () => control('media', b.dataset.k, true) }));
  add(snd, null, T.snd);

  const set = dcard('set', 'prefs', `<b class="c-title">Tablet settings</b><div class="rows">${PREF_ROWS.map(([title, rows]) => `<div class="sec">${title}</div>
    ${rows.map(([k, n]) => `<label class="row"><span>${n}</span><input type="checkbox" class="tg" data-pref="${k}"></label>`).join('')}`).join('')}</div>
    <button class="all" type="button">All settings${SVG.chevron}</button>`);
  wirePrefs(set);
  set.querySelector('.all').addEventListener('click', () => settingsSheet(false));
  sec.appendChild(set);
}

// ------------------------------------------------------- colour wheel
// Hue goes round the wheel (red at the top, clockwise), saturation goes
// from white in the middle to full colour at the rim. Dragging previews;
// the colour goes to the PC when the finger lifts, or from the hex box.
function hsvToHex(h, s, v) {
  const f = (n) => { const k = (n + h / 60) % 6; return v - v * s * Math.max(0, Math.min(k, 4 - k, 1)); };
  return [f(5), f(3), f(1)].map((x) => Math.round(x * 255).toString(16).padStart(2, '0')).join('').toUpperCase();
}
function hexToHsv(hex) {
  const n = parseInt(hex, 16), r = (n >> 16 & 255) / 255, g = (n >> 8 & 255) / 255, b = (n & 255) / 255;
  const max = Math.max(r, g, b), d = max - Math.min(r, g, b);
  let h = 0;
  if (d) h = max === r ? ((g - b) / d) % 6 : max === g ? (b - r) / d + 2 : (r - g) / d + 4;
  return { h: (h * 60 + 360) % 360, s: max ? d / max : 0, v: max };
}
function cleanHex(v) {
  let x = String(v || '').trim().replace(/^#/, '');
  if (/^[0-9a-f]{3}$/i.test(x)) x = x.split('').map((c) => c + c).join('');
  return /^[0-9a-f]{6}$/i.test(x) ? x.toUpperCase() : null;
}

function showRgb(el, hex) {
  const { h, s } = hexToHsv(hex);
  const a = (h * Math.PI) / 180;
  const th = el.querySelector('.thumb');
  th.style.left = `${50 + 50 * s * Math.sin(a)}%`;
  th.style.top = `${50 - 50 * s * Math.cos(a)}%`;
  th.style.background = `#${hex}`;
  el.querySelector('.prev').style.background = `#${hex}`;
  const inp = el.querySelector('.hexin');
  if (document.activeElement !== inp) inp.value = `#${hex}`;
  el.dataset.hex = hex;
}

// set: what to do with a picked colour, if not colouring everything
function buildWheel(el, set = (hex) => setRgb(el, hex), start = S.state && S.state.rgb) {
  const wheel = el.querySelector('.wheel');
  const inp = el.querySelector('.hexin');
  let dragging = false;
  const pick = (e) => {
    const r = wheel.getBoundingClientRect();
    const dx = e.clientX - (r.left + r.width / 2), dy = e.clientY - (r.top + r.height / 2);
    const h = ((Math.atan2(dx, -dy) * 180) / Math.PI + 360) % 360;
    const s = Math.min(1, Math.hypot(dx, dy) / (r.width / 2));
    showRgb(el, hsvToHex(h, s, 1));
  };
  wheel.addEventListener('pointerdown', (e) => {
    e.stopPropagation(); // not a long-press on the tile
    dragging = true; el.dataset.busy = '1';
    wheel.setPointerCapture(e.pointerId);
    pick(e);
  });
  wheel.addEventListener('pointermove', (e) => { if (dragging) pick(e); });
  const end = () => {
    if (!dragging) return;
    dragging = false; delete el.dataset.busy;
    set(el.dataset.hex);
  };
  wheel.addEventListener('pointerup', end);
  wheel.addEventListener('pointercancel', end);

  const fromBox = () => {
    const hex = cleanHex(inp.value);
    if (!hex) { toast('Type a colour like #FF3B30', true); inp.value = `#${el.dataset.hex || ''}`; return; }
    inp.blur(); showRgb(el, hex); set(hex);
  };
  inp.addEventListener('keydown', (e) => { if (e.key === 'Enter') fromBox(); });
  inp.addEventListener('input', () => { const hex = cleanHex(inp.value); if (hex) { el.querySelector('.prev').style.background = `#${hex}`; } });
  const setb = el.querySelector('.setb'), offb = el.querySelector('.offb');
  if (setb) attachPress(setb, { scale: false, tap: fromBox });
  if (offb) attachPress(offb, { scale: false, tap: () => set('000000') });
  const st = start || '64D2FF';
  showRgb(el, cleanHex(st) || '64D2FF');
}

function setRgb(el, hex) {
  if (!hex) return;
  haptic(10);
  control('rgb', hex, true);
}

const PAGE_GAP = 14; // matches .pager's gap in app.css
function goPage(i, smooth = true) {
  const pager = $('#pager');
  if (i < 0 || !pager.children[i]) return;
  pager.scrollTo({ left: i * (pager.clientWidth + PAGE_GAP), behavior: smooth ? 'smooth' : 'auto' });
  setPage(i);
}

function setPage(i) {
  S.page = i;
  store.set('page', i);
  document.querySelectorAll('#tabs .ni[data-pi]').forEach((d) => {
    const on = +d.dataset.pi === i;
    d.classList.toggle('on', on);
    d.setAttribute('aria-selected', on ? 'true' : 'false');
  });
  const p = pagesOf()[i];
  $('#pageTitle').textContent = p ? pageTitle(p) : 'GlassDeck';
  $('#refreshBtn').hidden = !(p && p.kind === 'control');
  if (p && p.kind === 'displays') refreshWindows();
}

// The button beside the Home title: fetch everything again (and reconnect if needed).
async function refreshAll() {
  const b = $('#refreshBtn');
  if (b.classList.contains('busy')) return;
  b.classList.add('busy');
  haptic(8);
  const started = Date.now();
  try {
    if (!S.online) { S.fails = 0; S.verified = false; HUNT.at = 0; } // check it's our PC, and look for it if it moved
    await refreshState();
    if (S.online) {
      const [layout, health] = await Promise.all([api('/layout', { timeout: 8000 }).catch(() => null), api('/health', { timeout: 8000 }).catch(() => null)]);
      if (layout) { S.layout = layout; store.set('layout', layout); render(); }
      if (health) noteHealth(health);
      updateLive();
    } else toast(`Can't reach ${pcLabel()}`, true);
  } finally {
    setTimeout(() => b.classList.remove('busy'), Math.max(0, 500 - (Date.now() - started)));
  }
}

function pcLabel() { return S.prefs.pcLabel || S.pcName || 'PC'; }

// ----------------------------------------------------------- live data
function gaugeColor(frac) {
  // white while relaxed, amber when busy, red when it's working hard
  const f = Math.max(0, Math.min(1, frac));
  return f < 0.8 ? '#ececee' : f < 0.92 ? '#f5a524' : '#ef4444';
}

const fmtMbps = (m) => (m == null ? '--' : m >= 100 ? `${Math.round(m)} Mb/s` : m >= 1 ? `${m.toFixed(1)} Mb/s` : `${Math.round(m * 1000)} kb/s`);
const fmtUp = (h) => (h == null ? '' : h < 48 ? `${Math.round(h)} h` : `${Math.round(h / 24)} days`);
const pct = (f) => `${Math.round(f * 100)}%`;
// "AMD Ryzen 7 7800X3D 8-Core Processor" -> "AMD Ryzen 7 7800X3D"
const chip = (n) => String(n || '').replace(/\((R|TM)\)/gi, '').replace(/\s+\d+-Core Processor/i, '').replace(/\s+CPU\s+@.*$/i, '').replace(/\s+/g, ' ').trim();

function tempLevel(c) { return c == null ? 'idle' : c >= 85 ? 'bad' : c >= 72 ? 'warn' : 'ok'; }
const worst = (...ls) => (ls.includes('bad') ? 'bad' : ls.includes('warn') ? 'warn' : ls.includes('ok') ? 'ok' : 'idle');

function setStatus(el, level, text) {
  const s = el.querySelector('[data-st]');
  if (!s) return;
  s.className = 'status lv-' + level;
  s.querySelector('em').textContent = text;
}
function setSub(el, text) { const s = el.querySelector('[data-sub]'); if (s) s.textContent = text || ' '; }

// the bar under a card; colour only where "full" means trouble (RAM, disks)
function setUtil(el, frac, label, warnFull = false) {
  const has = frac != null && !Number.isNaN(frac);
  const f = has ? Math.max(0, Math.min(1, frac)) : 0;
  el.querySelector('[data-uv]').textContent = has ? pct(f) : '--';
  const bar = el.querySelector('[data-ub]');
  bar.style.width = `${(f * 100).toFixed(1)}%`;
  bar.parentElement.className = 'ubar' + (warnFull && f >= 0.92 ? ' bad' : warnFull && f >= 0.8 ? ' warn' : '');
  if (label) el.querySelector('[data-ul]').textContent = label;
}

function setRing(el, value, min, max) {
  const bar = el.querySelector('.ring .bar');
  const track = el.querySelector('.ring .track');
  const C = 2 * Math.PI * 42, arc = C * 0.75;
  track.style.strokeDasharray = `${arc} ${C}`;
  const v = el.querySelector('[data-rv]');
  if (value == null) { v.textContent = '--'; bar.style.strokeDasharray = `0 ${C}`; return; }
  const frac = (value - min) / (max - min);
  bar.style.strokeDasharray = `${Math.max(0.001, Math.min(1, frac)) * arc} ${C}`;
  const lv = tempLevel(value);
  el.style.setProperty('--g', lv === 'bad' ? 'var(--red)' : lv === 'warn' ? 'var(--amber)' : 'var(--blue)');
  v.textContent = `${Math.round(value)}°`;
}

function updateLive() {
  if (!S.layout) return;
  const st = S.state || {};
  const sens = st.sensors || {};
  const running = new Set(st.running || []);
  document.querySelectorAll('.tile[data-id]').forEach((el) => el.classList.toggle('running', running.has(el.dataset.id)));
  if (document.querySelector('.page.dash')) updateDash(st, sens);
}

function dash(area) { return document.querySelector(`.page.dash [data-area="${area}"]`); }

function updateDash(st, sens) {
  const on = S.online;
  const h = (on && S.health) || null;
  const T = (on && sens.ok) ? sens : {};
  const LV = { ok: 'Optimal', warn: 'Warm', bad: 'Hot', idle: on ? 'No sensor' : 'Offline' };

  const cpu = dash('cpu');
  if (cpu) {
    const t = cpu._tile || {};
    setRing(cpu, T.cpuTemp, t.min || 30, t.max || 95);
    setStatus(cpu, tempLevel(T.cpuTemp), LV[tempLevel(T.cpuTemp)]);
    setSub(cpu, h && h.cpu && chip(h.cpu.name));
    const load = on ? (sens.cpuLoad != null ? sens.cpuLoad : h && h.perf && h.perf.cpuUtil) : null;
    setUtil(cpu, load == null ? null : load / 100);
  }
  const gpu = dash('gpu');
  if (gpu) {
    const t = gpu._tile || {};
    setRing(gpu, T.gpuTemp, t.min || 30, t.max || 90);
    setStatus(gpu, tempLevel(T.gpuTemp), LV[tempLevel(T.gpuTemp)]);
    setSub(gpu, h && h.gpu && chip(h.gpu.name).replace(/^NVIDIA\s+/i, ''));
    setUtil(gpu, T.gpuLoad == null ? null : T.gpuLoad / 100);
  }

  const ram = dash('ram');
  if (ram) {
    const r = (h && h.ram) || {};
    const f = r.totalGB ? r.usedGB / r.totalGB : (on && sens.ram != null ? sens.ram / 100 : null);
    setSub(ram, r.totalGB ? `${r.usedGB} of ${r.totalGB} GB` : '');
    setStatus(ram, f == null ? 'idle' : f >= 0.92 ? 'bad' : f >= 0.8 ? 'warn' : 'ok', f == null ? LV.idle : f >= 0.92 ? 'Nearly full' : f >= 0.8 ? 'Busy' : 'Optimal');
    setUtil(ram, f, null, true);
  }

  const sto = dash('sto');
  if (sto) {
    const vols = ((h && h.volumes) || []).filter((v) => v.sizeGB);
    const main = vols.find((v) => /^c/i.test(v.drive)) || vols[0];
    const tight = (v) => v.freeGB / v.sizeGB < 0.1 || v.freeGB < 25;
    const bad = vols.filter(tight);
    if (main) {
      setSub(sto, `${main.drive} ${main.freeGB} GB free`);
      setStatus(sto, bad.length ? (bad.includes(main) ? 'bad' : 'warn') : 'ok', bad.length ? `${bad[0].drive} nearly full` : 'Optimal');
      setUtil(sto, 1 - main.freeGB / main.sizeGB, `${main.drive} used`, true);
    } else {
      setSub(sto, ''); setStatus(sto, 'idle', on ? 'Checking…' : 'Offline'); setUtil(sto, null);
    }
  }

  const net = dash('net');
  if (net) {
    const w = (h && h.wifi) || {};
    setSub(net, [w.name, w.link].filter(Boolean).join(' · '));
    setStatus(net, !h ? 'idle' : h.pingMs != null ? 'ok' : 'warn', !h ? (on ? 'Checking…' : 'Offline') : h.pingMs != null ? 'Connected' : 'No internet');
    net.querySelector('[data-up]').textContent = fmtMbps(h && h.net && h.net.upMbps);
    net.querySelector('[data-down]').textContent = fmtMbps(h && h.net && h.net.downMbps);
    drawSpark(net.querySelector('.spark'), S.netHist);
  }

  const wel = dash('wel');
  if (wel) {
    const put = (k, level, text) => {
      const li = wel.querySelector(`[data-k="${k}"]`);
      li.className = 'lv-' + level;
      li.querySelector('span').textContent = text;
    };
    if (!on) {
      const why = S.host ? `${pcLabel()} is offline` : 'Not connected yet';
      ['temp', 'health', 'cool', 'net'].forEach((k) => put(k, 'idle', why));
    } else {
      const tl = worst(tempLevel(T.cpuTemp), tempLevel(T.gpuTemp));
      put('temp', tl, T.cpuTemp == null ? (sens.error || 'No temperature sensors') : `CPU ${Math.round(T.cpuTemp)}° · GPU ${T.gpuTemp != null ? Math.round(T.gpuTemp) + '°' : '--'}`);
      const warns = (h && h.warnings) || [];
      put('health', !h ? 'idle' : warns.length ? 'bad' : 'ok', !h ? 'Checking…' : warns.length ? (warns.length === 1 ? warns[0] : `${warns.length} things need a look`) : 'All good');
      const cool = st.cooling || {};
      const fp = ((S.layout.controls && S.layout.controls.fanProfiles) || []).find((p) => p.id === (cool.fanMode || st.fanProfile));
      const pm = ((S.layout.controls && S.layout.controls.pumpModes) || []).find((p) => p.id === cool.pumpMode);
      put('cool', cool.error ? 'warn' : cool.ok ? 'ok' : 'idle',
        cool.error ? 'Fan control is not responding' : cool.ok ? `Fans ${fp ? fp.name : 'auto'}${pm ? ` · pump ${pm.name}` : ''}` : 'No fan sensors');
      put('net', !h ? 'idle' : h.pingMs == null ? 'warn' : h.pingMs < 80 ? 'ok' : 'warn',
        !h ? 'Checking…' : `${h.pingMs != null ? `Ping ${h.pingMs} ms` : 'No internet'}${h.uptimeH != null ? ` · up ${fmtUp(h.uptimeH)}` : ''}`);
    }
  }

  const fan = dash('fan');
  if (fan) updateFanTile(fan, st, sens);
  const aio = dash('aio');
  if (aio) updateAioTile(aio, st.cooling);
  const rgb = dash('rgb');
  if (rgb) updateLightsCard(rgb, st);
  if (rgb && st.rgb && !rgb.dataset.busy && document.activeElement !== rgb.querySelector('.hexin')) {
    const hex = cleanHex(st.rgb);
    if (hex && hex !== '000000' && hex !== rgb.dataset.hex) showRgb(rgb, hex);
  }
}

// the purple download trace on the Network card
function drawSpark(svg, data) {
  const W = 300, H = 80;
  const line = svg.querySelector('.line'), fill = svg.querySelector('.fill');
  if (data.length < 2) { line.setAttribute('d', `M0,${H - 2} L${W},${H - 2}`); fill.setAttribute('d', ''); return; }
  const max = Math.max(1, ...data) * 1.15;
  const d = 'M' + data.map((v, i) => `${((i / (data.length - 1)) * W).toFixed(1)},${(H - 2 - (v / max) * (H - 6)).toFixed(1)}`).join(' L');
  line.setAttribute('d', d);
  fill.setAttribute('d', `${d} L${W},${H} L0,${H} Z`);
}

// Older PC versions send a one-item list (one drive, one disk) as a lone object.
function asList(x) { return Array.isArray(x) ? x : x ? [x] : []; }

function noteHealth(h) {
  if (h) {
    ['disks', 'volumes', 'fans', 'warnings'].forEach((k) => { h[k] = asList(h[k]); });
    if (h.perf) h.perf.disks = asList(h.perf.disks);
  }
  S.health = h;
  S.netHist.push((h && h.net && h.net.downMbps) || 0);
  if (S.netHist.length > 48) S.netHist.shift();
}

// Fans card: the mode buttons plus each fan's speed (not the pump's)
function updateFanTile(el, st, sens) {
  const cool = st.cooling || {};
  const mode = cool.fanMode || st.fanProfile;
  if (mode) el.querySelectorAll('.seg button').forEach((b) => b.classList.toggle('on', b.dataset.p === mode));
  const heads = (cool.headers || []).filter((h) => !h.pump && h.rpm > 0);
  const list = heads.length ? heads.map((h) => ({ name: h.name, rpm: h.rpm })) : (sens.fans || []);
  const row = el.querySelector('.fanrow');
  row.innerHTML = !S.online ? '<div class="hint">Offline</div>' : !sens.ok ? `<div class="hint">${esc(sens.error || 'Waiting for sensors…')}</div>`
    : !list.length ? '<div class="hint">No fans found</div>'
      : list.slice(0, 4).map((f) => `<div class="fan" style="--spin:${f.rpm ? Math.max(0.18, 500 / f.rpm).toFixed(2) + 's' : '0s'}">${SVG.fan}
        <div><div class="r">${f.rpm}</div><div class="n">${esc(shortFan(f.name))}</div></div></div>`).join('');
  const prof = ((S.layout.controls && S.layout.controls.fanProfiles) || []).find((p) => p.id === mode);
  const src = { cpu: 'CPU', gpu: 'GPU', max: 'the hotter of CPU and GPU' };
  setSub(el, cool.error ? 'Not responding' : mode === 'auto' || !prof ? `${cool.autoName || 'BIOS'} curves` : `Follows ${src[prof.source] || src.max}`);
}

// "System Fan #1" -> "SYS 1", "CPU Optional Fan" -> "CPU OPT"
function shortFan(n) {
  return String(n || '').replace(/system/i, 'SYS').replace(/optional/i, 'OPT').replace(/\s*fan\b/i, '').replace(/#\s*/, ' ').replace(/\s+/g, ' ').trim().replace(/^(\d+)$/, 'Fan $1') || n;
}

function updateAioTile(el, cool) {
  cool = cool || {};
  el.querySelectorAll('.seg button').forEach((b) => b.classList.toggle('on', b.dataset.m === cool.pumpMode));
  const p = S.online ? cool.pump : null;
  el.querySelector('.a-rpm').textContent = p && p.rpm != null ? p.rpm : '--';
  el.querySelector('.a-pct').textContent = p && p.pct != null ? `${Math.round(p.pct)}%` : '--';
  el.querySelector('.a-liq').textContent = S.online && cool.liquidTemp != null ? `${cool.liquidTemp.toFixed(1)}°` : '--';
  setSub(el, !S.online ? 'Offline' : !cool.ok ? 'No sensors' : p ? `${p.name}${cool.pumpChosen ? '' : ' · guessed'}` : 'Tap Pump to pick its header');
  el.classList.toggle('nopump', !p);
}

// ------------------------------------------------------------ fan curves
// A graph like GIGABYTE Control Center's Smart Fan: drag five points.
const CURVE_T = [20, 100], CURVE_P = [20, 100], HOT = 85;
function curveAt(points, t) {
  if (t <= points[0][0]) return points[0][1];
  for (let i = 1; i < points.length; i++) {
    if (t <= points[i][0]) { const [a, b] = [points[i - 1], points[i]]; return a[1] + (b[1] - a[1]) * (t - a[0]) / (b[0] - a[0]); }
  }
  return points[points.length - 1][1];
}
function fivePoints(points) {
  if (points && points.length === 5) return points.map((p) => [Math.round(p[0]), Math.round(p[1])]);
  return [30, 45, 60, 75, 90].map((t) => [t, Math.round(Math.max(CURVE_P[0], curveAt(points, t)))]);
}

function curveSheet(startId) {
  if (!S.layout) { toast('Connect to the PC first', true); return; }
  const profs = ((S.layout.controls && S.layout.controls.fanProfiles) || []).filter((p) => p.points);
  if (!profs.length) { toast('No fan modes to edit', true); return; }
  const cool = (S.state && S.state.cooling) || {};
  const W = 640, H = 300, L = 44, R = 16, T = 14, B = 34;
  const x = (t) => L + (t - CURVE_T[0]) / (CURVE_T[1] - CURVE_T[0]) * (W - L - R);
  const y = (p) => T + (1 - (p - 0) / 100) * (H - T - B);
  let cur, pts, src, drag = -1;
  const sh = openSheet(`<h2>Fan curves</h2>
    <p class="sub">Drag the points to match a curve from GIGABYTE Control Center's Smart Fan. Drives every case fan; ${esc(cool.autoName || 'GIGABYTE')} mode keeps the board's own curves.</p>
    <div class="seg ctabs">${profs.map((p) => `<button data-id="${esc(p.id)}">${esc(p.name)}</button>`).join('')}</div>
    <svg class="curve" viewBox="0 0 ${W} ${H}" data-svg></svg>
    <div class="row curve-opts">
      <input type="text" maxlength="20" data-name aria-label="Name">
      <div class="seg csrc" aria-label="Follows">${[['cpu', 'CPU'], ['gpu', 'GPU'], ['max', 'Hottest']].map(([v, n]) => `<button data-src="${v}">${n}</button>`).join('')}</div>
      <button class="btn ghost" data-reset>Reset</button><button class="btn" data-save>Save</button>
    </div>`, { wide: true });
  const svg = sh.querySelector('[data-svg]');
  sh.querySelectorAll('[data-close]').forEach((b) => b.addEventListener('click', closeSheet));

  const draw = () => {
    const sens = (S.state && S.state.sensors) || {};
    const now = src === 'cpu' ? sens.cpuTemp : src === 'gpu' ? sens.gpuTemp : Math.max(sens.cpuTemp || 0, sens.gpuTemp || 0) || null;
    let g = '';
    for (let t = 20; t <= 100; t += 10) g += `<line class="grid" x1="${x(t)}" x2="${x(t)}" y1="${T}" y2="${H - B}"/><text class="ax" x="${x(t)}" y="${H - 10}">${t}°</text>`;
    for (let p = 0; p <= 100; p += 20) g += `<line class="grid" x1="${L}" x2="${W - R}" y1="${y(p)}" y2="${y(p)}"/><text class="ax ay" x="${L - 8}" y="${y(p) + 4}">${p}%</text>`;
    g += `<rect class="hot" x="${x(HOT)}" y="${T}" width="${W - R - x(HOT)}" height="${H - T - B}"/><text class="hotl" x="${(x(HOT) + W - R) / 2}" y="${(T + H - B) / 2}">always</text><text class="hotl" x="${(x(HOT) + W - R) / 2}" y="${(T + H - B) / 2 + 14}">100%</text>`;
    g += `<rect class="floor" x="${L}" y="${y(20)}" width="${W - L - R}" height="${H - B - y(20)}"/>`;
    if (now) g += `<line class="now" x1="${x(Math.min(100, Math.max(20, now)))}" x2="${x(Math.min(100, Math.max(20, now)))}" y1="${T}" y2="${H - B}"/><text class="nowl" x="${x(Math.min(96, Math.max(24, now)))}" y="${H - B - 8}">${Math.round(now)}° now</text>`;
    const line = [[CURVE_T[0], pts[0][1]], ...pts, [CURVE_T[1], pts[4][1]]].map(([t, p]) => `${x(t)},${y(p)}`).join(' ');
    g += `<polygon class="area" points="${x(CURVE_T[0])},${y(0)} ${line} ${x(CURVE_T[1])},${y(0)}"/><polyline class="line" points="${line}"/>`;
    pts.forEach(([t, p], i) => {
      g += `<g class="pt${i === drag ? ' on' : ''}" data-i="${i}"><circle class="hit" cx="${x(t)}" cy="${y(p)}" r="22"/><circle cx="${x(t)}" cy="${y(p)}" r="8"/>
        <text x="${x(t)}" y="${y(p) - 16 < T + 8 ? y(p) + 26 : y(p) - 16}">${t}° · ${p}%</text></g>`;
    });
    svg.innerHTML = g;
  };
  const load = (p) => {
    cur = p; pts = fivePoints(p.points); src = p.source || 'max';
    sh.querySelectorAll('.ctabs button').forEach((b) => b.classList.toggle('on', b.dataset.id === p.id));
    sh.querySelectorAll('.csrc button').forEach((b) => b.classList.toggle('on', b.dataset.src === src));
    sh.querySelector('[data-name]').value = p.name;
    sh.querySelector('[data-reset]').hidden = !p.edited;
    draw();
  };
  sh.querySelectorAll('.ctabs button').forEach((b) => b.addEventListener('click', () => load(profs.find((p) => p.id === b.dataset.id))));
  sh.querySelectorAll('.csrc button').forEach((b) => b.addEventListener('click', () => {
    src = b.dataset.src; sh.querySelectorAll('.csrc button').forEach((o) => o.classList.toggle('on', o === b)); draw();
  }));

  const toSvg = (e) => {
    const pt = svg.createSVGPoint(); pt.x = e.clientX; pt.y = e.clientY;
    return pt.matrixTransform(svg.getScreenCTM().inverse());
  };
  svg.addEventListener('pointerdown', (e) => {
    const g = e.target.closest('.pt');
    if (!g) return;
    e.preventDefault(); e.stopPropagation();
    drag = +g.dataset.i; svg.setPointerCapture(e.pointerId); haptic(6); draw();
  });
  svg.addEventListener('pointermove', (e) => {
    if (drag < 0) return;
    const q = toSvg(e);
    const lo = drag ? pts[drag - 1][0] + 1 : CURVE_T[0], hi = drag < 4 ? pts[drag + 1][0] - 1 : CURVE_T[1];
    const t = Math.round(Math.min(hi, Math.max(lo, CURVE_T[0] + (q.x - L) / (W - L - R) * (CURVE_T[1] - CURVE_T[0]))));
    const p = Math.round(Math.min(CURVE_P[1], Math.max(CURVE_P[0], (1 - (q.y - T) / (H - T - B)) * 100)));
    if (t !== pts[drag][0] || p !== pts[drag][1]) { pts[drag] = [t, p]; draw(); }
  });
  const end = () => { if (drag >= 0) { drag = -1; draw(); } };
  svg.addEventListener('pointerup', end);
  svg.addEventListener('pointercancel', end);

  const send = async (body) => {
    try {
      const r = await api('/control', { method: 'POST', body: { type: 'fancurve', value: JSON.stringify(body) } });
      S.layout = await api('/layout'); store.set('layout', S.layout);
      closeSheet(); render(); if (r.message) toast(r.message);
    } catch (e) { toast(e.message, true); }
  };
  sh.querySelector('[data-save]').addEventListener('click', () => send({ id: cur.id, name: sh.querySelector('[data-name]').value.trim(), source: src, points: pts }));
  sh.querySelector('[data-reset]').addEventListener('click', () => send({ id: cur.id, reset: true }));
  load(profs.find((p) => p.id === startId) || profs.find((p) => p.id === cool.fanMode) || profs[0]);
}

// Long-press on the AIO tile: say which fan header the pump is on.
function pumpHeaderItems() {
  const cool = (S.state && S.state.cooling) || {};
  const heads = cool.headers || [];
  if (!heads.length) return [{ label: 'No fan headers found', disabled: true, action: () => {} }];
  return [
    { label: `Automatic${cool.pumpChosen ? '' : ' ✓'}`, action: () => control('pumpheader', '') },
    '-',
    ...heads.map((h) => ({
      label: `${h.name}${h.rpm ? ` · ${h.rpm} rpm` : ''}${cool.pumpChosen && h.pump ? ' ✓' : ''}`,
      action: () => control('pumpheader', h.id),
    })),
  ];
}

// --------------------------------------------------------------- actions
function hasProcess(t) {
  if (S.layout && S.layout.closable) return S.layout.closable.includes(t.id);
  return (t.process && t.process.length > 0) || /\.exe$/i.test(t.appId || '');
}
function onTablet(t) {
  try { return !!(N && N.isInstalled && t.android && N.isInstalled(t.android)); } catch (e) { return false; }
}

function tapApp(tile) {
  if (S.prefs.tablet[tile.id] && onTablet(tile)) return openOnTablet(tile);
  tileAction(tile, 'open');
}

function openOnTablet(tile) {
  if (N && N.launchApp && N.launchApp(tile.android)) return;
  toast(`${tile.name} isn't installed on this tablet.`, true);
}

async function tileAction(tile, action, extra = {}) {
  const verbs = { open: 'Opening', restart: 'Restarting', close: 'Closing', kill: 'Force quitting', move: 'Moving', uninstall: 'Starting uninstaller for' };
  const where = extra.monitor ? ` on display ${extra.monitor}` : '';
  toast(`${verbs[action] || 'Working on'} ${tile.name}${action === 'open' ? where : ''}…`);
  try {
    const r = await api('/action', { method: 'POST', body: Object.assign({ id: tile.id, action }, extra), timeout: action === 'restart' || extra.monitor ? 20000 : 8000 });
    if (r.message && action !== 'open') toast(r.message);
    setTimeout(refreshState, 1500);
  } catch (e) { toast(e.message, true); }
}

async function control(type, value, quiet = false) {
  try {
    const r = await api('/control', { method: 'POST', body: { type, value } });
    if (r.message && !quiet) toast(r.message);
    setTimeout(refreshState, 800);
  } catch (e) { toast(e.message, true); }
}

async function power(what) {
  const ask = { restart: ['Restart the PC?', 'It restarts in 10 seconds. Unsaved work may be lost.', 'Restart'],
    shutdown: ['Shut down the PC?', 'It shuts down in 10 seconds. Unsaved work may be lost.', 'Shut down'],
    sleep: null, lock: null, cancel: null }[what];
  if (ask && !(await confirmSheet(ask[0], ask[1], ask[2], true))) return;
  await control('power', what);
  if (what === 'restart' || what === 'shutdown') {
    toast(`${what === 'restart' ? 'Restarting' : 'Shutting down'} in 10 s. Hold Power to cancel.`);
  }
}

// ------------------------------------------------------------------ menu
function closeMenu() {
  $('#menu').hidden = true;
  if ($('#sheet').hidden) $('#scrim').hidden = true;
  document.querySelectorAll('.tile.lifted').forEach((t) => t.classList.remove('lifted'));
}

function openMenu(anchor, head, items) {
  const menu = $('#menu');
  const scrim = $('#scrim');
  const draw = (list, title, back) => {
    menu.innerHTML = '';
    if (head && !title) {
      const h = document.createElement('div');
      h.className = 'm-head';
      h.innerHTML = head;
      menu.appendChild(h);
    }
    if (title) {
      const b = document.createElement('button');
      b.className = 'item back';
      b.innerHTML = `<span>‹ Back</span>`;
      b.addEventListener('click', () => draw(back, null, null));
      menu.appendChild(b);
      const t = document.createElement('div');
      t.className = 'sub-title';
      t.textContent = title;
      menu.appendChild(t);
    }
    for (const it of list) {
      if (!it) continue;
      if (it === '-') { const s = document.createElement('div'); s.className = 'sep'; menu.appendChild(s); continue; }
      const b = document.createElement('button');
      b.className = 'item' + (it.danger ? ' danger' : '');
      b.disabled = !!it.disabled;
      b.innerHTML = `<span>${esc(it.label)}</span>${it.sub ? SVG.chevron : (it.icon ? SVG[it.icon] : '')}`;
      b.addEventListener('click', () => {
        haptic(8);
        if (it.sub) { draw(it.sub(), it.label, list); return; }
        closeMenu();
        it.action();
      });
      menu.appendChild(b);
    }
  };
  draw(items);
  scrim.hidden = false;
  menu.hidden = false;
  anchor.classList.add('lifted');

  // place beside the tile, kept on screen
  const r = anchor.getBoundingClientRect();
  const mw = menu.offsetWidth, mh = menu.offsetHeight;
  const vw = window.innerWidth, vh = window.innerHeight;
  let x = r.right + 14, ox = '0%';
  if (x + mw > vw - 12) { x = r.left - mw - 14; ox = '100%'; }
  if (x < 12) { x = Math.max(12, Math.min(vw - mw - 12, r.left + r.width / 2 - mw / 2)); ox = '50%'; }
  const y = Math.max(12, Math.min(vh - mh - 12, r.top));
  menu.style.left = `${x}px`;
  menu.style.top = `${y}px`;
  menu.style.setProperty('--ox', ox);
  menu.style.setProperty('--oy', `${Math.max(0, r.top - y + 30)}px`);
}

function monLabel(m) {
  return `${m.name} · ${m.portrait ? 'portrait' : 'landscape'}${m.primary ? ' · main' : ''}`;
}

function monitorItems(tile, action) {
  const mons = (S.layout && S.layout.monitors) || [];
  return mons.map((m) => ({
    label: monLabel(m),
    icon: 'monitor',
    action: () => tileAction(tile, action, { monitor: m.index }),
  }));
}

function appMenu(el, page, tile, index) {
  const running = S.state && (S.state.running || []).includes(tile.id);
  const proc = hasProcess(tile);
  const tab = onTablet(tile);
  const multi = ((S.layout && S.layout.monitors) || []).length > 1;
  const editable = page.kind === 'apps';
  const status = !proc ? 'Opens in the browser on the PC' : running ? 'Running on the PC' : 'Not running';
  const head = `${iconHTML(tile)}<div><b>${esc(tile.name)}</b><span>${status}${tab ? ' · on this tablet too' : ''}</span></div>`;

  openMenu(el, head, [
    { label: 'Open on PC', icon: 'open', action: () => tileAction(tile, 'open') },
    tab ? { label: 'Open on this tablet', icon: 'tablet', action: () => openOnTablet(tile) } : null,
    multi ? { label: 'Open on display', sub: () => monitorItems(tile, 'open') } : null,
    multi && running ? { label: 'Move to display', sub: () => monitorItems(tile, 'move') } : null,
    '-',
    { label: 'Restart', icon: 'restart', disabled: !proc, action: () => tileAction(tile, 'restart') },
    { label: 'Close', icon: 'close', disabled: !proc || !running, action: () => tileAction(tile, 'close') },
    { label: 'Force quit', icon: 'kill', disabled: !proc || !running, action: () => tileAction(tile, 'kill') },
    '-',
    tab ? {
      label: `Tap opens on: ${S.prefs.tablet[tile.id] ? 'tablet' : 'PC'}`, icon: 'swap',
      action: () => {
        S.prefs.tablet[tile.id] = !S.prefs.tablet[tile.id]; savePrefs();
        toast(`Tapping ${tile.name} now opens it on the ${S.prefs.tablet[tile.id] ? 'tablet' : 'PC'}`);
      },
    } : null,
    { label: 'Rename', icon: 'rename', action: () => renameSheet(tile.name, (name) => ({ id: tile.id, name })) },
    editable ? { label: 'Change app', icon: 'swap', action: () => pickApp(page, index) } : null,
    editable ? { label: 'Remove from page', icon: 'remove', action: () => setTile(page, index, null) } : null,
    '-',
    { label: 'Uninstall from PC…', icon: 'trash', danger: true, action: () => uninstall(tile) },
  ]);
}

function widgetMenu(el, tile) {
  const items = tile.virtual ? [] : [{ label: 'Rename', icon: 'rename', action: () => renameSheet(tile.name, (name) => ({ id: tile.id, name })) }];
  if (tile.widget === 'health') items.unshift({ label: 'Open SYS HEALTH', icon: 'open', action: () => openHealth('perf') }, { label: 'Processes', icon: 'task', action: () => openHealth('procs') });
  if (tile.widget === 'fanmode') items.unshift({ label: 'Edit fan curves…', icon: 'fan', action: () => curveSheet() });
  if (tile.widget === 'aio') items.unshift({ label: 'Which header is the pump?', sub: pumpHeaderItems });
  if (tile.widget === 'power') items.unshift(...powerItems());
  if (!items.length) return;
  openMenu(el, `<div><b>${esc(tile.name)}</b></div>`, items);
}

function powerItems() {
  return [
    { label: 'Lock', icon: 'lock', action: () => power('lock') },
    { label: 'Sleep', icon: 'sleep', action: () => power('sleep') },
    { label: 'Restart PC…', icon: 'restart', action: () => power('restart') },
    { label: 'Shut down…', icon: 'power', danger: true, action: () => power('shutdown') },
    '-',
    { label: 'Cancel restart / shut down', icon: 'close', action: () => power('cancel') },
  ];
}

async function uninstall(tile) {
  const ok = await confirmSheet(`Uninstall ${tile.name}?`,
    `This opens ${tile.name}'s uninstaller on the PC. You finish it there.`, 'Open uninstaller', true);
  if (ok) tileAction(tile, 'uninstall');
}

// ---------------------------------------------------------------- sheets
let sheetClose = null;
function openSheet(html, { wide = false, dismiss = true, onClose = null } = {}) {
  const sheet = $('#sheet');
  sheet.className = 'sheet glass' + (wide ? ' wide' : '');
  sheet.innerHTML = (dismiss ? `<button class="round glass close" data-close aria-label="Close">${SVG.close}</button>` : '') + html;
  sheet.hidden = false;
  $('#scrim').hidden = false;
  sheet.dataset.dismiss = dismiss ? '1' : '';
  sheetClose = onClose;
  sheet.querySelectorAll('[data-close]').forEach((b) => b.addEventListener('click', closeSheet));
  return sheet;
}

function closeSheet() {
  const sheet = $('#sheet');
  if (sheet.hidden) return;
  sheet.hidden = true;
  sheet.innerHTML = '';
  if ($('#menu').hidden) $('#scrim').hidden = true;
  const f = sheetClose; sheetClose = null;
  if (f) f();
}

function confirmSheet(title, text, okLabel, danger = false) {
  return new Promise((resolve) => {
    let done = false;
    const finish = (v) => { if (done) return; done = true; resolve(v); };
    const s = openSheet(`<h2>${esc(title)}</h2><p class="sub">${esc(text)}</p>
      <div class="row"><button class="btn ${danger ? 'danger' : ''}" data-ok>${esc(okLabel)}</button>
      <button class="btn ghost" data-no>Cancel</button></div>`, { onClose: () => finish(false) });
    s.querySelector('[data-ok]').addEventListener('click', () => { finish(true); closeSheet(); });
    s.querySelector('[data-no]').addEventListener('click', () => closeSheet());
  });
}

function renameSheet(current, bodyFor) {
  const s = openSheet(`<h2>Rename</h2><p class="sub">Shown under the button on the tablet.</p>
    <input type="text" maxlength="32" value="${esc(current)}" data-name>
    <div class="row"><button class="btn" data-save>Save</button><button class="btn ghost" data-close>Cancel</button></div>`);
  s.querySelectorAll('[data-close]').forEach((b) => b.addEventListener('click', closeSheet));
  const input = s.querySelector('[data-name]');
  setTimeout(() => { input.focus(); input.select(); }, 250);
  const save = async () => {
    const name = input.value.trim();
    if (!name) return;
    try {
      S.layout = Object.assign(S.layout, await api('/rename', { method: 'POST', body: bodyFor(name) }));
      store.set('layout', S.layout);
      closeSheet(); render(); toast('Renamed');
    } catch (e) { toast(e.message, true); }
  };
  s.querySelector('[data-save]').addEventListener('click', save);
  input.addEventListener('keydown', (e) => { if (e.key === 'Enter') save(); });
}

async function setTile(page, index, tile) {
  try {
    S.layout = Object.assign(S.layout, await api('/tile', { method: 'PUT', body: { page: page.id, index, tile } }));
    store.set('layout', S.layout);
    render();
  } catch (e) { toast(e.message, true); }
}

async function pickApp(page, index) {
  const s = openSheet(`<h2>Add an app</h2><p class="sub">Everything installed on ${esc(pcLabel())}.</p>
    <input type="search" placeholder="Search" data-q><div class="app-list"><div class="hint">Loading…</div></div>`, { wide: true });
  let apps = [];
  try { apps = await api('/apps', { timeout: 15000 }); } catch (e) { s.querySelector('.app-list').innerHTML = `<div class="hint">${esc(e.message)}</div>`; return; }
  const list = s.querySelector('.app-list');
  const draw = (q) => {
    const ql = q.trim().toLowerCase();
    const shown = apps.filter((a) => !ql || a.name.toLowerCase().includes(ql)).slice(0, 120);
    list.innerHTML = shown.length ? '' : '<div class="hint">Nothing matches</div>';
    for (const a of shown) {
      const b = document.createElement('button');
      b.innerHTML = `${iconHTML({ name: a.name, appId: a.id, icon: 'pc' })}<span class="nm">${esc(a.name)}</span>`;
      b.addEventListener('click', () => { closeSheet(); setTile(page, index, { appId: a.id, name: a.name }); });
      list.appendChild(b);
    }
  };
  draw('');
  s.querySelector('[data-q]').addEventListener('input', (e) => draw(e.target.value));
}

// -------------------------------------------------------------- displays
// A map of his monitors as Windows arranges them, with every open window.
// Drag a window to snap it: top edge = full screen, sides = halves, corners
// = quarters (portrait screens: upper / lower half), middle = just move.
let winData = null;
let drag = null;
const ZONES = {
  full: [0, 0, 1, 1, 'Full screen'], left: [0, 0, 0.5, 1, 'Left half'], right: [0.5, 0, 0.5, 1, 'Right half'],
  top: [0, 0, 1, 0.5, 'Top half'], bottom: [0, 0.5, 1, 0.5, 'Bottom half'],
  tl: [0, 0, 0.5, 0.5, 'Top-left quarter'], tr: [0.5, 0, 0.5, 0.5, 'Top-right quarter'],
  bl: [0, 0.5, 0.5, 0.5, 'Bottom-left quarter'], br: [0.5, 0.5, 0.5, 0.5, 'Bottom-right quarter'],
};

function zoneAt(fx, fy, portrait) {
  if (portrait) {
    if (fy < 0.1) return 'full';
    if (fy < 0.38) return 'top';
    if (fy > 0.62) return 'bottom';
    return 'move';
  }
  const L = fx < 0.18, R = fx > 0.82;
  if (L && fy < 0.25) return 'tl';
  if (R && fy < 0.25) return 'tr';
  if (L && fy > 0.75) return 'bl';
  if (R && fy > 0.75) return 'br';
  if (L) return 'left';
  if (R) return 'right';
  if (fy < 0.14) return 'full';
  return 'move';
}

function buildDisplays(sec) {
  sec.classList.add('displays-page');
  sec.innerHTML = `<div class="dbox"><div class="dmap" data-dmap><div class="hint">Loading displays…</div></div>
    <button class="dclose" data-closeall hidden>${SVG.closeAll}<span>Close all</span></button></div>
    <div class="dfoot"><div class="dtray glass"><span class="tl">Minimised</span><div class="tray" data-tray></div></div>
    <div class="dhint">Drag a window · top = full screen · sides = half · corners = quarter · hold for more</div></div>`;
  const btn = sec.querySelector('[data-closeall]');
  attachPress(btn, { scale: false, tap: () => closeAllTap(btn) });
  extraButton(sec); // ui/extra.js
  if (winData) requestAnimationFrame(drawDisplays);
}

// What Close all would close: what the page shows, minus GlassDeck and its helpers.
const KEEP_OPEN = ['librehardwaremonitor', 'openrgb', 'fancontrol'];
function closable() {
  return ((winData && winData.windows) || []).filter((w) => !KEEP_OPEN.includes((w.process || '').toLowerCase()) && !/GlassDeck/.test(w.title || ''));
}

// Two taps: the first asks "Close 6 apps?", the second does it.
let closeArm = null;
async function closeAllTap(btn) {
  const n = closable().length;
  if (!n) { toast('No apps open'); return; }
  if (!closeArm) {
    haptic(10);
    btn.classList.add('armed');
    btn.querySelector('span').textContent = `Close ${n} app${n === 1 ? '' : 's'}?`;
    closeArm = setTimeout(() => disarmClose(btn), 3500);
    return;
  }
  disarmClose(btn);
  haptic(20);
  try {
    const r = await api('/windows/closeall', { method: 'POST', body: {} });
    toast(r.closed ? `${r.message}. Any with unsaved work will ask on the PC.` : r.message);
  } catch (e) { toast(e.message, true); }
  setTimeout(refreshWindows, 400);
  setTimeout(refreshWindows, 2000);
}
function disarmClose(btn) {
  clearTimeout(closeArm); closeArm = null;
  btn.classList.remove('armed');
  btn.querySelector('span').textContent = 'Close all';
}

function onDisplaysPage() {
  const p = pagesOf()[S.page];
  return !!p && p.kind === 'displays';
}

let winBusy = false;
async function refreshWindows() {
  if (!S.online || drag || winBusy || !onDisplaysPage()) return;
  extraCheck(); // ui/extra.js
  winBusy = true;
  try { winData = await api('/windows', { timeout: 6000 }); if (!drag) drawDisplays(); } catch (e) { /* shown by the status pill */ } finally { winBusy = false; }
}

function tileForProcess(proc) {
  const p = (proc || '').toLowerCase();
  for (const page of pagesOf()) for (const t of page.tiles || []) {
    if (t && !t.widget && (t.process || []).some((x) => x.toLowerCase() === p)) return t;
  }
  return null;
}

function winIcon(w) {
  const t = tileForProcess(w.process);
  if (t && t.icon && t.icon !== 'pc') return iconHTML(t);
  return iconHTML({ name: w.process || w.title, icon: 'pcproc', proc: w.process, color: '#3A3A3C' });
}

function drawDisplays() {
  const sec = document.querySelector('.page[data-kind="displays"]');
  if (!sec || !winData) return;
  const map = sec.querySelector('[data-dmap]');
  const tray = sec.querySelector('[data-tray]');
  const mons = winData.monitors || [];
  if (!mons.length) { map.innerHTML = '<div class="hint">No displays reported</div>'; return; }
  const minX = Math.min(...mons.map((m) => m.x)), minY = Math.min(...mons.map((m) => m.y));
  const maxX = Math.max(...mons.map((m) => m.x + m.width)), maxY = Math.max(...mons.map((m) => m.y + m.height));
  const box = map.getBoundingClientRect();
  const gap = 18;
  const top = 58; // room for Close all
  const sc = Math.min((box.width - gap * (mons.length + 1)) / (maxX - minX), (box.height - 20 - top) / (maxY - minY));
  const totalW = (maxX - minX) * sc + gap * (mons.length - 1), totalH = (maxY - minY) * sc;
  const ox = (box.width - totalW) / 2, oy = top + (box.height - top - totalH) / 2;
  const ca = document.querySelector('.page[data-kind="displays"] [data-closeall]');
  if (ca) { ca.hidden = false; ca.disabled = !closable().length; }
  const order = mons.slice().sort((a, b) => a.x - b.x);

  map.innerHTML = '';
  winData.scale = sc;
  for (const m of mons) {
    const k = order.indexOf(m);
    const el = document.createElement('div');
    el.className = 'mon glass' + (m.primary ? ' primary' : '');
    el.dataset.index = m.index;
    Object.assign(el.style, {
      left: `${ox + (m.x - minX) * sc + k * gap}px`, top: `${oy + (m.y - minY) * sc}px`,
      width: `${m.width * sc}px`, height: `${m.height * sc}px`,
    });
    el.innerHTML = `<div class="mwins"></div><div class="mlabel"><b>${esc(m.name)}</b> ${m.portrait ? 'Portrait' : 'Landscape'} · ${m.width}×${m.height}${m.primary ? ' · main' : ''}</div><div class="zone" hidden><span></span></div>`;
    map.appendChild(el);
    const inner = el.querySelector('.mwins');
    const wins = (winData.windows || []).filter((w) => !w.min && w.monitor === m.index).reverse();
    for (const w of wins) {
      const we = document.createElement('div');
      we.className = 'win' + (w.max ? ' max' : '');
      const l = Math.max(0, (w.x - m.x) * sc), t = Math.max(0, (w.y - m.y) * sc);
      const ww = Math.min(m.width * sc - l, w.width * sc), wh = Math.min(m.height * sc - t, w.height * sc);
      Object.assign(we.style, { left: `${l}px`, top: `${t}px`, width: `${Math.max(28, ww)}px`, height: `${Math.max(24, wh)}px` });
      we.innerHTML = `${winIcon(w)}<span class="wt">${esc(w.title)}</span>`;
      we.classList.toggle('tiny', ww < 110 || wh < 56);
      attachWinDrag(we, w);
      inner.appendChild(we);
    }
  }

  const mins = (winData.windows || []).filter((w) => w.min);
  tray.innerHTML = mins.length ? '' : '<span class="none">Nothing minimised</span>';
  for (const w of mins) {
    const c = document.createElement('div');
    c.className = 'win chip';
    c.innerHTML = `${winIcon(w)}<span class="wt">${esc(w.title)}</span>`;
    attachWinDrag(c, w);
    tray.appendChild(c);
  }
}

function monitorAt(x, y) {
  for (const el of document.querySelectorAll('.displays-page .mon')) {
    const r = el.getBoundingClientRect();
    if (x >= r.left && x <= r.right && y >= r.top && y <= r.bottom) return { el, r, m: winData.monitors.find((m) => String(m.index) === el.dataset.index) };
  }
  return null;
}

function attachWinDrag(el, w) {
  el.addEventListener('contextmenu', (e) => e.preventDefault());
  el.addEventListener('pointerdown', (e) => {
    if (e.button > 0 || drag) return;
    e.preventDefault();
    try { el.setPointerCapture(e.pointerId); } catch (err) { /* */ }
    const st = { w, el, sx: e.clientX, sy: e.clientY, started: false, long: false, ghost: null, target: null };
    st.timer = setTimeout(() => {
      if (st.started) return;
      st.long = true; haptic(22); drag = null;
      windowMenu(el, w);
    }, 520);
    drag = st;
    el.classList.add('pressed');
  });
  el.addEventListener('pointermove', (e) => {
    const st = drag;
    if (!st || st.el !== el || st.long) return;
    if (!st.started) {
      if (Math.hypot(e.clientX - st.sx, e.clientY - st.sy) < 8) return;
      st.started = true; clearTimeout(st.timer); haptic(10);
      const r = el.getBoundingClientRect();
      const g = el.cloneNode(true);
      g.className = el.className + ' ghost';
      const gw = Math.min(Math.max(r.width, 90), 200), gh = Math.min(Math.max(r.height, 60), 130);
      Object.assign(g.style, { width: `${gw}px`, height: `${gh}px`, left: '0px', top: '0px' });
      st.gw = gw; st.gh = gh;
      document.body.appendChild(g);
      st.ghost = g;
      el.classList.add('dragging');
    }
    st.ghost.style.transform = `translate(${e.clientX - st.gw / 2}px, ${e.clientY - st.gh / 2}px) scale(1.04)`;
    document.querySelectorAll('.displays-page .mon').forEach((m) => { m.classList.remove('target'); m.querySelector('.zone').hidden = true; });
    const hit = monitorAt(e.clientX, e.clientY);
    st.target = null;
    if (!hit) return;
    const fx = (e.clientX - hit.r.left) / hit.r.width, fy = (e.clientY - hit.r.top) / hit.r.height;
    const zone = zoneAt(fx, fy, hit.m.portrait);
    if (!st.target || st.target.zone !== zone) haptic(5);
    st.target = { m: hit.m, zone, fx, fy };
    hit.el.classList.add('target');
    const z = hit.el.querySelector('.zone');
    let box;
    if (ZONES[zone]) box = ZONES[zone];
    else {
      const a = hit.m.work || hit.m;
      const bw = Math.min(1, w.max ? 0.7 : w.width / a.width), bh = Math.min(1, w.max ? 0.7 : w.height / a.height);
      box = [Math.max(0, Math.min(1 - bw, fx - bw / 2)), Math.max(0, Math.min(1 - bh, fy - bh / 2)), bw, bh, 'Move here'];
    }
    Object.assign(z.style, { left: `${box[0] * 100}%`, top: `${box[1] * 100}%`, width: `${box[2] * 100}%`, height: `${box[3] * 100}%` });
    z.querySelector('span').textContent = box[4];
    z.hidden = false;
  });
  const end = (e, cancelled) => {
    const st = drag;
    el.classList.remove('pressed', 'dragging');
    if (!st || st.el !== el) return;
    clearTimeout(st.timer);
    drag = null;
    if (st.ghost) st.ghost.remove();
    document.querySelectorAll('.displays-page .mon').forEach((m) => { m.classList.remove('target'); m.querySelector('.zone').hidden = true; });
    if (st.long || cancelled) return;
    if (!st.started) { haptic(8); windowOp(w, { op: 'focus' }, `Brought ${w.process || 'window'} to the front`); return; }
    if (!st.target) return;
    const t = st.target;
    windowOp(w, { op: 'snap', monitor: t.m.index, zone: t.zone, fx: t.fx, fy: t.fy }, null);
  };
  el.addEventListener('pointerup', (e) => end(e, false));
  el.addEventListener('pointercancel', (e) => end(e, true));
}

async function windowOp(w, body, okMsg) {
  try {
    const r = await api('/window', { method: 'POST', body: Object.assign({ id: w.id }, body) });
    const msg = okMsg || r.message;
    if (msg) toast(msg);
  } catch (e) { toast(e.message, true); }
  setTimeout(refreshWindows, 350);
  setTimeout(refreshWindows, 1500);
}

function windowMenu(el, w) {
  const m = (winData.monitors || []).find((x) => x.index === w.monitor) || {};
  const snap = (zone) => () => windowOp(w, { op: 'snap', monitor: w.monitor, zone, fx: 0.5, fy: 0.5 });
  const halves = m.portrait
    ? [{ label: 'Top half', icon: 'monitor', action: snap('top') }, { label: 'Bottom half', icon: 'monitor', action: snap('bottom') },
      { label: 'Left half', icon: 'monitor', action: snap('left') }, { label: 'Right half', icon: 'monitor', action: snap('right') }]
    : [{ label: 'Left half', icon: 'monitor', action: snap('left') }, { label: 'Right half', icon: 'monitor', action: snap('right') },
      { label: 'Top half', icon: 'monitor', action: snap('top') }, { label: 'Bottom half', icon: 'monitor', action: snap('bottom') }];
  const others = (winData.monitors || []).filter((x) => x.index !== w.monitor);
  openMenu(el, `${winIcon(w)}<div><b>${esc(w.title)}</b><span>${esc(w.process || '')} · ${esc(m.name || '')}</span></div>`, [
    { label: 'Bring to front', icon: 'open', action: () => windowOp(w, { op: 'focus' }, 'Brought to the front') },
    { label: 'Full screen', icon: 'monitor', action: snap('full') },
    { label: 'Snap', sub: () => halves.concat(['-',
      { label: 'Top-left quarter', action: snap('tl') }, { label: 'Top-right quarter', action: snap('tr') },
      { label: 'Bottom-left quarter', action: snap('bl') }, { label: 'Bottom-right quarter', action: snap('br') }]) },
    others.length ? { label: 'Move to display', sub: () => others.map((o) => ({ label: monLabel(o), icon: 'monitor', action: () => windowOp(w, { op: 'snap', monitor: o.index, zone: w.max ? 'full' : 'move', fx: 0.5, fy: 0.5 }) })) } : null,
    '-',
    { label: 'Minimise', icon: 'remove', action: () => windowOp(w, { op: 'minimize' }) },
    { label: 'Close window', icon: 'close', danger: true, action: () => windowOp(w, { op: 'close' }) },
  ]);
}

// ------------------------------------------------------------ sys health
let healthTimer = null;
let healthTab = 'perf';
let procSort = 'cpu';
let procs = [];
function openHealth(tab) {
  if (tab) healthTab = tab;
  const s = openSheet(`<h2>${esc(healthTileName())}</h2><p class="sub">${esc(pcLabel())} · live</p>
    <div class="chips tabs" data-tabs><button data-t="perf">Performance</button><button data-t="procs">Processes</button></div>
    <div data-h style="margin-top:14px"><div class="hint">Loading…</div></div>`,
    { wide: true, onClose: () => { clearInterval(healthTimer); healthTimer = null; } });
  const tabs = s.querySelectorAll('[data-tabs] button');
  const pick = (t) => { healthTab = t; tabs.forEach((b) => b.classList.toggle('on', b.dataset.t === t)); tick(); };
  tabs.forEach((b) => b.addEventListener('click', () => { haptic(8); pick(b.dataset.t); }));
  const tick = async () => {
    try {
      if (healthTab === 'perf') { noteHealth(await api('/health', { timeout: 8000 })); drawHealth(); updateLive(); }
      else { procs = await api('/processes', { timeout: 8000 }); drawProcs(); }
    } catch (e) { /* the status pill shows connection trouble */ }
  };
  pick(healthTab);
  clearInterval(healthTimer);
  healthTimer = setInterval(tick, 2500);
}

function healthTileName() {
  for (const p of pagesOf()) for (const t of p.tiles || []) if (t && t.widget === 'health') return t.name || 'SYS HEALTH';
  return 'SYS HEALTH';
}

function drawProcs() {
  const box = document.querySelector('#sheet [data-h]');
  if (!box || healthTab !== 'procs') return;
  const list = procs.slice().sort((a, b) => (procSort === 'cpu' ? b.cpu - a.cpu || b.memMB - a.memMB : b.memMB - a.memMB));
  box.innerHTML = `<div class="proc-head"><span>Name</span>
      <button data-s="cpu" class="${procSort === 'cpu' ? 'on' : ''}">CPU</button>
      <button data-s="mem" class="${procSort === 'mem' ? 'on' : ''}">Memory</button><span></span></div>
    <div class="procs">${list.map((p) => `<div class="proc${p.app ? ' app' : ''}">
      <span class="pn">${esc(p.name)}${p.count > 1 ? ` <small>(${p.count})</small>` : ''}</span>
      <b>${p.cpu.toFixed(1)}%</b><b>${p.memMB >= 1024 ? (p.memMB / 1024).toFixed(1) + ' GB' : p.memMB + ' MB'}</b>
      ${p.protected ? '<span class="pl">Windows</span>' : `<button class="end" data-n="${esc(p.name)}">End task</button>`}</div>`).join('')}</div>`;
  box.querySelectorAll('[data-s]').forEach((b) => b.addEventListener('click', () => { procSort = b.dataset.s; drawProcs(); }));
  box.querySelectorAll('.end').forEach((b) => b.addEventListener('click', async () => {
    const name = b.dataset.n;
    if (b.dataset.armed !== '1') {
      b.dataset.armed = '1'; b.textContent = 'Tap to confirm'; b.classList.add('armed');
      setTimeout(() => { if (b.isConnected) { b.dataset.armed = ''; b.textContent = 'End task'; b.classList.remove('armed'); } }, 3000);
      return;
    }
    try {
      const r = await api('/endtask', { method: 'POST', body: { name } });
      toast(r.message);
      procs = procs.filter((p) => p.name !== name); drawProcs();
    } catch (e) { toast(e.message, true); }
  }));
}

function meter(frac, invert = false) {
  const f = Math.max(0, Math.min(1, frac || 0));
  return `<div class="meter"><i style="width:${(f * 100).toFixed(1)}%;--g:${gaugeColor(invert ? 1 - f : f)}"></i></div>`;
}
const n0 = (v, u = '') => (v == null ? '--' : `${Math.round(v)}${u}`);
const kv = (k, v) => `<div class="kv"><span>${esc(k)}</span><b>${v}</b></div>`;

function drawHealth() {
  const box = document.querySelector('#sheet [data-h]');
  const h = S.health;
  if (!box || !h || healthTab !== 'perf') return;
  const pf = h.perf || {};
  const warns = h.warnings || [];
  let html = warns.length ? `<div class="warns">${warns.map((w) => `<div>⚠ ${esc(w)}</div>`).join('')}</div>` : '<div class="allgood">✓ Everything looks healthy</div>';
  if (!h.sensorsOk) html += '<div class="warns"><div>Temperatures and fans need LibreHardwareMonitor running with Remote Web Server on.</div></div>';
  html += '<div class="h-grid">';

  const c = h.cpu || {};
  const util = pf.cpuUtil != null ? pf.cpuUtil : c.load;
  const speed = pf.speedGHz || (c.clock ? c.clock / 1000 : null);
  html += `<div class="h-card"><h3>CPU</h3><div class="nm">${esc(c.name || '')}</div>${meter((util || 0) / 100)}
    ${kv('Utilisation', n0(util, '%'))}${kv('Speed', speed ? `${speed.toFixed(2)} GHz${pf.baseGHz ? ` <small>(base ${pf.baseGHz})</small>` : ''}` : '--')}
    ${kv('Temperature', n0(c.temp, '°C'))}${kv('Power', n0(c.power, ' W'))}
    ${kv('Cores / threads', pf.cores ? `${pf.cores} / ${pf.threads}` : '--')}${kv('Processes', pf.processes != null ? pf.processes : '--')}
    ${kv('Threads', pf.threadsRunning != null ? pf.threadsRunning.toLocaleString() : '--')}</div>`;

  const g = h.gpu || {};
  html += `<div class="h-card"><h3>GPU</h3><div class="nm">${esc(g.name || '')}</div>${meter((g.load || 0) / 100)}
    ${kv('Load', n0(g.load, '%'))}${kv('Temperature', n0(g.temp, '°C'))}${kv('Hot spot', n0(g.hotspot, '°C'))}${kv('Clock', n0(g.clock, ' MHz'))}
    ${kv('Power', n0(g.power, ' W'))}${kv('VRAM', g.memTotal ? `${(g.memUsed / 1024).toFixed(1)} / ${(g.memTotal / 1024).toFixed(1)} GB` : '--')}</div>`;

  const r = h.ram || {};
  html += `<div class="h-card"><h3>Memory</h3><div class="nm">&nbsp;</div>${meter(r.totalGB ? r.usedGB / r.totalGB : 0)}
    ${kv('In use', r.totalGB ? `${r.usedGB} / ${r.totalGB} GB` : '--')}${kv('Uptime', h.uptimeH != null ? (h.uptimeH < 48 ? `${Math.round(h.uptimeH)} hours` : `${Math.round(h.uptimeH / 24)} days`) : '--')}</div>`;

  const w = h.wifi || {};
  html += `<div class="h-card"><h3>${esc(w.kind || 'Network')}</h3><div class="nm">${esc(w.name || '')}</div>
    ${w.signal != null ? meter(w.signal / 100, true) : ''}
    ${w.signal != null ? kv('Signal', `${w.signal}%`) : ''}${kv('Link speed', esc(w.link || '--'))}
    ${kv('Download now', fmtMbps(h.net && h.net.downMbps))}${kv('Upload now', fmtMbps(h.net && h.net.upMbps))}${kv('Ping (1.1.1.1)', h.pingMs != null ? `${h.pingMs} ms` : '--')}</div>`;

  for (const d of pf.disks || []) {
    html += `<div class="h-card"><h3>Disk ${esc(d.name)}</h3><div class="nm">Active time</div>${meter(d.util / 100)}
      ${kv('Active time', `${d.util}%`)}${kv('Read', `${d.readMBs} MB/s`)}${kv('Write', `${d.writeMBs} MB/s`)}</div>`;
  }

  const vols = h.volumes || [];
  const disks = h.disks || [];
  html += `<div class="h-card"><h3>Storage</h3><div class="nm">${disks.length} drive${disks.length === 1 ? '' : 's'}</div>
    ${vols.map((v) => `${kv(`${v.drive} ${v.label || ''}`, `${v.freeGB} GB free of ${v.sizeGB}`)}${meter(v.sizeGB ? 1 - v.freeGB / v.sizeGB : 0)}`).join('')}
    ${disks.map((d) => kv(d.name, `<span class="${d.health === 'Healthy' ? 'txt-ok' : 'txt-bad'}">${esc(d.health || '?')}</span>`)).join('')}</div>`;

  const fans = h.fans || [];
  html += `<div class="h-card"><h3>Fans</h3><div class="nm">&nbsp;</div>${fans.length ? fans.map((f) => kv(f.name, `${f.rpm} RPM`)).join('') : '<div class="hint">No fan sensors</div>'}</div>`;
  html += '</div>';
  box.innerHTML = html;
}

// ------------------------------------------------------- setup/settings
function settingsSheet(firstRun = false) {
  const connected = S.online;
  const s = openSheet(`
    <h2>${firstRun ? 'Connect to your PC' : 'Settings'}</h2>
    <p class="sub">${firstRun ? 'On the PC, double-click install.cmd in the GlassDeck folder. It shows the PIN.' : connected ? `Connected to ${esc(pcLabel())}${S.pcName ? ` (${esc(S.pcName)})` : ''}` : 'Not connected'}</p>
    <button class="btn ghost" data-scan>Find my PC</button>
    <div class="found" data-found></div>
    <label>PC address</label><input type="text" data-host placeholder="192.168.1.20" value="${esc(S.host)}" inputmode="decimal">
    <label>PIN</label><input type="tel" data-pin placeholder="6 digits" maxlength="6" value="${esc(S.pin)}">
    <label>Name on the tablet</label><input type="text" data-label maxlength="24" placeholder="e.g. My PC" value="${esc(S.prefs.pcLabel || '')}">
    <div class="row"><button class="btn" data-connect>Connect</button></div>
    <p class="why" data-why hidden></p>
    ${firstRun ? '' : `
    <label>This tablet</label>
    ${PREF_ROWS.flatMap(([, rows]) => rows).map(([k, n]) => `<label class="switch"><span>${n}</span><input type="checkbox" data-pref="${k}"></label>`).join('')}
    <label>Dim to a clock after</label>
    <div class="chips" data-dim>${[0, 2, 5, 10, 30].map((m) => `<button data-m="${m}" class="${S.prefs.dimMin === m ? 'on' : ''}">${m ? m + ' min' : 'Never'}</button>`).join('')}</div>
    <p class="sub" style="margin-top:18px">GlassDeck ${VERSION}${S.mac ? ` · PC MAC ${esc(S.mac)}` : ''}</p>`}`, { dismiss: !firstRun });

  s.querySelector('[data-scan]').addEventListener('click', () => scan(s));
  const lab = s.querySelector('[data-label]');
  lab.addEventListener('change', () => { S.prefs.pcLabel = lab.value.trim(); savePrefs(); setOnline(S.online); });
  const go = () => { if (!s.querySelector('[data-connect]').disabled) connect(s.querySelector('[data-host]').value.trim(), s.querySelector('[data-pin]').value.trim()); };
  s.querySelector('[data-connect]').addEventListener('click', go);
  s.querySelector('[data-pin]').addEventListener('keydown', (e) => { if (e.key === 'Enter') { e.target.blur(); go(); } });
  s.querySelector('[data-host]').addEventListener('keydown', (e) => { if (e.key === 'Enter') s.querySelector('[data-pin]').focus(); });
  wirePrefs(s);
  s.querySelectorAll('[data-dim] button').forEach((b) => b.addEventListener('click', () => {
    S.prefs.dimMin = +b.dataset.m; if (S.prefs.dimMin) S.prefs.lastDim = S.prefs.dimMin;
    savePrefs(); poke(); applyPrefs();
    s.querySelectorAll('[data-dim] button').forEach((x) => x.classList.toggle('on', x === b));
  }));
}

function randHex(n) {
  const b = new Uint8Array(n);
  crypto.getRandomValues(b);
  return Array.from(b, (x) => x.toString(16).padStart(2, '0')).join('');
}

// Is this /hello answer from the PC this tablet is paired with? Newer PCs prove it
// with the key they gave the tablet at pairing; older ones are known by MAC.
function isOurs(r, nonce) {
  if (!r || r.app !== 'GlassDeck') return false;
  if (S.pairKey) return r.id === S.pcId && r.proof === gdHmac(S.pairKey, 'glassdeck:' + nonce);
  if (S.mac) return !!r.mac && r.mac.toLowerCase() === S.mac.toLowerCase();
  return true;
}

// Asks without the PIN, so a different machine at this address never sees it.
async function whoIs(host, timeout = 2500) {
  const nonce = randHex(16);
  const r = await api(`/hello?nonce=${nonce}`, { host, pin: '', timeout });
  return isOurs(r, nonce) ? 'ours' : 'other';
}

// Ask every address on this Wi-Fi "are you GlassDeck?" (never with the PIN).
// onHit returns true to stop early.
async function sweep(onHit) {
  let ip = '';
  try { ip = (N && N.localIp && N.localIp()) || ''; } catch (e) { ip = ''; }
  const prefixes = ip ? [ip.split('.').slice(0, 3).join('.')] : ['192.168.1', '192.168.0', '10.0.0'];
  const saved = /^\d+\.\d+\.\d+\.\d+$/.test(S.host) ? S.host.split('.').slice(0, 3).join('.') : '';
  if (saved && !prefixes.includes(saved)) prefixes.unshift(saved);
  const targets = [];
  for (const p of prefixes) for (let i = 1; i < 255; i++) targets.push(`${p}.${i}`);
  let next = 0, done = false;
  const worker = async () => {
    while (!done && next < targets.length) {
      const h = targets[next++];
      const nonce = randHex(16);
      try {
        const r = await api(`/hello?nonce=${nonce}`, { host: h, pin: '', timeout: 1200 });
        if (r.app === 'GlassDeck' && onHit(h, r, nonce)) done = true;
      } catch (e) { /* nothing there */ }
    }
  };
  await Promise.all(Array.from({ length: 48 }, worker));
  return prefixes;
}

async function scan(s) {
  const out = s.querySelector('[data-found]');
  const btn = s.querySelector('[data-scan]');
  btn.disabled = true; btn.classList.add('busy'); btn.textContent = 'Looking…';
  out.innerHTML = '<div class="hint">Looking on this Wi-Fi…</div>';
  const found = [];
  await sweep((h, r, nonce) => {
    found.push({ host: h, name: r.host, ours: !!S.host && (S.pairKey || S.mac) && isOurs(r, nonce) });
    out.innerHTML = '';
    for (const f of found) {
      const b = document.createElement('button');
      b.innerHTML = `<b>${esc(f.name)}${f.ours ? ' <em>this tablet\'s PC</em>' : ''}</b><span>${esc(f.host)}</span>`;
      b.addEventListener('click', () => { s.querySelector('[data-host]').value = f.host; s.querySelector('[data-pin]').focus(); });
      out.appendChild(b);
    }
    return false;
  });
  btn.disabled = false; btn.classList.remove('busy'); btn.textContent = 'Find my PC';
  if (!found.length) out.innerHTML = '<div class="hint">No PC found. Is GlassDeck running on it, and is it on this Wi-Fi? You can type its address instead.</div>';
}

// The PC stopped answering at its address: look for it on the network, in case
// the router gave it a new one. Backs off to every 2 minutes while it's off.
const HUNT = { busy: false, at: 0, wait: 15000 };
async function hunt(force) {
  if (HUNT.busy || !(S.pairKey || S.mac) || document.hidden) return;
  if (!force && Date.now() < HUNT.at) return;
  HUNT.busy = true;
  setWhy(`Looking for ${pcLabel()} on this Wi-Fi…`);
  let host = '';
  try {
    await sweep((h, r, nonce) => { if (isOurs(r, nonce)) { host = h; return true; } return false; });
  } finally {
    HUNT.busy = false;
    HUNT.wait = host ? 15000 : Math.min(HUNT.wait * 2, 120000);
    HUNT.at = Date.now() + HUNT.wait;
  }
  if (!host) { if (!S.online) setWhy(`Not found on this Wi-Fi. Still looking: is ${pcLabel()} on?`); return; }
  if (host !== S.host) {
    S.host = host; store.set('host', host);
    toast(`Found ${pcLabel()} at its new address, ${host}`);
  }
  S.verified = true;
  $('#offlineWhy').textContent = 'Is it on and on the same Wi-Fi?';
  refreshState();
}

function setWhy(text) {
  $('#offlineWhy').textContent = text;
  updatePcCard();
}

function retryNow() {
  toast('Trying again…');
  S.verified = false;
  HUNT.at = 0;
  refreshState();
}

// Once online, get the pairing key from PCs new enough to have one.
async function upgradePairing() {
  if (S.pairKey) return;
  try {
    const p = await api('/pair', { timeout: 5000 });
    if (p && p.id && p.key) { S.pcId = p.id; S.pairKey = p.key; store.set('pcId', p.id); store.set('pairKey', p.key); }
  } catch (e) { /* older PC: stays known by MAC */ }
}

async function connect(host, pin) {
  const sheet = document.querySelector('#sheet');
  const btn = sheet && sheet.querySelector('[data-connect]');
  const why = sheet && sheet.querySelector('[data-why]');
  const say = (text) => { if (why) { why.textContent = text; why.hidden = !text; } };
  if (!host || !pin) { say('Enter the PC address and PIN.'); return; }
  const lab = sheet && sheet.querySelector('[data-label]');
  if (lab) { S.prefs.pcLabel = lab.value.trim(); savePrefs(); }
  if (btn) { btn.disabled = true; btn.classList.add('busy'); btn.textContent = 'Connecting…'; }
  say('');
  // a PC that has just woken up can be slow: give it a second chance
  const ask = async (path, opts) => {
    try { return await api(path, opts); } catch (e) {
      if (e.status) throw e;
      return api(path, opts);
    }
  };
  try {
    const hello = await ask('/hello', { host, pin: '', timeout: 6000 });
    if (hello.app !== 'GlassDeck') throw new Error("That address isn't running GlassDeck.");
    if (btn) btn.textContent = 'Checking the PIN…';
    const layout = await ask('/layout', { host, pin, timeout: 15000 });
    let pair = null;
    try { pair = await api('/pair', { host, pin, timeout: 5000 }); } catch (e) { /* older PC */ }
    Object.assign(S, { host, pin, layout, pcName: hello.host, mac: hello.mac || '', pcId: (pair && pair.id) || '', pairKey: (pair && pair.key) || '',
      online: true, verified: true, fails: 0 });
    ['host', 'pin', 'layout', 'pcName', 'mac', 'pcId', 'pairKey'].forEach((k) => store.set(k, S[k]));
    HUNT.wait = 15000;
    closeSheet();
    render();
    setOnline(true);
    refreshState();
    toast(`Connected to ${pcLabel()}`);
  } catch (e) {
    const msg = e.status === 401 ? 'Wrong PIN. Check the PIN shown on the PC.'
      : /in time|reach/.test(e.message) ? `No answer from ${host}. Is the PC on, GlassDeck running, and the address right? Find my PC can look for it.` : e.message;
    say(msg);
    if (!why) toast(msg, true);
    haptic(30);
  } finally {
    if (btn) { btn.disabled = false; btn.classList.remove('busy'); btn.textContent = 'Connect'; }
  }
}

// ---------------------------------------------------------- connection
function setOnline(on) {
  S.online = on;
  const name = S.host ? pcLabel() : 'Not connected';
  const dev = $('#status');
  dev.classList.toggle('on', on);
  dev.classList.toggle('off', !on && !!S.host);
  $('.label', dev).textContent = name;
  const me = $('#me');
  me.classList.toggle('on', on);
  me.classList.toggle('off', !on && !!S.host);
  $('#meName').textContent = name;
  $('#meHost').textContent = !S.host ? 'Tap to connect' : on ? S.host : 'Offline';
  $('#eyebrowPc').textContent = S.host ? pcLabel() : 'GlassDeck';
  document.querySelectorAll('[data-pc]').forEach((e) => { e.textContent = pcLabel(); });
  $('#offline').hidden = on || !S.host;
  $('#wakeBtn').hidden = !(S.mac && N && N.wake);
  updatePcCard();
  updateLive();
}

// The card at the foot of the sidebar: power when online, a way back when not.
function updatePcCard() {
  const canWake = !!(S.mac && N && N.wake);
  const [title, sub, cta, mode] = !S.host ? ['Not connected', 'Find your PC on this Wi-Fi.', 'Connect', 'connect']
    : !S.online ? ["Can't reach the PC", $('#offlineWhy').textContent, canWake ? 'Wake PC' : 'Retry', canWake ? 'wake' : 'retry']
      : ['Power', `Lock, sleep or restart ${pcLabel()}.`, 'Lock PC', 'lock'];
  $('#pcTitle').textContent = title;
  $('#pcSub').textContent = sub;
  const b = $('#pcCta');
  b.textContent = cta;
  b.dataset.mode = mode;
  $('#pcMore').hidden = mode !== 'lock';
}

function wakePc() {
  try { N.wake(S.mac); toast('Wake signal sent. Give it 30 seconds.'); } catch (e) { toast("Couldn't send the wake signal", true); }
}

let pollBusy = false;
async function refreshState() {
  if (!S.host || pollBusy) return;
  pollBusy = true;
  try {
    // check who answers at the saved address before sending it the PIN
    if (!S.verified) {
      let who = null;
      try { who = await whoIs(S.host); } catch (e) { /* no answer */ }
      if (who !== 'ours') {
        S.fails++;
        setWhy(who === 'other' ? `Another PC answers at ${S.host} now.` : 'Is it on and on the same Wi-Fi?');
        if (S.online || S.fails >= 2) setOnline(false);
        hunt();
        return;
      }
      S.verified = true;
    }
    S.state = await api('/state', { timeout: 5000 });
    S.fails = 0;
    if (!S.online) {
      setOnline(true);
      try {
        S.layout = await api('/layout'); store.set('layout', S.layout);
        if (S.layout.host) { S.pcName = S.layout.host; store.set('pcName', S.pcName); setOnline(true); }
        render();
      } catch (e) { /* keep cached */ }
      upgradePairing();
    }
    const note = S.state.cooling && S.state.cooling.note;
    if (note && S.state.cooling.noteAt !== S.noteAt) { S.noteAt = S.state.cooling.noteAt; toast(note); }
    updateLive();
  } catch (e) {
    S.fails++;
    if (e.status === 401) { $('#offlineWhy').textContent = 'The PIN changed. Open settings.'; setOnline(false); }
    else if (S.fails >= 2) { S.verified = false; $('#offlineWhy').textContent = 'Is it on and on the same Wi-Fi?'; setOnline(false); }
  } finally { pollBusy = false; }
}

let healthBusy = false;
async function refreshHealth() {
  if (!S.online || healthBusy || healthTimer) return;
  healthBusy = true;
  try { noteHealth(await api('/health', { timeout: 8000 })); updateLive(); } catch (e) { /* ignore */ } finally { healthBusy = false; }
}

// ------------------------------------------------------ ambient & prefs
let idleTimer = null;
function poke() {
  clearTimeout(idleTimer);
  if (S.prefs.dimMin > 0) idleTimer = setTimeout(showAmbient, S.prefs.dimMin * 60000);
}
function showAmbient() {
  if (!$('#sheet').hidden || !$('#menu').hidden) { poke(); return; }
  $('#ambient').hidden = false;
  try { if (N && N.setDim) N.setDim(true); } catch (e) { /* */ }
}
function hideAmbient() {
  $('#ambient').hidden = true;
  try { if (N && N.setDim) N.setDim(false); } catch (e) { /* */ }
  poke();
}

function applyPrefs() {
  document.body.classList.toggle('still', !S.prefs.animate);
  document.body.classList.toggle('nospin', S.prefs.spin === false);
  document.querySelectorAll('[data-pref]').forEach((i) => { i.checked = prefOn(i.dataset.pref); });
}

function prefOn(k) { return k === 'dim' ? S.prefs.dimMin > 0 : S.prefs[k] !== false; }

function setPref(k, v) {
  if (k === 'dim') {
    if (S.prefs.dimMin > 0) S.prefs.lastDim = S.prefs.dimMin;
    S.prefs.dimMin = v ? (S.prefs.lastDim || 5) : 0;
    poke();
  } else S.prefs[k] = v;
  savePrefs();
  applyPrefs();
  if (k === 'haptics' && v) haptic(12);
}

// every toggle with data-pref, wherever it is, drives the same setting
function wirePrefs(root) {
  root.querySelectorAll('[data-pref]').forEach((i) => {
    i.checked = prefOn(i.dataset.pref);
    i.addEventListener('change', () => setPref(i.dataset.pref, i.checked));
  });
}

function tickClock() {
  const d = new Date();
  const time = d.toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' });
  const date = d.toLocaleDateString([], { weekday: 'long', day: 'numeric', month: 'long' });
  $('#time').textContent = time;
  $('#ambientTime').textContent = time;
  const sens = (S.state && S.state.sensors) || {};
  $('#ambientSub').textContent = date + (S.prefs.clockTemps !== false && S.online && sens.cpuTemp != null ? ` · CPU ${Math.round(sens.cpuTemp)}° · GPU ${Math.round(sens.gpuTemp || 0)}°` : '');
}

// Android back button: close what's open; returns true if it did.
window.GlassDeck = {
  back() {
    if (!$('#ambient').hidden) { hideAmbient(); return true; }
    if (!$('#menu').hidden) { closeMenu(); return true; }
    if (!$('#sheet').hidden && $('#sheet').dataset.dismiss) { closeSheet(); return true; }
    return false;
  },
  resume() { refreshState(); poke(); },
};

// ------------------------------------------------------------------ boot
function boot() {
  if (S.prefs.homeOnStart) S.page = 0;
  $('#ver').textContent = `v${VERSION.replace(/\.0$/, '')}`;
  wirePrefs(document);
  applyPrefs();
  tickClock();
  setInterval(tickClock, 1000 * 15);

  // only a touch that starts on the backdrop closes things
  let scrimDown = false;
  $('#scrim').addEventListener('pointerdown', () => { scrimDown = true; });
  $('#scrim').addEventListener('click', () => {
    if (!scrimDown) return;
    scrimDown = false;
    closeMenu();
    if ($('#sheet').dataset.dismiss) closeSheet();
  });
  $('#status').addEventListener('click', () => settingsSheet(false));
  $('#me').addEventListener('click', () => settingsSheet(false));
  $('#retryBtn').addEventListener('click', retryNow);
  $('#wakeBtn').addEventListener('click', wakePc);
  $('#refreshBtn').addEventListener('click', refreshAll);
  attachPress($('#pcCta'), { scale: false, tap: () => {
    const m = $('#pcCta').dataset.mode;
    if (m === 'connect') settingsSheet(!S.host);
    else if (m === 'wake') wakePc();
    else if (m === 'retry') retryNow();
    else power('lock');
  } });
  $('#pcMore').addEventListener('click', () => openMenu($('#pcCard'), '<div><b>Power</b></div>', powerItems()));
  $('#ambient').addEventListener('pointerdown', (e) => { e.preventDefault(); e.stopPropagation(); hideAmbient(); });
  document.addEventListener('pointerdown', poke, true);

  let scrollT = null;
  $('#pager').addEventListener('scroll', () => {
    clearTimeout(scrollT);
    scrollT = setTimeout(() => {
      const pg = $('#pager');
      const i = Math.round(pg.scrollLeft / (pg.clientWidth + PAGE_GAP));
      if (i !== S.page) setPage(i);
    }, 60);
  }, { passive: true });
  window.addEventListener('resize', () => { goPage(S.page, false); drawDisplays(); });
  updatePcCard();

  if (S.layout) render();
  setOnline(false);
  if (!S.host || !S.pin) settingsSheet(true);
  else refreshState();

  setInterval(() => { if (!document.hidden) refreshState(); }, $('#ambient').hidden ? 2000 : 10000);
  setInterval(() => { if (!document.hidden) refreshHealth(); }, 6000);
  setInterval(() => { if (!document.hidden && $('#sheet').hidden && $('#menu').hidden) refreshWindows(); }, 2000);
  setTimeout(refreshHealth, 1500);
  document.addEventListener('visibilitychange', () => { if (!document.hidden) { refreshState(); poke(); } });
  poke();
}

// The Windows deck app (deck/app) talks protocol v1 to Linux PCs: ui/deck.js.
// deck.js and its pages load after this file, so start it once they have.
if (GD.kind === 'tauri') document.addEventListener('DOMContentLoaded', () => deckBoot());
else boot();
