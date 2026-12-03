/* Shared helpers for the deck pages (ui/deck-<page>.js, docs/DECK.md §3).
   Loaded after deck.js and before the pages. */
'use strict';

const fmtBytes = (b) => {
  if (b == null) return '–';
  const u = ['B', 'KB', 'MB', 'GB', 'TB'];
  let i = 0;
  while (b >= 1024 && i < u.length - 1) { b /= 1024; i++; }
  return `${b >= 100 || i === 0 ? Math.round(b) : b.toFixed(1)} ${u[i]}`;
};
const fmtRate = (bps) => (bps == null ? '–' : `${fmtBytes(bps)}/s`);
const fmtDur = (ms) => {
  if (ms == null) return '';
  const s = Math.max(0, Math.round(ms / 1000));
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, '0')}`;
};
const fmtUptime = (s) => {
  if (s == null) return '';
  const d = Math.floor(s / 86400), h = Math.floor((s % 86400) / 3600), m = Math.floor((s % 3600) / 60);
  return d ? `${d}d ${h}h` : h ? `${h}h ${m}m` : `${m}m`;
};

/** What to tell the person about a failed call. A missing permission names
    the command that grants it on the PC. */
function deckErrText(e) {
  if (e && GD.CODES && e.code === GD.CODES.forbidden) {
    const scope = e.data && e.data.scope;
    const dev = (DECK.hello && DECK.hello.device && DECK.hello.device.name) || 'this deck';
    return scope
      ? `This deck isn't allowed to do that. On the PC: glassdeck devices grant "${dev}" ${scope}`
      : "This deck isn't allowed to do that.";
  }
  return (e && e.message) || 'Something went wrong.';
}

/** A card that says why a page has nothing to show. */
function deckNote(title, text) {
  return `<div class="card deck-card deck-wide"><b class="c-title">${esc(title)}</b><p class="deck-p">${esc(text)}</p></div>`;
}

/** Subscribes to a topic on the current PC. onEnd(err) runs if the PC stops
    it or refuses it. Returns a function that stops it, safe to call at once. */
function deckSubscribe(topic, params, onData, onEnd = () => {}) {
  let stop = null, dead = false;
  GD.subscribe(DECK.host.id, topic, params || {}, (d) => { if (!dead) onData(d); }, (status, err) => {
    if (status === 'ended' && !dead) onEnd(err || null);
  }).then((s) => { if (dead) s(); else stop = s; }, (e) => { if (!dead) onEnd(e); });
  return () => { dead = true; if (stop) stop(); };
}

/** Makes a range input send its value while it's dragged: at most one call in
    flight, the latest value always sent last. Topic updates should skip an
    input while `deckDragging(input)`. */
function deckSlider(input, send) {
  let pending = null, busy = false;
  const paint = () => input.style.setProperty('--v', `${input.value}%`);
  const flush = async () => {
    if (busy || pending == null) return;
    const v = pending; pending = null; busy = true;
    try { await send(v); } catch (e) { toast(deckErrText(e), true); }
    busy = false;
    flush();
  };
  input.addEventListener('input', () => { paint(); pending = Number(input.value); flush(); });
  input.addEventListener('pointerdown', () => { input.dataset.drag = '1'; });
  const up = () => { setTimeout(() => { delete input.dataset.drag; }, 400); };
  input.addEventListener('pointerup', up);
  input.addEventListener('pointercancel', up);
  paint();
  return { set(v) { if (!deckDragging(input)) { input.value = v; paint(); } } };
}
const deckDragging = (input) => !!input.dataset.drag;

/** Downloads a blob token's file and returns an object URL for it, or null
    when this deck can't fetch files (the older server) or the fetch fails. */
async function deckBlobUrl(token) {
  if (!token || !token.path || typeof GD.getBlob !== 'function') return null;
  try {
    const { mime, bytes } = await GD.getBlob(DECK.host.id, token.path);
    return URL.createObjectURL(new Blob([bytes], { type: mime || 'application/octet-stream' }));
  } catch (e) {
    return null;
  }
}

/** A letter tile for something without an icon. */
function deckLetter(name, cls = 'deck-letter') {
  const ch = (String(name || '?').match(/[A-Za-z0-9]/) || ['?'])[0].toUpperCase();
  let h = 0;
  for (const c of String(name || '')) h = (h * 31 + c.charCodeAt(0)) % 360;
  return `<span class="${cls}" style="--h:${h}">${esc(ch)}</span>`;
}

/** A small line chart of 0–100 values. */
function deckSpark(values, cls = '') {
  if (!values.length) return `<svg class="deck-spark ${cls}" viewBox="0 0 100 30" preserveAspectRatio="none"></svg>`;
  const n = Math.max(values.length - 1, 1);
  const pts = values.map((v, i) => `${((i / n) * 100).toFixed(2)},${(30 - (Math.max(0, Math.min(100, v || 0)) * 0.28) - 1).toFixed(2)}`);
  return `<svg class="deck-spark ${cls}" viewBox="0 0 100 30" preserveAspectRatio="none">
    <polyline points="0,30 ${pts.join(' ')} 100,30" class="fill"/><polyline points="${pts.join(' ')}" class="line"/></svg>`;
}

/** Icons the deck pages need that app.js's SVG set doesn't have. */
const DECK_ICONS = {
  mic: '<svg viewBox="0 0 24 24"><path d="M12 14a3 3 0 0 0 3-3V5a3 3 0 0 0-6 0v6a3 3 0 0 0 3 3zm5.3-3a5.3 5.3 0 0 1-10.6 0H5a7 7 0 0 0 6 6.92V21h2v-3.08A7 7 0 0 0 19 11z"/></svg>',
  pause: '<svg viewBox="0 0 24 24"><path d="M6 5h4v14H6zm8 0h4v14h-4z"/></svg>',
  playOnly: '<svg viewBox="0 0 24 24"><path d="M8 5v14l11-7z"/></svg>',
  music: '<svg viewBox="0 0 24 24"><path d="M12 3v10.55A4 4 0 1 0 14 17V7h4V3z"/></svg>',
  apps: '<svg viewBox="0 0 24 24"><path d="M4 4h4v4H4zm6 0h4v4h-4zm6 0h4v4h-4zM4 10h4v4H4zm6 0h4v4h-4zm6 0h4v4h-4zM4 16h4v4H4zm6 0h4v4h-4zm6 0h4v4h-4z"/></svg>',
};
