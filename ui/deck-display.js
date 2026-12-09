/* Extra Display, the deck's side (docs/DISPLAY.md §4): this screen becomes
   another monitor of the PC. The PC streams H.264 over its own channel; we
   decode it with WebCodecs onto a canvas, draw the pointer ourselves, and
   send touch, pen, mouse, wheel and keys back as JSON.

   DeckDisplay knows nothing about transports or pages, so it can be fed
   recorded or mocked streams. The page at the bottom wires it to GD. */
'use strict';

const DISPLAY_MSG = { config: 1, key: 2, delta: 3, cursor: 4, bye: 5 };

class DeckDisplay {
  /** canvas: where frames go. cursor: an <img> positioned over it.
      send(obj): input and control messages to the PC.
      onState(state, why): 'waiting' (for a key frame), 'live', 'ended', 'failed'. */
  constructor({ canvas, cursor, send, onState = () => {} }) {
    Object.assign(this, { canvas, cursor, send, onState });
    this.ctx = canvas.getContext('2d', { alpha: false, desynchronized: true });
    this.config = null;
    this.decoder = null;
    this.needKey = true;
    this.failures = 0;
    this.stats = { decoded: 0, dropped: 0 };
    this.size = { w: 0, h: 0 };
    this.cursorAt = null;
    this.state = 'waiting';
    this.closed = false;
    this.arrivals = []; // {at, sent} of each frame in ms, by this screen's clock and the PC's
    this.statsTimer = setInterval(() => this.send(this.report()), 2000);
  }

  setState(s, why = '') {
    if (this.state === s && s !== 'failed') return;
    this.state = s;
    this.onState(s, why);
  }

  /** The 2-second stats the PC adapts its bitrate to. */
  report(now = DeckDisplay.now()) {
    this.arrivals = this.arrivals.filter((f) => now - f.at <= 2000);
    return {
      t: 'stats', decoded: this.stats.decoded, dropped: this.stats.dropped, rtt_ms: null,
      backlog: this.decoder ? this.decoder.decodeQueueSize || 0 : 0,
      travel_ms: DeckDisplay.unevenTravel(this.arrivals),
    };
  }

  /** How unevenly frames travelled: how much longer or shorter each one took
      than the one before it, on average, in ms (0 with fewer than 3 frames).
      When they were sent doesn't matter: the PC only sends one when its screen
      changes. Only differences count, so the two clocks needn't agree. */
  static unevenTravel(frames) {
    if (frames.length < 3) return 0;
    const took = frames.map((f) => f.at - f.sent);
    const diffs = took.slice(1).map((t, i) => Math.abs(t - took[i]));
    return +(diffs.reduce((a, d) => a + d, 0) / diffs.length).toFixed(1);
  }

  static now() { return typeof performance !== 'undefined' ? performance.now() : Date.now(); }

  /** One binary message from the PC. */
  feed(buf) {
    if (this.closed) return;
    const u = new Uint8Array(buf);
    if (!u.length) return;
    const body = u.subarray(1);
    switch (u[0]) {
      case DISPLAY_MSG.config: return this.configure(JSON.parse(new TextDecoder().decode(body)));
      case DISPLAY_MSG.key:
      case DISPLAY_MSG.delta: return this.frame(u[0] === DISPLAY_MSG.key, body);
      case DISPLAY_MSG.cursor: return this.moveCursor(JSON.parse(new TextDecoder().decode(body)));
      case DISPLAY_MSG.bye: {
        const why = JSON.parse(new TextDecoder().decode(body) || '{}').reason || 'The PC ended the display.';
        this.close();
        return this.setState('ended', why);
      }
      default: return undefined; // a newer PC: ignore what we don't know
    }
  }

  configure(cfg) {
    this.config = cfg;
    this.size = { w: cfg.width, h: cfg.height };
    this.canvas.width = cfg.width;
    this.canvas.height = cfg.height;
    this.newDecoder();
  }

  newDecoder() {
    if (this.decoder && this.decoder.state !== 'closed') { try { this.decoder.close(); } catch (e) { /* already gone */ } }
    const cfg = this.config;
    this.decoder = new VideoDecoder({
      output: (f) => this.draw(f),
      error: (e) => this.decodeFailed(e),
    });
    const c = { codec: cfg.codec, optimizeForLatency: true, codedWidth: cfg.width, codedHeight: cfg.height };
    if (cfg.description) c.description = Uint8Array.from(atob(cfg.description), (ch) => ch.charCodeAt(0));
    this.needKey = true;
    this.setState('waiting');
    // the GPU's decoder if it takes this stream, otherwise whatever works
    const dec = this.decoder;
    const hw = Object.assign({}, c, { hardwareAcceleration: 'prefer-hardware' });
    VideoDecoder.isConfigSupported(hw).then((r) => r.supported, () => false).then((ok) => {
      if (this.decoder !== dec || dec.state === 'closed') return;
      this.hardware = ok;
      dec.configure(ok ? hw : c);
      if (this.missedKey) { this.missedKey = false; this.send({ t: 'keyframe' }); }
    });
  }

  frame(isKey, body) {
    const ts = Number(new DataView(body.buffer, body.byteOffset, 8).getBigUint64(0)); // µs, when the PC sent it
    this.arrivals.push({ at: DeckDisplay.now(), sent: ts / 1000 });
    if (this.arrivals.length > 400) this.arrivals.splice(0, 200);
    if (!this.decoder || this.decoder.state !== 'configured') {
      this.stats.dropped++;
      if (isKey) { this.needKey = true; this.missedKey = true; } // still choosing a decoder: ask again once it's ready
      return;
    }
    if (this.needKey && !isKey) { this.stats.dropped++; return; }
    // falling behind: skip deltas, ask for a fresh key frame
    if (!isKey && this.decoder.decodeQueueSize > 3) {
      this.stats.dropped++;
      if (!this.needKey) { this.needKey = true; this.send({ t: 'keyframe' }); }
      return;
    }
    try {
      this.decoder.decode(new EncodedVideoChunk({ type: isKey ? 'key' : 'delta', timestamp: ts, data: body.subarray(8) }));
      if (isKey) this.needKey = false;
    } catch (e) { this.decodeFailed(e); }
  }

  draw(f) {
    this.stats.decoded++;
    if (this.closed) { f.close(); return; }
    this.ctx.drawImage(f, 0, 0, this.canvas.width, this.canvas.height);
    f.close();
    if (this.state !== 'live') { this.failures = 0; this.setState('live'); }
  }

  decodeFailed(e) {
    if (this.closed) return;
    this.failures++;
    if (this.failures >= 3) {
      this.close();
      this.setState('failed', `This deck couldn't show the picture (${e && e.message ? e.message : e}).`);
      return;
    }
    this.newDecoder();
    this.send({ t: 'keyframe' });
  }

  /** {x, y} in display pixels, visible, shape: {png (base64), hx, hy} when it changes. */
  moveCursor(c) {
    const img = this.cursor;
    if (!img) return;
    if (c.shape && c.shape.png) {
      img.src = 'data:image/png;base64,' + c.shape.png;
      img.dataset.hx = c.shape.hx || 0;
      img.dataset.hy = c.shape.hy || 0;
    }
    this.cursorAt = c;
    this.placeCursor();
  }

  placeCursor() {
    const img = this.cursor, c = this.cursorAt;
    if (!img || !c) return;
    const r = this.contentRect();
    img.hidden = !c.visible || !img.src || !r.width;
    if (img.hidden) return;
    const k = r.width / (this.size.w || 1);
    img.style.transform = `translate(${r.left + c.x * k - (+img.dataset.hx || 0) * k}px, ${r.top + c.y * k - (+img.dataset.hy || 0) * k}px) scale(${k})`;
  }

  /** Where the picture is on screen: the canvas is letterboxed (object-fit: contain). */
  contentRect() {
    const b = this.canvas.getBoundingClientRect();
    const w = this.size.w || b.width, h = this.size.h || b.height;
    const k = Math.min(b.width / w, b.height / h) || 0;
    return { left: b.left + (b.width - w * k) / 2, top: b.top + (b.height - h * k) / 2, width: w * k, height: h * k };
  }

  /** A client point as 0..1 of the display, or null outside the picture. */
  toDisplay(clientX, clientY) {
    const r = this.contentRect();
    if (!r.width) return null;
    const x = (clientX - r.left) / r.width, y = (clientY - r.top) / r.height;
    if (x < 0 || y < 0 || x > 1 || y > 1) return null;
    return { x: +x.toFixed(5), y: +y.toFixed(5) };
  }

  close() {
    if (this.closed) return;
    this.closed = true;
    clearInterval(this.statsTimer);
    if (this.decoder && this.decoder.state !== 'closed') { try { this.decoder.close(); } catch (e) { /* already gone */ } }
  }
}

// ------------------------------------------------------------- trackpad
/* Trackpad mode: the deck's touchscreen drives the PC's pointer like a
   laptop trackpad. One finger moves (relative), a tap clicks, tap-then-hold
   drags, two fingers scroll, a two-finger tap right-clicks. Input: touches
   in CSS px with a time; output: the same pointer/wheel messages a mouse
   sends. `size()` is the picture's size in CSS px.
   `relative` (the agent said relative_pointer): motion goes as `move`, which
   moves the PC's real pointer, so it runs on past the display's edge onto the
   other screens like a mouse. Without it (older agents) the pointer is an
   absolute spot on this display and stops at its edges. */
class DeckTrackpad {
  constructor({ send, size, speed = 1.6, relative = false }) {
    Object.assign(this, { send, size, speed, relative });
    this.at = { x: 0.5, y: 0.5 };
    this.touches = new Map(); // id -> {x, y, x0, y0, t0}
    this.held = 0;            // buttons held by a drag
    this.lastTap = -1e9;
    this.gesture = null;      // 'move' | 'drag' | 'scroll' | 'two'
    this.moved = 0;
    this.started = 0;
    this.scrollRest = { x: 0, y: 0 };
  }

  pointer(buttons) {
    if (this.relative) this.send({ t: 'move', buttons });
    else this.send({ t: 'pointer', x: +this.at.x.toFixed(5), y: +this.at.y.toFixed(5), buttons });
  }

  down(id, x, y, t) {
    this.touches.set(id, { x, y, x0: x, y0: y });
    if (this.touches.size === 1) {
      this.started = t; this.moved = 0;
      this.gesture = t - this.lastTap < DeckTrackpad.TAP_GAP ? 'drag' : 'move';
      if (this.gesture === 'drag') { this.held = 1; this.pointer(1); }
    } else if (this.touches.size === 2) {
      if (this.held) { this.held = 0; this.pointer(0); }
      this.gesture = 'two'; this.started = t; this.moved = 0;
    }
  }

  move(id, x, y) {
    const p = this.touches.get(id);
    if (!p) return;
    const dx = x - p.x, dy = y - p.y;
    p.x = x; p.y = y;
    this.moved += Math.hypot(dx, dy);
    if (this.touches.size === 1 && (this.gesture === 'move' || this.gesture === 'drag')) {
      const { w, h } = this.size();
      if (!w || !h) return;
      if (this.relative) {
        this.send({ t: 'move', dx: +((dx * this.speed) / w).toFixed(6), dy: +((dy * this.speed) / h).toFixed(6), buttons: this.held });
        return;
      }
      this.at.x = Math.min(1, Math.max(0, this.at.x + (dx * this.speed) / w));
      this.at.y = Math.min(1, Math.max(0, this.at.y + (dy * this.speed) / h));
      this.pointer(this.held);
    } else if (this.touches.size === 2) {
      // both fingers move together: scroll by half each finger's share
      if (this.moved > DeckTrackpad.SLOP) this.gesture = 'scroll';
      if (this.gesture === 'scroll') {
        this.scrollRest.x += -dx / 2; this.scrollRest.y += -dy / 2;
        const sx = Math.trunc(this.scrollRest.x), sy = Math.trunc(this.scrollRest.y);
        if (sx || sy) { this.scrollRest.x -= sx; this.scrollRest.y -= sy; this.send({ t: 'wheel', dx: sx * 2, dy: sy * 2 }); }
      }
    }
  }

  up(id, t) {
    if (!this.touches.delete(id)) return;
    const quick = t - this.started < DeckTrackpad.TAP_TIME && this.moved < DeckTrackpad.SLOP;
    if (this.gesture === 'two') {
      if (this.touches.size === 1 && quick) { this.pointer(2); this.pointer(0); this.gesture = 'done'; }
      return;
    }
    if (this.touches.size) return;
    if (this.gesture === 'drag') {
      this.held = 0;
      this.pointer(0); // after a quick touch, this ends a double tap's second click
      this.lastTap = -1e9;
    } else if (this.gesture === 'move' && quick) {
      this.pointer(1); this.pointer(0);
      this.lastTap = t;
    }
    this.gesture = null;
  }

  /** Lets go of anything held (mode switched off, display ended). */
  reset() {
    if (this.held) { this.held = 0; this.pointer(0); }
    this.touches.clear();
    this.gesture = null;
  }
}
DeckTrackpad.TAP_TIME = 220;  // ms: a touch shorter than this is a tap
DeckTrackpad.TAP_GAP = 300;   // ms: touching again this soon after a tap drags
DeckTrackpad.SLOP = 10;       // CSS px a tap may wander

// ------------------------------------------------------------- keyboard
/* The on-screen keyboard's logic. Modifiers are sticky: one tap applies to
   the next key only, a second tap locks it until tapped again. `press(code)`
   sends a key with whatever modifiers are on; `combo(codes)` sends a
   shortcut (modifiers first) as one chord. Codes are KeyboardEvent.code
   names, sent as evdev numbers from DISPLAY_KEYS. */
class DeckKeys {
  constructor({ send, onChange = () => {} }) {
    Object.assign(this, { send, onChange });
    this.mods = new Map(); // code -> 'once' | 'lock'
  }

  key(code, down) {
    const n = DISPLAY_KEYS[code];
    if (n) this.send({ t: 'key', code: n, down });
  }

  tapMod(code) {
    const now = this.mods.get(code);
    if (!now) this.mods.set(code, 'once');
    else if (now === 'once') this.mods.set(code, 'lock');
    else this.mods.delete(code);
    this.onChange();
  }

  press(code) {
    const held = [...this.mods.keys()];
    held.forEach((m) => this.key(m, true));
    this.key(code, true);
    this.key(code, false);
    held.slice().reverse().forEach((m) => this.key(m, false));
    for (const [m, how] of this.mods) if (how === 'once') this.mods.delete(m);
    if (held.length) this.onChange();
  }

  combo(codes) {
    codes.forEach((c) => this.key(c, true));
    codes.slice().reverse().forEach((c) => this.key(c, false));
  }
}
DeckKeys.MODS = [['ControlLeft', 'Ctrl'], ['AltLeft', 'Alt'], ['MetaLeft', 'Super'], ['ShiftLeft', 'Shift']];
DeckKeys.SHORTCUTS = [
  ['Copy', ['ControlLeft', 'KeyC']], ['Paste', ['ControlLeft', 'KeyV']], ['Cut', ['ControlLeft', 'KeyX']],
  ['Undo', ['ControlLeft', 'KeyZ']], ['Select all', ['ControlLeft', 'KeyA']], ['Save', ['ControlLeft', 'KeyS']],
  ['Switch app', ['AltLeft', 'Tab']], ['Close window', ['AltLeft', 'F4']], ['Activities', ['MetaLeft']],
];
DeckKeys.ROWS = [
  ['Escape', 'Digit1', 'Digit2', 'Digit3', 'Digit4', 'Digit5', 'Digit6', 'Digit7', 'Digit8', 'Digit9', 'Digit0', 'Minus', 'Equal', 'Backspace'],
  ['Tab', 'KeyQ', 'KeyW', 'KeyE', 'KeyR', 'KeyT', 'KeyY', 'KeyU', 'KeyI', 'KeyO', 'KeyP', 'BracketLeft', 'BracketRight', 'Backslash'],
  ['KeyA', 'KeyS', 'KeyD', 'KeyF', 'KeyG', 'KeyH', 'KeyJ', 'KeyK', 'KeyL', 'Semicolon', 'Quote', 'Enter'],
  ['KeyZ', 'KeyX', 'KeyC', 'KeyV', 'KeyB', 'KeyN', 'KeyM', 'Comma', 'Period', 'Slash', 'ArrowUp'],
  ['Space', 'ArrowLeft', 'ArrowDown', 'ArrowRight', 'Delete'],
];
/** What a key cap shows. */
function deckKeyLabel(code) {
  const named = { Escape: 'Esc', Backspace: '⌫', Tab: 'Tab', Enter: 'Enter', Space: 'Space', Delete: 'Del', Minus: '-', Equal: '=',
    BracketLeft: '[', BracketRight: ']', Backslash: '\\', Semicolon: ';', Quote: "'", Comma: ',', Period: '.', Slash: '/',
    ArrowUp: '↑', ArrowDown: '↓', ArrowLeft: '←', ArrowRight: '→' };
  return named[code] || code.replace(/^(Key|Digit)/, '');
}

/** The keyboard panel, inside the display overlay. -> { el, toggle(), stop() } */
function deckKeyboardPanel(wrap, d) {
  const el = document.createElement('div');
  el.className = 'vdisplay-kb';
  el.hidden = true;
  const keys = new DeckKeys({ send: (m) => d.send(m), onChange: () => mark() });
  el.innerHTML = `<div class="kb-row kb-short">${DeckKeys.MODS.map(([c, l]) => `<button type="button" data-mod="${c}">${l}</button>`).join('')}
      ${DeckKeys.SHORTCUTS.map(([l], i) => `<button type="button" data-short="${i}">${l}</button>`).join('')}</div>
    ${DeckKeys.ROWS.map((r) => `<div class="kb-row">${r.map((c) => `<button type="button" data-key="${c}" class="k-${c}">${esc(deckKeyLabel(c))}</button>`).join('')}</div>`).join('')}`;
  const mark = () => el.querySelectorAll('[data-mod]').forEach((b) => {
    const how = keys.mods.get(b.dataset.mod);
    b.classList.toggle('on', !!how);
    b.classList.toggle('lock', how === 'lock');
  });
  // the panel's own touches never reach the PC's screen
  ['pointerdown', 'pointermove', 'pointerup', 'pointercancel', 'wheel', 'contextmenu'].forEach((t) => el.addEventListener(t, (e) => e.stopPropagation()));
  el.addEventListener('click', (e) => {
    const b = e.target.closest('button');
    if (!b) return;
    if (b.dataset.mod) keys.tapMod(b.dataset.mod);
    else if (b.dataset.short) keys.combo(DeckKeys.SHORTCUTS[+b.dataset.short][1]);
    else if (b.dataset.key) keys.press(b.dataset.key);
  });
  wrap.appendChild(el);
  return {
    el,
    toggle() { el.hidden = !el.hidden; return !el.hidden; },
    stop() { keys.mods.clear(); el.remove(); },
  };
}

// ---------------------------------------------------------------- input
// KeyboardEvent.code → Linux evdev keycode, for a keyboard on the deck.
const DISPLAY_KEYS = (() => {
  const m = { Escape: 1, Minus: 12, Equal: 13, Backspace: 14, Tab: 15, BracketLeft: 26, BracketRight: 27, Enter: 28, ControlLeft: 29,
    Semicolon: 39, Quote: 40, Backquote: 41, ShiftLeft: 42, Backslash: 43, Comma: 51, Period: 52, Slash: 53, ShiftRight: 54,
    AltLeft: 56, Space: 57, CapsLock: 58, ControlRight: 97, AltRight: 100, Home: 102, ArrowUp: 103, PageUp: 104, ArrowLeft: 105,
    ArrowRight: 106, End: 107, ArrowDown: 108, PageDown: 109, Insert: 110, Delete: 111, MetaLeft: 125, MetaRight: 126 };
  ['1234567890', 'QWERTYUIOP', 'ASDFGHJKL', 'ZXCVBNM'].forEach((row, i) => {
    const start = [2, 16, 30, 44][i];
    [...row].forEach((ch, j) => { m[/\d/.test(ch) ? 'Digit' + ch : 'Key' + ch] = start + j; });
  });
  for (let i = 1; i <= 10; i++) m['F' + i] = 58 + i;
  m.F11 = 87; m.F12 = 88;
  return m;
})();

/** Sends touch, pen, mouse, wheel and keys over `d.send`. -> a function that stops it. */
function deckDisplayInput(el, d, { onHoldEsc, trackpad = () => null } = {}) {
  let pending = null; // the latest move, sent once per frame
  let raf = 0;
  const flush = () => { raf = 0; if (pending) { d.send(pending); pending = null; } };
  const queue = (m) => { pending = m; if (!raf) raf = requestAnimationFrame(flush); };
  const now = (m) => { if (pending) flush(); d.send(m); };

  const down = (e) => {
    const p = d.toDisplay(e.clientX, e.clientY);
    if (!p) return;
    e.preventDefault();
    try { el.setPointerCapture(e.pointerId); } catch (err) { /* a pointer the browser no longer tracks */ }
    const tp = e.pointerType === 'touch' && trackpad();
    if (tp) { if (pending) flush(); return tp.down(e.pointerId, e.clientX, e.clientY, e.timeStamp); }
    if (e.pointerType === 'touch') now({ t: 'touch', id: e.pointerId, phase: 'down', ...p });
    else now({ t: 'pointer', ...p, buttons: e.buttons });
  };
  const move = (e) => {
    const tp = e.pointerType === 'touch' && trackpad();
    if (tp) return tp.move(e.pointerId, e.clientX, e.clientY);
    const p = d.toDisplay(e.clientX, e.clientY);
    if (!p) return;
    if (e.pointerType === 'touch') { if (e.buttons) queue({ t: 'touch', id: e.pointerId, phase: 'move', ...p }); }
    else queue({ t: 'pointer', ...p, buttons: e.buttons });
  };
  const up = (e) => {
    const tp = e.pointerType === 'touch' && trackpad();
    if (tp) return tp.up(e.pointerId, e.timeStamp);
    const p = d.toDisplay(e.clientX, e.clientY) || { x: 0, y: 0 };
    if (e.pointerType === 'touch') now({ t: 'touch', id: e.pointerId, phase: e.type === 'pointercancel' ? 'cancel' : 'up', ...p });
    else now({ t: 'pointer', ...p, buttons: e.buttons });
  };
  const wheel = (e) => {
    e.preventDefault();
    const k = e.deltaMode === 1 ? 16 : e.deltaMode === 2 ? 400 : 1;
    now({ t: 'wheel', dx: Math.round(e.deltaX * k), dy: Math.round(e.deltaY * k) });
  };
  // Esc goes to the PC; holding it for 2 s ends the display instead.
  let held = null;
  const keydown = (e) => {
    const code = DISPLAY_KEYS[e.code];
    e.preventDefault();
    e.stopImmediatePropagation();
    if (e.key === 'Escape' && !e.repeat && onHoldEsc) held = setTimeout(() => { held = null; onHoldEsc(); }, 2000);
    if (code && !e.repeat) now({ t: 'key', code, down: true });
  };
  const keyup = (e) => {
    const code = DISPLAY_KEYS[e.code];
    e.preventDefault();
    e.stopImmediatePropagation();
    if (e.key === 'Escape' && held) { clearTimeout(held); held = null; }
    if (code) now({ t: 'key', code, down: false });
  };
  const noMenu = (e) => e.preventDefault();
  const onResize = () => d.placeCursor();

  el.addEventListener('pointerdown', down);
  el.addEventListener('pointermove', move);
  el.addEventListener('pointerup', up);
  el.addEventListener('pointercancel', up);
  el.addEventListener('wheel', wheel, { passive: false });
  el.addEventListener('contextmenu', noMenu);
  window.addEventListener('keydown', keydown, true);
  window.addEventListener('keyup', keyup, true);
  window.addEventListener('resize', onResize);
  return () => {
    if (raf) cancelAnimationFrame(raf);
    clearTimeout(held);
    el.removeEventListener('pointerdown', down);
    el.removeEventListener('pointermove', move);
    el.removeEventListener('pointerup', up);
    el.removeEventListener('pointercancel', up);
    el.removeEventListener('wheel', wheel);
    el.removeEventListener('contextmenu', noMenu);
    window.removeEventListener('keydown', keydown, true);
    window.removeEventListener('keyup', keyup, true);
    window.removeEventListener('resize', onResize);
  };
}

// ----------------------------------------------------------------- page
/** This screen's size in physical pixels, which is what the PC's monitor gets. */
function deckDisplaySize(k = 1) {
  const dpr = window.devicePixelRatio || 1;
  const even = (n) => Math.max(2, Math.round(n / 2) * 2); // H.264 wants even sizes
  return { width: Math.min(3840, even(screen.width * dpr * k)), height: Math.min(2160, even(screen.height * dpr * k)), scale: +(dpr * k).toFixed(2) };
}

/* Quality presets. Resolution scales this screen's own size (so the picture
   always fills it); the smoothness presets cap frame rate and bitrate, and
   the PC adapts the bitrate below that cap from the deck's stats. */
const DISPLAY_RES = [[1, 'Full sharpness'], [0.75, 'Three quarters'], [0.5, 'Half (lightest)']];
const DISPLAY_QUALITY = {
  auto: { label: 'Adapts to the Wi-Fi (best)', max_fps: 60 },
  sharp: { label: 'Sharp text, 60 fps', max_fps: 60, max_kbps: 20000 },
  steady: { label: 'Weak Wi-Fi: 30 fps, lighter', max_fps: 30, max_kbps: 5000 },
};
function deckDisplayParams() {
  const res = DISPLAY_RES.find(([k]) => k === store.get('displayRes', 1)) ? store.get('displayRes', 1) : 1;
  const q = DISPLAY_QUALITY[store.get('displayQuality', 'auto')] || DISPLAY_QUALITY.auto;
  const p = Object.assign(deckDisplaySize(res), { max_fps: q.max_fps });
  if (q.max_kbps) p.max_kbps = q.max_kbps;
  return p;
}

let deckDisplayOn = null;

/** Starts the display and shows it full screen. Ends with endDeckDisplay(). */
async function startDeckDisplay() {
  if (deckDisplayOn || !DECK.host) return;
  const host = DECK.host;
  const size = deckDisplayParams();
  const side = store.get('displaySide', 'left');
  const r = await deckCall('display.start', Object.assign({ side }, size), { title: 'Use this screen as a monitor?', text: `${host.name} gets an extra ${size.width}×${size.height} monitor on this screen.`, ok: 'Start' });
  if (!r) return;
  const wrap = document.createElement('div');
  wrap.className = 'vdisplay';
  wrap.innerHTML = `<canvas></canvas><img class="vdisplay-cursor" alt="" hidden>
    <div class="vdisplay-msg" data-msg><span class="deck-spin"></span><span data-why>Starting the display…</span></div>
    <div class="vdisplay-tools"><button type="button" data-pad aria-pressed="false" title="Use the screen like a laptop trackpad">Trackpad</button><button type="button" data-kb aria-pressed="false" title="On-screen keyboard and shortcuts">Keyboard</button></div>
    <button class="vdisplay-end" type="button" data-end title="Hold to disconnect">Hold to disconnect</button>`;
  document.body.appendChild(wrap);
  const msg = (text, spin) => {
    wrap.querySelector('[data-msg]').hidden = !text;
    wrap.querySelector('[data-why]').textContent = text || '';
    wrap.querySelector('[data-msg] .deck-spin').hidden = !spin;
  };
  const on = { host, id: r.id, wrap, stream: null, d: null, stopInput: null };
  deckDisplayOn = on;
  let stream = null;
  const d = new DeckDisplay({
    canvas: wrap.querySelector('canvas'),
    cursor: wrap.querySelector('.vdisplay-cursor'),
    send: (m) => { if (stream) stream.send(m).catch(() => {}); },
    onState: (s, why) => {
      if (s === 'live') msg('');
      else if (s === 'waiting') msg('Waiting for the picture…', true);
      else endDeckDisplay(why);
    },
  });
  on.d = d;
  const pad = new DeckTrackpad({ send: (m) => d.send(m), size: () => { const c = d.contentRect(); return { w: c.width, h: c.height }; }, relative: !!r.relative_pointer });
  let padOn = store.get('displayTrackpad', false);
  const padBtn = wrap.querySelector('[data-pad]');
  const markPad = () => { padBtn.setAttribute('aria-pressed', String(padOn)); padBtn.classList.toggle('on', padOn); };
  markPad();
  padBtn.addEventListener('pointerdown', (e) => e.stopPropagation());
  padBtn.addEventListener('click', (e) => {
    e.stopPropagation();
    padOn = !padOn; pad.reset(); store.set('displayTrackpad', padOn); markPad();
  });
  const kb = deckKeyboardPanel(wrap, d);
  const kbBtn = wrap.querySelector('[data-kb]');
  kbBtn.addEventListener('pointerdown', (e) => e.stopPropagation());
  kbBtn.addEventListener('click', (e) => {
    e.stopPropagation();
    const shown = kb.toggle();
    kbBtn.classList.toggle('on', shown); kbBtn.setAttribute('aria-pressed', String(shown));
  });
  on.stopKb = () => kb.stop();
  on.stopInput = deckDisplayInput(wrap, d, { onHoldEsc: () => endDeckDisplay(), trackpad: () => (padOn ? pad : null) });
  // the corner button ends it after a 1 s press, so a stray touch doesn't
  let hold = null;
  const end = wrap.querySelector('[data-end]');
  end.addEventListener('pointerdown', (e) => { e.stopPropagation(); hold = setTimeout(() => endDeckDisplay(), 1000); end.classList.add('holding'); });
  ['pointerup', 'pointerleave', 'pointercancel'].forEach((t) => end.addEventListener(t, (e) => { e.stopPropagation(); clearTimeout(hold); end.classList.remove('holding'); }));
  try {
    stream = await GD.openStream(host.id, r.stream.path, (buf) => d.feed(buf), (err) => {
      if (deckDisplayOn === on) endDeckDisplay(err ? err.message : 'The display stream closed.');
    });
    on.stream = stream;
    if (deckDisplayOn !== on) stream.close();
  } catch (e) {
    endDeckDisplay(e.message);
  }
}

/** Stops the display on both sides. `why` is shown if it ended by itself. */
async function endDeckDisplay(why = '') {
  const on = deckDisplayOn;
  if (!on) return;
  deckDisplayOn = null;
  on.stopInput();
  if (on.stopKb) on.stopKb();
  on.d.close();
  if (on.stream) on.stream.close();
  on.wrap.remove();
  GD.call(on.host.id, 'display.stop', { id: on.id }).catch(() => {}); // the PC also stops it when the stream ends
  if (why) toast(why, true);
}

if (typeof deckPage === 'function') {
  deckPage({
    id: 'display',
    label: 'Extra display',
    parent: 'displays',
    icon: SVG.monitor,
    cap: 'display.virtual',
    showUnsupported: true, // say why there's no Extra Display (KDE, Sway, X11...)
    order: 15,
    render(sec) {
      const cap = deckCap('display.virtual') || {};
      const size = deckDisplaySize();
      const decodes = typeof VideoDecoder === 'function';
      sec.innerHTML = `<div class="card deck-card">
        <h3>Use this screen as a monitor</h3>
        <p class="hint">${esc(DECK.host ? DECK.host.name : 'The PC')} gets an extra ${size.width}×${size.height} monitor here. Drag windows onto it, and touch or use the pen on it like the PC's own screen.</p>
        ${cap.status === 'unsupported' ? `<p class="deck-err">${esc(cap.note || 'This PC can\'t make an extra display.')}</p>` : ''}
        ${cap.status === 'needs_setup' || cap.status === 'degraded' ? `<p class="hint">${esc(cap.note || '')}</p>` : ''}
        ${decodes ? '' : '<p class="deck-err">This deck can\'t decode video (no WebCodecs).</p>'}
        <label class="mon-f"><span>Sharpness</span><select data-res ${cap.status === 'unsupported' ? 'disabled' : ''}>
          ${DISPLAY_RES.map(([k, l]) => { const z = deckDisplaySize(k); return `<option value="${k}" ${store.get('displayRes', 1) === k ? 'selected' : ''}>${l} (${z.width}×${z.height})</option>`; }).join('')}</select></label>
        <label class="mon-f"><span>Smoothness</span><select data-quality ${cap.status === 'unsupported' ? 'disabled' : ''}>
          ${Object.entries(DISPLAY_QUALITY).map(([k, q]) => `<option value="${k}" ${store.get('displayQuality', 'auto') === k ? 'selected' : ''}>${q.label}</option>`).join('')}</select></label>
        <label class="mon-f"><span>Put it</span><select data-side ${cap.status === 'unsupported' ? 'disabled' : ''}>
          ${[['left', 'Left of the main screen'], ['right', 'Right of the main screen'], ['above', 'Above the main screen'], ['below', 'Below the main screen']]
            .map(([v, l]) => `<option value="${v}" ${store.get('displaySide', 'left') === v ? 'selected' : ''}>${l}</option>`).join('')}</select></label>
        <p class="hint">The PC's other screens keep their places, rotation and scale.</p>
        <div class="row"><button class="btn" type="button" data-start ${decodes && cap.status !== 'needs_setup' && cap.status !== 'unsupported' ? '' : 'disabled'}>Start</button></div>
        <p class="hint">To stop, hold the button in the corner for a second, or hold Esc for 2 seconds.</p>
        <p class="hint">Close it this way, not in the PC's display settings: switching the extra screen off there can crash the PC's desktop.</p></div>`;
      sec.querySelector('[data-side]').addEventListener('change', (e) => store.set('displaySide', e.target.value));
      sec.querySelector('[data-res]').addEventListener('change', (e) => store.set('displayRes', +e.target.value));
      sec.querySelector('[data-quality]').addEventListener('change', (e) => store.set('displayQuality', e.target.value));
      sec.querySelector('[data-start]').addEventListener('click', () => startDeckDisplay().catch((e) => toast(e.message, true)));
      return () => {};
    },
  });
}

if (typeof module !== 'undefined') module.exports = { DeckDisplay, DISPLAY_MSG, DISPLAY_KEYS };
