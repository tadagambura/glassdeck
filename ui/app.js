/* GlassDeck tablet UI. Talks to the GlassDeck server on the PC.
   window.Native (from the Android app) is optional: the page also runs in a
   normal browser for development. */
'use strict';

const VERSION = '0.1.0';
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
  pcName: store.get('pcName', ''),
  layout: store.get('layout', null),
  state: null,
  health: null,
  online: false,
  fails: 0,
  page: store.get('page', 0),
  prefs: Object.assign({ wall: 'aurora', animate: true, dimMin: 5, tablet: {} }, store.get('prefs', {})),
};
const savePrefs = () => store.set('prefs', S.prefs);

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
  monitor: '<svg viewBox="0 0 24 24"><path d="M21 3H3a2 2 0 0 0-2 2v11c0 1.1.9 2 2 2h7v2H8v2h8v-2h-2v-2h7a2 2 0 0 0 2-2V5a2 2 0 0 0-2-2zm0 13H3V5h18z"/></svg>',
  tablet: '<svg viewBox="0 0 24 24"><path d="M19 1H5a2 2 0 0 0-2 2v18c0 1.1.9 2 2 2h14a2 2 0 0 0 2-2V3a2 2 0 0 0-2-2zm-7 21a1.5 1.5 0 1 1 0-3 1.5 1.5 0 0 1 0 3zm7-4H5V4h14z"/></svg>',
  open: '<svg viewBox="0 0 24 24"><path d="M19 19H5V5h7V3H5a2 2 0 0 0-2 2v14c0 1.1.9 2 2 2h14a2 2 0 0 0 2-2v-7h-2zM14 3v2h3.59l-9.83 9.83 1.41 1.41L19 6.41V10h2V3z"/></svg>',
  restart: '<svg viewBox="0 0 24 24"><path d="M17.65 6.35A7.96 7.96 0 0 0 12 4a8 8 0 1 0 7.74 10h-2.08A6 6 0 1 1 12 6c1.66 0 3.14.69 4.22 1.78L13 11h7V4z"/></svg>',
  close: '<svg viewBox="0 0 24 24"><path d="M19 6.41 17.59 5 12 10.59 6.41 5 5 6.41 10.59 12 5 17.59 6.41 19 12 13.41 17.59 19 19 17.59 13.41 12z"/></svg>',
  kill: '<svg viewBox="0 0 24 24"><path d="M12 2a10 10 0 1 0 0 20 10 10 0 0 0 0-20zm5 13.59L15.59 17 12 13.41 8.41 17 7 15.59 10.59 12 7 8.41 8.41 7 12 10.59 15.59 7 17 8.41 13.41 12z"/></svg>',
  rename: '<svg viewBox="0 0 24 24"><path d="M3 17.25V21h3.75L17.81 9.94l-3.75-3.75zM20.71 7.04a1 1 0 0 0 0-1.41l-2.34-2.34a1 1 0 0 0-1.41 0l-1.83 1.83 3.75 3.75z"/></svg>',
  swap: '<svg viewBox="0 0 24 24"><path d="M6.99 11 3 15l3.99 4v-3H14v-2H6.99zM21 9l-3.99-4v3H10v2h7.01v3z"/></svg>',
  remove: '<svg viewBox="0 0 24 24"><path d="M19 13H5v-2h14z"/></svg>',
  trash: '<svg viewBox="0 0 24 24"><path d="M6 19c0 1.1.9 2 2 2h8a2 2 0 0 0 2-2V7H6zM19 4h-3.5l-1-1h-5l-1 1H5v2h14z"/></svg>',
  chevron: '<svg viewBox="0 0 24 24"><path d="M10 6 8.59 7.41 13.17 12l-4.58 4.59L10 18l6-6z"/></svg>',
  heart: '<svg viewBox="0 0 24 24"><path d="M3.5 12h4l2-5 4 10 2-5h5" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/></svg>',
  files: '<svg viewBox="0 0 24 24"><path d="M10 4H4a2 2 0 0 0-2 2v12c0 1.1.9 2 2 2h16a2 2 0 0 0 2-2V8a2 2 0 0 0-2-2h-8z"/></svg>',
  task: '<svg viewBox="0 0 24 24"><path d="M3 13h2v7H3zm4-4h2v11H7zm4-5h2v16h-2zm4 8h2v8h-2zm4-3h2v11h-2z"/></svg>',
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
  const src = tile.id ? iconUrl('id=' + encodeURIComponent(tile.id)) : iconUrl('app=' + encodeURIComponent(tile.appId));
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
async function api(path, opts = {}) {
  const { method = 'GET', body, timeout = 6000, host, pin } = opts;
  const url = host ? (host.includes(':') ? `http://${host}` : `http://${host}:${DEFAULT_PORT}`) + path : base() + path;
  const ctl = new AbortController();
  const t = setTimeout(() => ctl.abort(), timeout);
  try {
    const headers = { 'X-Deck-Pin': pin != null ? pin : S.pin };
    if (body !== undefined) headers['Content-Type'] = 'application/json';
    const r = await fetch(url, { method, headers, body: body !== undefined ? JSON.stringify(body) : undefined, signal: ctl.signal });
    const j = await r.json().catch(() => ({}));
    if (!r.ok) { const err = new Error(j.error || `The PC answered ${r.status}`); err.status = r.status; throw err; }
    return j;
  } catch (e) {
    if (e.name === 'AbortError') throw new Error("The PC didn't answer in time.");
    if (e instanceof TypeError) throw new Error("Can't reach the PC.");
    throw e;
  } finally {
    clearTimeout(t);
  }
}

// ------------------------------------------------------------- feedback
function haptic(ms) {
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
  toastTimer = setTimeout(() => { el.hidden = true; }, err ? 4200 : 2400);
}

// ---------------------------------------------------------- press logic
function attachPress(el, { tap, long, scale = true }) {
  // Visual press and long-press come from pointer events; the tap itself
  // comes from the browser's click, which never fires after a scroll and
  // fires before anything we open could sit under the finger.
  let timer = null, sx = 0, sy = 0, active = false, fired = false, moved = false;
  const cancel = () => { active = false; clearTimeout(timer); el.classList.remove('pressed'); };
  el.addEventListener('pointerdown', (e) => {
    if (e.button > 0) return;
    active = true; fired = false; moved = false; sx = e.clientX; sy = e.clientY;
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
    cancel();
  });
  el.addEventListener('pointercancel', () => { moved = true; cancel(); });
  el.addEventListener('contextmenu', (e) => e.preventDefault());
  // after a long-press, swallow the click that follows (also on inner buttons)
  el.addEventListener('click', (e) => {
    if (fired) { e.stopPropagation(); e.preventDefault(); fired = false; }
  }, true);
  el.addEventListener('click', (e) => {
    if (!tap || moved) return;
    if (e.target !== el && e.target.closest('button, input, label') && el.contains(e.target.closest('button, input, label'))) return;
    haptic(8); tap(e);
  });
}

// --------------------------------------------------------------- render
function pagesOf() { return (S.layout && S.layout.pages) || []; }

function render() {
  const pager = $('#pager');
  const dots = $('#dots');
  pager.innerHTML = '';
  dots.innerHTML = '';
  pagesOf().forEach((page, pi) => {
    const sec = document.createElement('section');
    sec.className = 'page';
    sec.dataset.page = page.id;
    const tiles = (page.tiles || []).slice();
    if (page.kind === 'apps') while (tiles.length < 12) tiles.push(null);
    tiles.forEach((tile, i) => sec.appendChild(makeTile(page, tile, i)));
    pager.appendChild(sec);

    const d = document.createElement('button');
    d.setAttribute('aria-label', page.title);
    d.addEventListener('click', () => goPage(pi));
    dots.appendChild(d);
  });
  requestAnimationFrame(() => goPage(Math.min(S.page, pagesOf().length - 1), false));
  updateLive();
}

function makeTile(page, tile, index) {
  const el = document.createElement('div');
  if (!tile) {
    el.className = 'tile empty';
    el.innerHTML = '<span class="plus">+</span><span class="label">Add app</span>';
    attachPress(el, { tap: () => pickApp(page, index) });
    return el;
  }
  el.className = 'tile glass' + (tile.span === 2 ? ' span2' : '');
  el.dataset.id = tile.id;
  if (tile.widget) {
    el.classList.add('widget', 'w-' + tile.widget);
    buildWidget(el, tile);
    attachPress(el, {
      tap: tile.widget === 'health' ? () => openHealth() : null,
      long: () => widgetMenu(el, tile),
      scale: tile.widget === 'health' || tile.widget === 'gauge',
    });
    return el;
  }
  el.innerHTML = `${iconHTML(tile)}<span class="label">${esc(tile.name)}</span><i class="run"></i>`;
  attachPress(el, { tap: () => tapApp(tile), long: () => appMenu(el, page, tile, index) });
  return el;
}

function gaugeSVG() {
  return '<svg viewBox="0 0 100 100"><circle class="track" cx="50" cy="50" r="42"/><circle class="bar" cx="50" cy="50" r="42"/></svg>';
}

function buildWidget(el, t) {
  const name = esc(t.name || '');
  switch (t.widget) {
    case 'gauge':
      el.innerHTML = `<div class="gauge">${gaugeSVG()}<div class="val">--</div></div><div class="gauge-name">${name}</div>`;
      break;
    case 'health':
      el.classList.add('health');
      el.innerHTML = `<div class="w-head"><span>${SVG.heart.replace('<svg', '<svg width="22" height="22"')}</span><span class="up"></span></div>
        <div class="big">${name}</div>
        <div class="status"><i></i><span class="st">Checking…</span></div>
        <div class="mini"><span>RAM <b class="ram">--</b></span><span>Ping <b class="ping">--</b></span>
        <span>↓ <b class="down">--</b></span><span>↑ <b class="upr">--</b></span></div>`;
      break;
    case 'fans':
      el.innerHTML = `<div class="w-head"><span>${name}</span><span class="sub"></span></div><div class="fans-list"><div class="hint">Waiting for sensors…</div></div>`;
      break;
    case 'fanmode': {
      const profiles = (S.layout.controls && S.layout.controls.fanProfiles) || [];
      el.innerHTML = `<div class="w-head"><span>${name}</span></div>
        <div class="seg">${profiles.map((p) => `<button data-p="${esc(p.id)}">${esc(p.name)}</button>`).join('')}</div>`;
      el.querySelectorAll('.seg button').forEach((b) => b.addEventListener('click', () => {
        haptic(10);
        el.querySelectorAll('.seg button').forEach((x) => x.classList.toggle('on', x === b));
        control('fan', b.dataset.p);
      }));
      break;
    }
    case 'rgb': {
      const presets = (S.layout.controls && S.layout.controls.rgbPresets) || [];
      el.innerHTML = `<div class="w-head"><span>${name}</span></div>
        <div class="swatches">${presets.map((h) => `<button class="swatch" data-c="${esc(h)}" style="--c:#${esc(h)}"></button>`).join('')}
        <label class="swatch custom" aria-label="Pick a colour"><input type="color" value="#64d2ff"></label>
        <button class="swatch off" data-c="000000">OFF</button></div>`;
      el.querySelectorAll('.swatch[data-c]').forEach((b) => b.addEventListener('click', () => setRgb(el, b.dataset.c)));
      el.querySelector('input[type=color]').addEventListener('change', (e) => setRgb(el, e.target.value.slice(1)));
      break;
    }
    case 'playback':
      el.innerHTML = `<div class="w-head"><span>${name}</span></div><div class="keys">
        ${['prev', 'playpause', 'next', 'voldown', 'mute', 'volup'].map((k) => `<button class="key" data-k="${k}" aria-label="${k}">${SVG[k === 'playpause' ? 'play' : k]}</button>`).join('')}</div>`;
      el.querySelectorAll('.key').forEach((b) => b.addEventListener('click', () => { haptic(8); control('media', b.dataset.k, true); }));
      break;
    case 'power':
      el.innerHTML = `<div class="w-head"><span>${name}</span></div><div class="keys" style="grid-template-columns:1fr 1fr">
        <button class="key" data-p="lock" aria-label="Lock">${SVG.lock}</button>
        <button class="key" data-p="sleep" aria-label="Sleep">${SVG.sleep}</button></div>
        <div class="hint">Hold for restart / shut down</div>`;
      el.querySelectorAll('.key').forEach((b) => b.addEventListener('click', () => { haptic(10); power(b.dataset.p); }));
      break;
    default:
      el.innerHTML = `<span class="label">${name}</span>`;
  }
}

function setRgb(el, hex) {
  haptic(10);
  el.querySelectorAll('.swatch').forEach((s) => s.classList.toggle('on', s.dataset.c === hex));
  control('rgb', hex, true);
}

function goPage(i, smooth = true) {
  const pager = $('#pager');
  if (i < 0 || !pager.children[i]) return;
  pager.scrollTo({ left: i * pager.clientWidth, behavior: smooth ? 'smooth' : 'auto' });
  setPage(i);
}

function setPage(i) {
  S.page = i;
  store.set('page', i);
  [...$('#dots').children].forEach((d, k) => d.classList.toggle('on', k === i));
  const p = pagesOf()[i];
  $('#pageTitle').textContent = p ? p.title : '';
}

// ----------------------------------------------------------- live data
function gaugeColor(frac) {
  const f = Math.max(0, Math.min(1, frac));
  return `hsl(${Math.round(190 - 190 * f)} 95% 60%)`;
}

function setGauge(el, value, t) {
  const v = el.querySelector('.val');
  const bar = el.querySelector('.bar');
  const track = el.querySelector('.track');
  const C = 2 * Math.PI * 42, arc = C * 0.75;
  track.style.strokeDasharray = `${arc} ${C}`;
  if (value == null) { v.innerHTML = '--'; bar.style.strokeDasharray = `0 ${C}`; return; }
  const frac = (value - (t.min || 0)) / ((t.max || 100) - (t.min || 0));
  bar.style.strokeDasharray = `${Math.max(0.001, Math.min(1, frac)) * arc} ${C}`;
  el.style.setProperty('--g', gaugeColor(frac));
  v.innerHTML = `<span>${Math.round(value)}<small>${esc(t.unit || '')}</small></span>`;
}

const fmtMbps = (m) => (m == null ? '--' : m >= 100 ? `${Math.round(m)} Mb/s` : m >= 1 ? `${m.toFixed(1)} Mb/s` : `${Math.round(m * 1000)} kb/s`);

function updateLive() {
  if (!S.layout) return;
  const st = S.state || {};
  const sens = st.sensors || {};
  const running = new Set(st.running || []);
  document.querySelectorAll('.tile[data-id]').forEach((el) => el.classList.toggle('running', running.has(el.dataset.id)));

  for (const page of pagesOf()) {
    for (const t of page.tiles || []) {
      if (!t || !t.widget) continue;
      const el = document.querySelector(`.tile[data-id="${CSS.escape(t.id)}"]`);
      if (!el) continue;
      if (t.widget === 'gauge') setGauge(el, sens[t.metric], t);
      if (t.widget === 'fans') {
        const list = el.querySelector('.fans-list');
        const fans = sens.fans || [];
        if (!sens.ok) list.innerHTML = `<div class="hint">${esc(sens.error || 'Waiting for sensors…')}</div>`;
        else if (!fans.length) list.innerHTML = '<div class="hint">No fan sensors found</div>';
        else {
          list.innerHTML = fans.slice(0, 4).map((f) => `<div class="fan" style="--spin:${f.rpm ? Math.max(0.18, 500 / f.rpm).toFixed(2) + 's' : '0s'}">${SVG.fan}
            <div><div class="r">${f.rpm}</div><div class="n">${esc(f.name)}</div></div></div>`).join('');
        }
      }
      if (t.widget === 'fanmode' && st.fanProfile) {
        el.querySelectorAll('.seg button').forEach((b) => b.classList.toggle('on', b.dataset.p === st.fanProfile));
      }
      if (t.widget === 'rgb' && st.rgb) {
        el.querySelectorAll('.swatch').forEach((s) => s.classList.toggle('on', (s.dataset.c || '').toUpperCase() === st.rgb));
      }
      if (t.widget === 'health') updateHealthTile(el);
    }
  }
}

function updateHealthTile(el) {
  const h = S.health;
  if (!h) return;
  const warns = h.warnings || [];
  el.classList.toggle('warn', warns.length > 0);
  el.querySelector('.st').textContent = warns.length ? (warns.length === 1 ? warns[0] : `${warns.length} things need a look`) : 'All good';
  el.querySelector('.ram').textContent = h.ram && h.ram.totalGB ? `${Math.round((h.ram.usedGB / h.ram.totalGB) * 100)}%` : '--';
  el.querySelector('.ping').textContent = h.pingMs != null ? `${h.pingMs} ms` : '--';
  el.querySelector('.down').textContent = fmtMbps(h.net && h.net.downMbps);
  el.querySelector('.upr').textContent = fmtMbps(h.net && h.net.upMbps);
  el.querySelector('.up').textContent = h.uptimeH != null ? `up ${h.uptimeH < 48 ? Math.round(h.uptimeH) + ' h' : Math.round(h.uptimeH / 24) + ' d'}` : '';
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

function monitorItems(tile, action) {
  const mons = (S.layout && S.layout.monitors) || [];
  return mons.map((m) => ({
    label: `${m.name}${m.primary ? ' (main)' : ''} · ${m.width}×${m.height}`,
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
  const items = [{ label: 'Rename', icon: 'rename', action: () => renameSheet(tile.name, (name) => ({ id: tile.id, name })) }];
  if (tile.widget === 'health') items.unshift({ label: 'Open SYS HEALTH', icon: 'open', action: openHealth });
  if (tile.widget === 'power') {
    items.unshift(
      { label: 'Lock', icon: 'lock', action: () => power('lock') },
      { label: 'Sleep', icon: 'sleep', action: () => power('sleep') },
      { label: 'Restart PC…', icon: 'restart', action: () => power('restart') },
      { label: 'Shut down…', icon: 'power', danger: true, action: () => power('shutdown') },
      { label: 'Cancel restart / shut down', icon: 'close', action: () => power('cancel') },
      '-');
  }
  openMenu(el, `<div><b>${esc(tile.name)}</b></div>`, items);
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
  const s = openSheet(`<h2>Add an app</h2><p class="sub">Everything installed on ${esc(S.pcName || 'the PC')}.</p>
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

// ------------------------------------------------------------ sys health
let healthTimer = null;
let healthTab = 'perf';
let procSort = 'cpu';
let procs = [];
function openHealth() {
  const s = openSheet(`<h2>${esc(healthTileName())}</h2><p class="sub">${esc(S.pcName || 'PC')} · live</p>
    <div class="chips tabs" data-tabs><button data-t="perf">Performance</button><button data-t="procs">Processes</button></div>
    <div data-h style="margin-top:14px"><div class="hint">Loading…</div></div>`,
    { wide: true, onClose: () => { clearInterval(healthTimer); healthTimer = null; } });
  const tabs = s.querySelectorAll('[data-tabs] button');
  const pick = (t) => { healthTab = t; tabs.forEach((b) => b.classList.toggle('on', b.dataset.t === t)); tick(); };
  tabs.forEach((b) => b.addEventListener('click', () => { haptic(8); pick(b.dataset.t); }));
  const tick = async () => {
    try {
      if (healthTab === 'perf') { S.health = await api('/health', { timeout: 8000 }); drawHealth(); }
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
    ${disks.map((d) => kv(d.name, `<span class="${d.health === 'Healthy' ? 'ok' : 'bad'}">${esc(d.health || '?')}</span>`)).join('')}</div>`;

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
    <p class="sub">${firstRun ? 'Run install.ps1 on the PC first. It shows the PIN.' : connected ? `Connected to ${esc(S.pcName)}` : 'Not connected'}</p>
    <button class="btn ghost" data-scan>Find my PC</button>
    <div class="found" data-found></div>
    <label>PC address</label><input type="text" data-host placeholder="192.168.1.20" value="${esc(S.host)}" inputmode="decimal">
    <label>PIN</label><input type="tel" data-pin placeholder="6 digits" maxlength="6" value="${esc(S.pin)}">
    <div class="row"><button class="btn" data-connect>Connect</button></div>
    ${firstRun ? '' : `
    <label>Wallpaper</label>
    <div class="chips" data-wall>${['aurora', 'ocean', 'ember', 'mono'].map((w) => `<button data-w="${w}" class="${S.prefs.wall === w ? 'on' : ''}">${w[0].toUpperCase() + w.slice(1)}</button>`).join('')}</div>
    <div class="switch"><span>Moving wallpaper</span><input type="checkbox" data-anim ${S.prefs.animate ? 'checked' : ''}></div>
    <label>Dim to a clock after</label>
    <div class="chips" data-dim>${[0, 2, 5, 10, 30].map((m) => `<button data-m="${m}" class="${S.prefs.dimMin === m ? 'on' : ''}">${m ? m + ' min' : 'Never'}</button>`).join('')}</div>
    <p class="sub" style="margin-top:18px">GlassDeck ${VERSION}${S.mac ? ` · PC MAC ${esc(S.mac)}` : ''}</p>`}`, { dismiss: !firstRun });

  s.querySelector('[data-scan]').addEventListener('click', () => scan(s));
  const go = () => connect(s.querySelector('[data-host]').value.trim(), s.querySelector('[data-pin]').value.trim());
  s.querySelector('[data-connect]').addEventListener('click', go);
  s.querySelector('[data-pin]').addEventListener('keydown', (e) => { if (e.key === 'Enter') { e.target.blur(); go(); } });
  s.querySelector('[data-host]').addEventListener('keydown', (e) => { if (e.key === 'Enter') s.querySelector('[data-pin]').focus(); });
  s.querySelectorAll('[data-wall] button').forEach((b) => b.addEventListener('click', () => {
    S.prefs.wall = b.dataset.w; savePrefs(); applyPrefs();
    s.querySelectorAll('[data-wall] button').forEach((x) => x.classList.toggle('on', x === b));
  }));
  const anim = s.querySelector('[data-anim]');
  if (anim) anim.addEventListener('change', () => { S.prefs.animate = anim.checked; savePrefs(); applyPrefs(); });
  s.querySelectorAll('[data-dim] button').forEach((b) => b.addEventListener('click', () => {
    S.prefs.dimMin = +b.dataset.m; savePrefs(); poke();
    s.querySelectorAll('[data-dim] button').forEach((x) => x.classList.toggle('on', x === b));
  }));
}

async function scan(s) {
  const out = s.querySelector('[data-found]');
  let ip = '';
  try { ip = (N && N.localIp && N.localIp()) || ''; } catch (e) { ip = ''; }
  const prefixes = ip ? [ip.split('.').slice(0, 3).join('.')] : ['192.168.1', '192.168.0', '10.0.0'];
  out.innerHTML = `<div class="hint">Looking on ${prefixes.map((p) => p + '.x').join(', ')}…</div>`;
  const found = [];
  const targets = [];
  for (const p of prefixes) for (let i = 1; i < 255; i++) targets.push(`${p}.${i}`);
  let next = 0;
  const worker = async () => {
    while (next < targets.length) {
      const h = targets[next++];
      try {
        const r = await api('/hello', { host: h, timeout: 1200 });
        if (r.app === 'GlassDeck') {
          found.push({ host: h, name: r.host });
          out.innerHTML = '';
          for (const f of found) {
            const b = document.createElement('button');
            b.innerHTML = `<b>${esc(f.name)}</b><span>${esc(f.host)}</span>`;
            b.addEventListener('click', () => { s.querySelector('[data-host]').value = f.host; s.querySelector('[data-pin]').focus(); });
            out.appendChild(b);
          }
        }
      } catch (e) { /* nothing there */ }
    }
  };
  await Promise.all(Array.from({ length: 48 }, worker));
  if (!found.length) out.innerHTML = '<div class="hint">No PC found. Is GlassDeck running on it, and is it on this Wi-Fi? You can type its address instead.</div>';
}

async function connect(host, pin) {
  if (!host || !pin) { toast('Enter the PC address and PIN', true); return; }
  try {
    const hello = await api('/hello', { host, pin, timeout: 4000 });
    const layout = await api('/layout', { host, pin, timeout: 6000 });
    Object.assign(S, { host, pin, layout, pcName: hello.host, mac: hello.mac || S.mac, online: true, fails: 0 });
    store.set('host', host); store.set('pin', pin); store.set('layout', layout); store.set('pcName', hello.host); store.set('mac', S.mac);
    closeSheet();
    render();
    setOnline(true);
    refreshState();
    toast(`Connected to ${hello.host}`);
  } catch (e) {
    toast(e.status === 401 ? 'Wrong PIN. Check the PIN shown on the PC.' : e.message, true);
  }
}

// ---------------------------------------------------------- connection
function setOnline(on) {
  S.online = on;
  const pill = $('#status');
  pill.classList.toggle('on', on);
  pill.classList.toggle('off', !on && !!S.host);
  $('.label', pill).textContent = on ? (S.pcName || 'Connected') : S.host ? 'Offline' : 'Not connected';
  $('#offline').hidden = on || !S.host;
  $('#wakeBtn').hidden = !(S.mac && N && N.wake);
}

let pollBusy = false;
async function refreshState() {
  if (!S.host || pollBusy) return;
  pollBusy = true;
  try {
    S.state = await api('/state', { timeout: 5000 });
    S.fails = 0;
    if (!S.online) {
      setOnline(true);
      try { S.layout = await api('/layout'); store.set('layout', S.layout); render(); } catch (e) { /* keep cached */ }
    }
    updateLive();
  } catch (e) {
    S.fails++;
    if (e.status === 401) { setOnline(false); $('#offlineWhy').textContent = 'The PIN changed. Open settings.'; }
    else if (S.fails >= 2) { setOnline(false); $('#offlineWhy').textContent = 'Is it on and on the same Wi-Fi?'; }
  } finally { pollBusy = false; }
}

let healthBusy = false;
async function refreshHealth() {
  if (!S.online || healthBusy || healthTimer) return;
  healthBusy = true;
  try { S.health = await api('/health', { timeout: 8000 }); updateLive(); } catch (e) { /* ignore */ } finally { healthBusy = false; }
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
  document.body.dataset.wall = S.prefs.wall;
  document.body.classList.toggle('still', !S.prefs.animate);
}

function tickClock() {
  const d = new Date();
  const time = d.toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' });
  const date = d.toLocaleDateString([], { weekday: 'long', day: 'numeric', month: 'long' });
  $('#time').textContent = time;
  $('#date').textContent = date;
  $('#ambientTime').textContent = time;
  const sens = (S.state && S.state.sensors) || {};
  $('#ambientSub').textContent = date + (sens.cpuTemp != null ? ` · CPU ${Math.round(sens.cpuTemp)}° · GPU ${Math.round(sens.gpuTemp || 0)}°` : '');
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
  $('#settingsBtn').addEventListener('click', () => settingsSheet(false));
  $('#status').addEventListener('click', () => settingsSheet(false));
  $('#retryBtn').addEventListener('click', () => { toast('Trying again…'); refreshState(); });
  $('#wakeBtn').addEventListener('click', () => {
    try { N.wake(S.mac); toast('Wake signal sent. Give it 30 seconds.'); } catch (e) { toast("Couldn't send the wake signal", true); }
  });
  $('#ambient').addEventListener('pointerdown', (e) => { e.preventDefault(); e.stopPropagation(); hideAmbient(); });
  attachPress($('#pageTitle'), {
    long: () => {
      const p = pagesOf()[S.page];
      if (p) renameSheet(p.title, (name) => ({ page: p.id, name }));
    },
    scale: false,
  });
  document.addEventListener('pointerdown', poke, true);

  let scrollT = null;
  $('#pager').addEventListener('scroll', () => {
    clearTimeout(scrollT);
    scrollT = setTimeout(() => {
      const pg = $('#pager');
      const i = Math.round(pg.scrollLeft / pg.clientWidth);
      if (i !== S.page) setPage(i);
    }, 60);
  }, { passive: true });
  window.addEventListener('resize', () => goPage(S.page, false));

  if (S.layout) render();
  setOnline(false);
  if (!S.host || !S.pin) settingsSheet(true);
  else refreshState();

  setInterval(() => { if (!document.hidden) refreshState(); }, $('#ambient').hidden ? 2000 : 10000);
  setInterval(() => { if (!document.hidden) refreshHealth(); }, 6000);
  setTimeout(refreshHealth, 1500);
  document.addEventListener('visibilitychange', () => { if (!document.hidden) { refreshState(); poke(); } });
  poke();
}

boot();
