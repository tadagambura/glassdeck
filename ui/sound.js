'use strict';
// Sound page: the PC's mixer (left) and a soundboard that plays on the PC
// (right). Uses app.js's helpers: S, api, esc, toast, haptic, attachPress,
// openSheet, closeSheet, openMenu, confirmSheet, base, iconUrl, pcLabel.

const SND_ICON = {
  speaker: '<svg viewBox="0 0 24 24"><path d="M3 9v6h4l5 5V4L7 9H3Zm13.5 3A4.5 4.5 0 0 0 14 8v8a4.5 4.5 0 0 0 2.5-4ZM14 3.2v2.1a7 7 0 0 1 0 13.4v2.1a9 9 0 0 0 0-17.6Z"/></svg>',
  speakerOff: '<svg viewBox="0 0 24 24"><path d="M16.5 12A4.5 4.5 0 0 0 14 8v2.2l2.5 2.5V12Zm2.5 0c0 .9-.2 1.8-.5 2.6l1.5 1.5A9 9 0 0 0 14 3.2v2.1a7 7 0 0 1 5 6.7ZM4.3 3 3 4.3 7.7 9H3v6h4l5 5v-6.7l4.3 4.3a7 7 0 0 1-2.3 1.2v2.1a9 9 0 0 0 3.7-1.8l2 2 1.3-1.3-9-9L4.3 3ZM12 4 9.9 6.1 12 8.2V4Z"/></svg>',
  mic: '<svg viewBox="0 0 24 24"><path d="M12 14a3 3 0 0 0 3-3V5a3 3 0 0 0-6 0v6a3 3 0 0 0 3 3Zm5.3-3A5.3 5.3 0 0 1 12 16.1 5.3 5.3 0 0 1 6.7 11H5a7 7 0 0 0 6 6.7V21h2v-3.3a7 7 0 0 0 6-6.7h-1.7Z"/></svg>',
  micOff: '<svg viewBox="0 0 24 24"><path d="M19 11h-1.7c0 .7-.2 1.4-.4 2l1.2 1.2c.6-.9.9-2 .9-3.2Zm-4 .2V5a3 3 0 0 0-5.9-.6L15 10.2v1ZM4.3 3 3 4.3l6 6v.7a3 3 0 0 0 3 3l.7-.1 1.6 1.6A5.3 5.3 0 0 1 6.7 11H5a7 7 0 0 0 6 6.7V21h2v-3.3c.9-.1 1.8-.4 2.6-.9l4.2 4.2 1.3-1.3L4.3 3Z"/></svg>',
  plus: '<svg viewBox="0 0 24 24"><path d="M19 13h-6v6h-2v-6H5v-2h6V5h2v6h6v2Z"/></svg>',
  stop: '<svg viewBox="0 0 24 24"><path d="M6 6h12v12H6z"/></svg>',
  folder: '<svg viewBox="0 0 24 24"><path d="M10 4H4a2 2 0 0 0-2 2v12a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2V8a2 2 0 0 0-2-2h-8l-2-2Z"/></svg>',
  globe: '<svg viewBox="0 0 24 24"><path d="M12 2a10 10 0 1 0 0 20 10 10 0 0 0 0-20Zm6.9 6h-3a15.7 15.7 0 0 0-1.3-3.6A8 8 0 0 1 18.9 8ZM12 4c.8 1.2 1.5 2.5 1.9 4h-3.8c.4-1.4 1.1-2.8 1.9-4ZM4.3 14a8.2 8.2 0 0 1 0-4h3.4a16.5 16.5 0 0 0 0 4H4.3Zm.8 2h3c.3 1.3.8 2.5 1.3 3.6A8 8 0 0 1 5.1 16Zm3-8h-3a8 8 0 0 1 4.3-3.6C7.9 5.5 7.4 6.7 8.1 8ZM12 20c-.8-1.2-1.5-2.5-1.9-4h3.8c-.4 1.4-1.1 2.8-1.9 4Zm2.3-6H9.7a14.7 14.7 0 0 1 0-4h4.6a14.7 14.7 0 0 1 0 4Zm.3 5.6c.5-1.1 1-2.3 1.3-3.6h3a8 8 0 0 1-4.3 3.6Zm1.8-5.6a16.5 16.5 0 0 0 0-4h3.4a8.2 8.2 0 0 1 0 4h-3.4Z"/></svg>',
  upload: '<svg viewBox="0 0 24 24"><path d="M9 16h6v-6h4l-7-7-7 7h4v6Zm-4 2h14v2H5v-2Z"/></svg>',
};

// Where the + button sends him to find sounds. Their download buttons are
// caught by the app and sent straight to the PC.
const SOUND_SITES = [
  { name: 'Myinstants', what: 'Meme buttons and sound effects', url: 'https://www.myinstants.com/en/index/gb/' },
  { name: 'Pixabay', what: 'Free sound effects and music', url: 'https://pixabay.com/sound-effects/' },
];
const PAD_COLORS = ['', '#5865f2', '#23a55a', '#ffb689', '#ff6b6b', '#c77dff', '#3ec6e0', '#f5d547'];
const SOUND_MAX = 8 * 1024 * 1024;

const SND = { list: null, mixer: null, held: {}, sent: {}, timer: 0, tick: 0 };

function soundPage() { return document.querySelector('.page[data-kind="sound"]'); }
function soundVisible() { const p = pagesOf()[S.page]; return !!p && p.kind === 'sound' && S.online; }

function buildSound(sec) {
  sec.innerHTML = `
    <div class="snd panel-mixer">
      <div class="snd-head"><h3>Mixer</h3>
        <div class="devs">
          <button class="chip" type="button" data-dev="0">${SND_ICON.speaker}<span>Output</span></button>
          <button class="chip" type="button" data-dev="1">${SND_ICON.mic}<span>Mic</span></button>
        </div>
      </div>
      <div class="mix-rows"><div class="hint">Loading…</div></div>
    </div>
    <div class="snd panel-board">
      <div class="snd-head"><h3>Soundboard</h3>
        <div class="bctl">
          <label class="bvol" title="Soundboard volume">${SND_ICON.speaker}<input type="range" min="0" max="100" step="1" data-bvol></label>
          <button class="chip" type="button" data-stopall>${SND_ICON.stop}<span>Stop</span></button>
        </div>
      </div>
      <div class="pads"><div class="hint">Loading…</div></div>
    </div>`;
  sec.querySelectorAll('.snd').forEach((p) => p.classList.add('glass', 'card'));
  sec.querySelectorAll('[data-dev]').forEach((b) => attachPress(b, { scale: false, tap: () => deviceMenu(b, +b.dataset.dev) }));
  attachPress(sec.querySelector('[data-stopall]'), { scale: false, tap: () => soundOp({ op: 'stop' }) });
  const bv = sec.querySelector('[data-bvol]');
  bv.addEventListener('pointerdown', (e) => e.stopPropagation());
  bv.addEventListener('input', () => { bv.style.setProperty('--v', bv.value + '%'); SND.held.board = Date.now(); throttled('board', () => soundOp({ op: 'volume', value: +bv.value }, true)); });
  bv.addEventListener('change', () => soundOp({ op: 'volume', value: +bv.value }, true));
  if (SND.list) drawPads();
  if (SND.mixer) drawMixer();
  if (!SND.timer) SND.timer = setInterval(soundTick, 500);
  // five pages don't fit in the top bar with every label showing
  const tabs = document.getElementById('tabs');
  if (tabs) tabs.classList.toggle('many', pagesOf().length > 4);
}

// Every half second while the page is showing: pads light up from the
// state poll; the mixer refreshes every 1.5 s, the sound list every 5 s.
function soundTick() {
  if (!soundVisible()) return;
  SND.tick++;
  if (SND.tick % 3 === 1) loadMixer();
  if (!SND.list || SND.tick % 10 === 1) loadSounds();
  markPlaying();
}

async function loadSounds() {
  try { SND.list = await api('/sounds'); drawPads(); } catch (e) { /* the offline bar says why */ }
}
async function loadMixer() {
  if (SND.busyMix) return;
  SND.busyMix = true;
  try { SND.mixer = await api('/mixer'); drawMixer(); } catch (e) { /* ignore */ } finally { SND.busyMix = false; }
}

// Sliders send while they move, at most every 120 ms, and ignore the PC's
// numbers for a moment after, so the thumb doesn't jump back.
function throttled(key, fn) {
  const now = Date.now();
  clearTimeout(SND.sent[key + 't']);
  if (now - (SND.sent[key] || 0) > 120) { SND.sent[key] = now; fn(); }
  else SND.sent[key + 't'] = setTimeout(() => { SND.sent[key] = Date.now(); fn(); }, 120);
}
const isHeld = (key) => Date.now() - (SND.held[key] || 0) < 1500;

// ---------------------------------------------------------------- mixer
function drawMixer() {
  const sec = soundPage();
  const m = SND.mixer;
  if (!sec || !m) return;
  const box = sec.querySelector('.mix-rows');
  if (!m.ok) { box.innerHTML = `<div class="hint">${esc(m.error || "Can't read the PC's sound settings.")}</div>`; return; }
  const rows = [];
  if (m.output && m.output.volume != null) rows.push({ key: 'out', flow: 0, name: 'Speakers', sub: (m.output.devices.find((d) => d.default) || {}).name, volume: m.output.volume, muted: m.output.muted, icon: SND_ICON.speaker, off: SND_ICON.speakerOff, main: true });
  if (m.input && m.input.volume != null) rows.push({ key: 'in', flow: 1, name: 'Microphone', sub: (m.input.devices.find((d) => d.default) || {}).name, volume: m.input.volume, muted: m.input.muted, icon: SND_ICON.mic, off: SND_ICON.micOff, main: true });
  (m.apps || []).forEach((a) => rows.push({ key: 'app:' + a.key, app: a.key, name: a.name, volume: a.volume, muted: a.muted, active: a.active }));

  // keep the rows that are still there (a slider may be under his finger)
  const want = rows.map((r) => r.key).join('|');
  if (box.dataset.keys !== want) {
    box.dataset.keys = want;
    box.innerHTML = rows.length ? '' : '<div class="hint">No sound devices.</div>';
    rows.forEach((r, i) => {
      if (i === 2 || (i > 0 && !r.main && rows[i - 1].main)) box.insertAdjacentHTML('beforeend', '<div class="mix-sep"></div>');
      box.appendChild(mixRow(r));
    });
  }
  rows.forEach((r) => {
    const el = box.querySelector(`[data-key="${CSS.escape(r.key)}"]`);
    if (!el) return;
    el.classList.toggle('muted', !!r.muted);
    el.classList.toggle('live', !!r.active);
    const mb = el.querySelector('.mute');
    mb.innerHTML = r.muted ? (r.off || SND_ICON.speakerOff) : (r.icon || SND_ICON.speaker);
    mb.setAttribute('aria-label', r.muted ? `Unmute ${r.name}` : `Mute ${r.name}`);
    if (r.sub) el.querySelector('.sub').textContent = r.sub;
    if (!isHeld(r.key)) {
      el.querySelector('input').value = r.volume;
      el.querySelector('.val').textContent = r.volume;
      el.style.setProperty('--v', r.volume + '%');
    }
  });
  const chip = (flow, side) => {
    const b = sec.querySelector(`[data-dev="${flow}"] span`);
    const d = side && side.devices.find((x) => x.default);
    b.textContent = d ? shortDevice(d.name) : (flow ? 'No mic' : 'No output');
  };
  chip(0, m.output); chip(1, m.input);
}

// "Speakers (Realtek(R) Audio)" -> "Speakers"; "Headset (HyperX Cloud II)" stays useful
function shortDevice(n) {
  const m = /^(.*?)\s*\((.*)\)$/.exec(n || '');
  if (!m) return n;
  return /^(speakers|headphones|microphone|headset|line)$/i.test(m[1]) && !/realtek|high definition|nvidia|amd/i.test(m[2]) ? m[2] : m[1];
}

function mixRow(r) {
  const el = document.createElement('div');
  el.className = 'mix' + (r.main ? ' main' : '');
  el.dataset.key = r.key;
  const icon = r.main ? `<span class="mic">${r.icon}</span>`
    : r.app === 'system' ? `<span class="mic">${SND_ICON.speaker}</span>`
      : `<img class="mic" alt="" src="${iconUrl('proc=' + encodeURIComponent(r.app))}">`;
  el.innerHTML = `${icon}<div class="who"><b>${esc(r.name)}</b><span class="sub">${esc(r.sub || '')}</span></div>
    <input type="range" min="0" max="100" step="1" value="${r.volume}" aria-label="${esc(r.name)} volume">
    <span class="val">${r.volume}</span><button class="mute round" type="button"></button>`;
  const img = el.querySelector('img.mic');
  if (img) img.addEventListener('error', () => {
    const l = document.createElement('span');
    l.className = 'mic letter';
    l.textContent = (r.name || '?')[0].toUpperCase();
    img.replaceWith(l);
  });
  const input = el.querySelector('input');
  input.addEventListener('pointerdown', (e) => e.stopPropagation());
  const send = () => mixerOp(r.app ? { op: 'appvolume', key: r.app, value: +input.value } : { op: 'volume', flow: r.flow, value: +input.value });
  input.addEventListener('input', () => {
    SND.held[r.key] = Date.now();
    el.querySelector('.val').textContent = input.value;
    el.style.setProperty('--v', input.value + '%');
    throttled(r.key, send);
  });
  input.addEventListener('change', () => { SND.held[r.key] = Date.now(); send(); });
  attachPress(el.querySelector('.mute'), { scale: false, tap: () => {
    const muted = !el.classList.contains('muted');
    el.classList.toggle('muted', muted);
    SND.held[r.key] = Date.now();
    mixerOp(r.app ? { op: 'appmute', key: r.app, value: muted } : { op: 'mute', flow: r.flow, value: muted });
  } });
  return el;
}

async function mixerOp(body) {
  try {
    const r = await api('/mixer', { method: 'POST', body });
    if (r.message) toast(r.message);
    if (body.op === 'device' && r.mixer) { SND.mixer = r.mixer; drawMixer(); }
  } catch (e) { toast(e.message, true); loadMixer(); }
}

function deviceMenu(anchor, flow) {
  const side = SND.mixer && (flow ? SND.mixer.input : SND.mixer.output);
  const devs = (side && side.devices) || [];
  openMenu(anchor, `<div><b>${flow ? 'Microphone' : 'Play sound on'}</b><small>Changes it for all of Windows</small></div>`,
    devs.length ? devs.map((d) => ({ label: `${d.name}${d.default ? ' ✓' : ''}`, action: () => mixerOp({ op: 'device', flow, id: d.id }) }))
      : [{ label: 'Nothing connected', disabled: true, action: () => {} }]);
}

// ------------------------------------------------------------ soundboard
function drawPads() {
  const sec = soundPage();
  const L = SND.list;
  if (!sec || !L) return;
  const bv = sec.querySelector('[data-bvol]');
  if (!isHeld('board')) { bv.value = L.volume; bv.style.setProperty('--v', L.volume + '%'); }
  const box = sec.querySelector('.pads');
  const sig = JSON.stringify(L.items);
  if (box.dataset.sig === sig) return;
  box.dataset.sig = sig;
  box.innerHTML = '';
  L.items.forEach((it, i) => box.appendChild(makePad(it, i)));
  const add = document.createElement('button');
  add.type = 'button';
  add.className = 'pad add';
  add.innerHTML = `${SND_ICON.plus}<b>Add sounds</b>`;
  attachPress(add, { tap: addSoundsSheet });
  box.appendChild(add);
  if (!L.items.length) box.insertAdjacentHTML('afterbegin', '<div class="hint pads-empty">No sounds yet. Tap <b>Add sounds</b> to get some from the web, or drop MP3s into the GlassDeck Sounds folder on the PC.</div>');
  markPlaying();
}

function makePad(it, i) {
  const el = document.createElement('button');
  el.type = 'button';
  el.className = 'pad';
  el.dataset.file = it.file;
  if (it.color) el.style.setProperty('--pad', it.color);
  el.innerHTML = `<b>${esc(it.name)}</b><span class="meta"><i class="glyph"></i>${it.volume < 100 ? `${it.volume}%` : ''}</span><i class="bar"></i>`;
  attachPress(el, {
    tap: () => {
      const on = !el.classList.contains('playing');
      setPadPlaying(el, on ? { pos: 0, len: 0 } : null);
      soundOp({ op: 'play', file: it.file }, true);
    },
    long: () => padMenu(el, it, i),
  });
  return el;
}

function setPadPlaying(el, p) {
  const bar = el.querySelector('.bar');
  if (!p) { el.classList.remove('playing'); bar.style.transition = 'none'; bar.style.width = '0'; delete el.dataset.until; return; }
  const until = p.len ? Date.now() + (p.len - p.pos) : 0;
  if (el.classList.contains('playing') && Math.abs((+el.dataset.until || 0) - until) < 400) return;
  el.classList.add('playing');
  el.dataset.until = until;
  bar.style.transition = 'none';
  bar.style.width = p.len ? `${Math.min(100, (p.pos / p.len) * 100)}%` : '0';
  if (p.len) {
    void bar.offsetWidth;
    bar.style.transition = `width ${Math.max(0, p.len - p.pos)}ms linear`;
    bar.style.width = '100%';
  }
}

function markPlaying() {
  const sec = soundPage();
  if (!sec) return;
  const now = new Map(((S.state && S.state.playing) || []).map((p) => [p.file, p]));
  sec.querySelectorAll('.pad[data-file]').forEach((el) => {
    const p = now.get(el.dataset.file);
    if (p) setPadPlaying(el, p);
    else if (el.classList.contains('playing') && Date.now() - (SND.held['pad:' + el.dataset.file] || 0) > 1500) setPadPlaying(el, null);
  });
}

async function soundOp(body, quiet = false) {
  if (body.file) SND.held['pad:' + body.file] = Date.now();
  try {
    const r = await api('/sound', { method: 'POST', body, timeout: body.op === 'import' ? 30000 : 6000 });
    if (r.message && !quiet) toast(r.message);
    if (r.sounds) { SND.list = r.sounds; drawPads(); }
    if (body.op === 'stop') soundPage().querySelectorAll('.pad.playing').forEach((el) => setPadPlaying(el, null));
    return r;
  } catch (e) {
    toast(e.message, true);
    if (body.file) { const el = soundPage().querySelector(`.pad[data-file="${CSS.escape(body.file)}"]`); if (el) setPadPlaying(el, null); }
    return null;
  }
}

function padMenu(el, it, i) {
  const n = SND.list.items.length;
  openMenu(el, `<div><b>${esc(it.name)}</b><small>${esc(it.file)}</small></div>`, [
    { label: 'Edit…', icon: 'rename', action: () => editPadSheet(it) },
    { label: 'Move earlier', disabled: i === 0, action: () => soundOp({ op: 'move', file: it.file, index: i - 1 }, true) },
    { label: 'Move later', disabled: i >= n - 1, action: () => soundOp({ op: 'move', file: it.file, index: i + 1 }, true) },
    '-',
    { label: 'Delete', icon: 'trash', danger: true, action: async () => {
      if (await confirmSheet(`Delete ${it.name}?`, 'It goes to the Recycle Bin on the PC, so you can get it back from there.', 'Delete', true)) soundOp({ op: 'delete', file: it.file });
    } },
  ]);
}

function editPadSheet(it) {
  let color = it.color || '';
  const sh = openSheet(`<h2>Edit sound</h2><p class="sub">${esc(it.file)}</p>
    <input type="text" maxlength="32" value="${esc(it.name)}" data-name aria-label="Name">
    <div class="row pad-vol"><span>Volume</span><input type="range" min="0" max="100" value="${it.volume}" data-vol><b data-volv>${it.volume}%</b></div>
    <div class="row swatches">${PAD_COLORS.map((c) => `<button type="button" class="sw${c === color ? ' on' : ''}" data-c="${c}" style="--c:${c || 'transparent'}" aria-label="${c || 'No colour'}"></button>`).join('')}</div>
    <div class="row"><button class="btn" data-save>Save</button><button class="btn ghost" data-try>Play</button><button class="btn ghost" data-close>Cancel</button></div>`);
  sh.querySelectorAll('[data-close]').forEach((b) => b.addEventListener('click', closeSheet));
  const vol = sh.querySelector('[data-vol]');
  vol.style.setProperty('--v', vol.value + '%');
  vol.addEventListener('input', () => { sh.querySelector('[data-volv]').textContent = vol.value + '%'; vol.style.setProperty('--v', vol.value + '%'); });
  sh.querySelectorAll('.sw').forEach((b) => b.addEventListener('click', () => {
    color = b.dataset.c; sh.querySelectorAll('.sw').forEach((o) => o.classList.toggle('on', o === b));
  }));
  sh.querySelector('[data-try]').addEventListener('click', () => soundOp({ op: 'play', file: it.file }, true));
  sh.querySelector('[data-save]').addEventListener('click', async () => {
    const r = await soundOp({ op: 'update', file: it.file, name: sh.querySelector('[data-name]').value.trim(), volume: +vol.value, color }, true);
    if (r) { closeSheet(); toast('Saved'); }
  });
}

// ----------------------------------------------------------- add sounds
function addSoundsSheet() {
  const native = !!(window.Native && Native.browse);
  const sh = openSheet(`<h2>Add sounds</h2>
    <p class="sub">They're saved on ${esc(pcLabel())} and play there. MP3, WAV or M4A, up to 8 MB.</p>
    <div class="sites">${SOUND_SITES.map((s, i) => `<button type="button" class="site" data-site="${i}">${SND_ICON.globe}<span><b>${esc(s.name)}</b><small>${esc(s.what)}</small></span></button>`).join('')}</div>
    <p class="hint">${native ? 'Tap a sound’s <b>Download</b> button there and it goes straight onto the soundboard.' : 'Download a sound there, then add it below.'}</p>
    <div class="row"><input type="text" inputmode="url" autocomplete="off" autocapitalize="off" spellcheck="false" placeholder="Or paste a link to an MP3" data-url><button class="btn" data-import>Add</button></div>
    <div class="row">
      <label class="btn ghost">${SND_ICON.upload}<span>From this tablet</span><input type="file" accept="audio/*,.mp3,.wav,.m4a" multiple hidden data-file></label>
      <button class="btn ghost" data-folder>${SND_ICON.folder}<span>Open the folder on the PC</span></button>
    </div>`, { wide: true });
  sh.querySelectorAll('[data-site]').forEach((b) => b.addEventListener('click', () => {
    const site = SOUND_SITES[+b.dataset.site];
    if (native) { closeSheet(); Native.browse(site.url, base(), S.pin, pcLabel()); }
    else window.open(site.url, '_blank');
  }));
  const url = sh.querySelector('[data-url]');
  const imp = async () => {
    if (!url.value.trim()) return;
    const b = sh.querySelector('[data-import]');
    b.disabled = true; b.textContent = 'Adding…';
    const r = await soundOp({ op: 'import', url: url.value.trim() });
    b.disabled = false; b.textContent = 'Add';
    if (r) url.value = '';
  };
  sh.querySelector('[data-import]').addEventListener('click', imp);
  url.addEventListener('keydown', (e) => { if (e.key === 'Enter') imp(); });
  sh.querySelector('[data-folder]').addEventListener('click', () => soundOp({ op: 'folder' }));
  sh.querySelector('[data-file]').addEventListener('change', async (e) => {
    for (const f of [...e.target.files]) await uploadSound(f, f.name);
    e.target.value = '';
  });
}

async function uploadSound(blob, name) {
  if (blob.size > SOUND_MAX) { toast(`${name} is over 8 MB`, true); return; }
  toast(`Sending ${name}…`);
  try {
    const r = await fetch(`${base()}/sound/upload?name=${encodeURIComponent(name)}`, {
      method: 'POST', headers: { 'X-Deck-Pin': S.pin, 'Content-Type': 'application/octet-stream' }, body: blob,
    });
    const j = await r.json().catch(() => ({}));
    if (!r.ok) throw new Error(j.error || `The PC answered ${r.status}`);
    toast(j.message || 'Added');
    if (j.sounds) { SND.list = j.sounds; drawPads(); }
  } catch (e) { toast(e instanceof TypeError ? "Can't reach the PC." : e.message, true); }
}

// The in-app browser (Android) calls this when he's back, so new sounds show.
window.GlassDeckSound = { refresh: () => { SND.list = null; loadSounds(); } };
document.addEventListener('visibilitychange', () => { if (!document.hidden && soundVisible()) loadSounds(); });
