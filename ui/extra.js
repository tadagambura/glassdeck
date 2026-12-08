'use strict';
// Extra Display: the tablet as another monitor of the PC. This is only the
// way in, a button on the Displays page; the display itself is the Android
// app's DisplayActivity. The button needs both: an app that can show it, and a
// PC that has GET /display. Uses app.js's helpers: S, N, SVG, api, base,
// store, esc, attachPress, openSheet, closeSheet, onDisplaysPage, pcLabel.

const EXTRA = { info: null, askedAt: 0, host: '' };
// part of the tablet's own resolution -> what it means to him
const EXTRA_SIZES = [[0.5, 'Bigger text'], [0.75, 'Normal'], [1, 'Sharpest']];
const extraCan = () => !!(N && N.extraDisplay);

/** Called by buildDisplays with the fresh page. */
function extraButton(sec) {
  if (!extraCan()) return;
  const b = document.createElement('button');
  b.className = 'dclose'; // Close all's look, on the other side
  b.style.right = 'auto';
  b.style.left = '12px';
  b.dataset.extra = '';
  b.hidden = true;
  b.innerHTML = `${SVG.monitor}<span>Use tablet as a screen</span>`;
  attachPress(b, { scale: false, tap: extraSheet });
  sec.querySelector('.dbox').appendChild(b);
  extraShow();
}

function extraShow() {
  const b = document.querySelector('.displays-page [data-extra]');
  if (b) b.hidden = !EXTRA.info || EXTRA.host !== S.host;
}

/** Called each time the Displays page refreshes; asks the PC now and then. */
async function extraCheck() {
  if (!extraCan() || !S.online || !onDisplaysPage()) return;
  if (EXTRA.host === S.host && Date.now() - EXTRA.askedAt < 15000) return;
  const host = S.host;
  EXTRA.host = host;
  EXTRA.askedAt = Date.now();
  try {
    const info = await api('/display', { timeout: 5000 });
    if (EXTRA.host === host) EXTRA.info = info;
  } catch (e) {
    if (e.status === 404 && EXTRA.host === host) EXTRA.info = null; // an older GlassDeck on the PC
  }
  extraShow();
}

function extraSize(k) {
  const dpr = window.devicePixelRatio || 1;
  const a = screen.width * dpr * k, b = screen.height * dpr * k;
  const even = (n) => Math.round(n / 2) * 2;
  return `${even(Math.max(a, b))}×${even(Math.min(a, b))}`;
}

function extraSheet() {
  const info = EXTRA.info;
  if (!info) return;
  if (!info.supported) {
    openSheet(`<h2>Use tablet as a screen</h2><p class="sub">${esc(info.reason || `${pcLabel()} can't do this yet.`)}</p>
      <div class="row"><button class="btn ghost" data-close>Close</button></div>`);
    return;
  }
  let scale = store.get('extraScale', 0.75);
  if (!EXTRA_SIZES.some(([k]) => k === scale)) scale = 0.75;
  const s = openSheet(`<h2>Use tablet as a screen</h2>
    <p class="sub">${esc(pcLabel())} gets one more monitor, right here. Drag windows onto it, and touch them.</p>
    <label>Size</label>
    <div class="chips" data-sizes>${EXTRA_SIZES.map(([k, l]) => `<button type="button" data-k="${k}" class="${k === scale ? 'on' : ''}">${l} · ${extraSize(k)}</button>`).join('')}</div>
    <div class="row"><button class="btn" data-go>Start</button><button class="btn ghost" data-close>Cancel</button></div>
    <p class="sub">To stop, tap the small line at the top of the screen, then Stop. Or press Back twice.</p>`);
  s.querySelectorAll('[data-k]').forEach((b) => b.addEventListener('click', () => {
    scale = +b.dataset.k;
    store.set('extraScale', scale);
    s.querySelectorAll('[data-k]').forEach((x) => x.classList.toggle('on', x === b));
  }));
  s.querySelector('[data-go]').addEventListener('click', () => {
    closeSheet();
    N.extraDisplay(base(), S.pin, pcLabel(), scale);
  });
}
