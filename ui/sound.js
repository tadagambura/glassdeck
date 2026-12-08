'use strict';
// Sound page: the PC's mixer (left) and a soundboard that plays on the PC
// (right). Uses app.js's helpers: S, api, esc, toast, haptic, attachPress,
// openSheet, closeSheet, openMenu, confirmSheet, base, iconUrl, pcLabel.

const SND_ICON = {
  speaker: '<svg viewBox="0 0 24 24"><path d="M3 9v6h4l5 5V4L7 9H3Zm13.5 3A4.5 4.5 0 0 0 14 8v8a4.5 4.5 0 0 0 2.5-4ZM14 3.2v2.1a7 7 0 0 1 0 13.4v2.1a9 9 0 0 0 0-17.6Z"/></svg>',
  speakerOff: '<svg viewBox="0 0 24 24"><path d="M16.5 12A4.5 4.5 0 0 0 14 8v2.2l2.5 2.5V12Zm2.5 0c0 .9-.2 1.8-.5 2.6l1.5 1.5A9 9 0 0 0 14 3.2v2.1a7 7 0 0 1 5 6.7ZM4.3 3 3 4.3 7.7 9H3v6h4l5 5v-6.7l4.3 4.3a7 7 0 0 1-2.3 1.2v2.1a9 9 0 0 0 3.7-1.8l2 2 1.3-1.3-9-9L4.3 3ZM12 4 9.9 6.1 12 8.2V4Z"/></svg>',
  mic: '<svg viewBox="0 0 24 24"><path d="M12 14a3 3 0 0 0 3-3V5a3 3 0 0 0-6 0v6a3 3 0 0 0 3 3Zm5.3-3A5.3 5.3 0 0 1 12 16.1 5.3 5.3 0 0 1 6.7 11H5a7 7 0 0 0 6 6.7V21h2v-3.3a7 7 0 0 0 6-6.7h-1.7Z"/></svg>',
  micOff: '<svg viewBox="0 0 24 24"><path d="M19 11h-1.7c0 .7-.2 1.4-.4 2l1.2 1.2c.6-.9.9-2 .9-3.2Zm-4 .2V5a3 3 0 0 0-5.9-.6L15 10.2v1ZM4.3 3 3 4.3l6 6v.7a3 3 0 0 0 3 3l.7-.1 1.6 1.6A5.3 5.3 0 0 1 6.7 11H5a7 7 0 0 0 6 6.7V21h2v-3.3c.9-.1 1.8-.4 2.6-.9l4.2 4.2 1.3-1.3L4.3 3Z"/></svg>',
  friends: '<svg viewBox="0 0 24 24"><path d="M9 12a4 4 0 1 0 0-8 4 4 0 0 0 0 8Zm0 2c-3.3 0-7 1.7-7 4.3V20h14v-1.7C16 15.7 12.3 14 9 14Zm7.5-9.5v2a3 3 0 0 1 0 3v2a5 5 0 0 0 0-7Zm3-2.5v2a7 7 0 0 1 0 8v2a9 9 0 0 0 0-12Z"/></svg>',
  headset: '<svg viewBox="0 0 24 24"><path d="M12 3a9 9 0 0 0-9 9v6a3 3 0 0 0 3 3h3v-8H5v-1a7 7 0 0 1 14 0v1h-4v8h3a3 3 0 0 0 3-3v-6a9 9 0 0 0-9-9Z"/></svg>',
  pc: '<svg viewBox="0 0 24 24"><path d="M3 4h18a1 1 0 0 1 1 1v11a1 1 0 0 1-1 1h-7v2h3v2H7v-2h3v-2H3a1 1 0 0 1-1-1V5a1 1 0 0 1 1-1Zm1 2v9h16V6H4Z"/></svg>',
  plus: '<svg viewBox="0 0 24 24"><path d="M19 13h-6v6h-2v-6H5v-2h6V5h2v6h6v2Z"/></svg>',
  pause: '<svg viewBox="0 0 24 24"><path d="M6 5h4v14H6zM14 5h4v14h-4z"/></svg>',
  play: '<svg viewBox="0 0 24 24"><path d="M7 4v16l13-8L7 4Z"/></svg>',
  replay: '<svg viewBox="0 0 24 24"><path d="M12 5V1L7 6l5 5V7a6 6 0 1 1-6 6H4a8 8 0 1 0 8-8Z"/></svg>',
  more: '<svg viewBox="0 0 24 24"><path d="M6 10a2 2 0 1 0 0 4 2 2 0 0 0 0-4Zm6 0a2 2 0 1 0 0 4 2 2 0 0 0 0-4Zm6 0a2 2 0 1 0 0 4 2 2 0 0 0 0-4Z"/></svg>',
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

const SND = { list: null, mixer: null, mix: null, noMix: 0, cat: '', files: null, holding: false, held: {}, sent: {}, timer: 0, tick: 0 };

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
          <button class="chip" type="button" data-friends hidden>${SND_ICON.friends}<span>Friends</span></button>
          <button class="chip" type="button" data-stopall>${SND_ICON.stop}<span>Stop</span></button>
        </div>
      </div>
      <div class="cats" hidden></div>
      <div class="pads"><div class="hint">Loading…</div></div>
    </div>`;
  sec.querySelectorAll('.snd').forEach((p) => p.classList.add('glass', 'card'));
  sec.querySelectorAll('[data-dev]').forEach((b) => attachPress(b, { scale: false, tap: () => deviceMenu(b, +b.dataset.dev) }));
  attachPress(sec.querySelector('[data-stopall]'), { scale: false, tap: () => soundOp({ op: 'stop' }) });
  attachPress(sec.querySelector('[data-friends]'), { scale: false, tap: friendsSheet });
  const bv = sec.querySelector('[data-bvol]');
  bv.addEventListener('pointerdown', (e) => e.stopPropagation());
  bv.addEventListener('input', () => { bv.style.setProperty('--v', bv.value + '%'); SND.held.board = Date.now(); throttled('board', () => soundOp({ op: 'volume', value: +bv.value }, true)); });
  bv.addEventListener('change', () => soundOp({ op: 'volume', value: +bv.value }, true));
  if (SND.list) drawPads();
  if (SND.mixer) drawMixer();
  if (!SND.timer) SND.timer = setInterval(soundTick, 500);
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
  try {
    // a PC with an older GlassDeck has no /mix: ask again only now and then
    if (Date.now() > SND.noMix) SND.mix = await api('/mix').catch(() => { SND.noMix = Date.now() + 60000; return null; });
    SND.mixer = await api('/mixer'); drawMixer();
  } catch (e) { /* ignore */ } finally { SND.busyMix = false; }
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
  const x = SND.mix;
  if (x) {
    if (x.on) {
      rows.push({ key: 'mix:mic', level: 'mic', name: 'My mic', sub: 'To friends', volume: x.levels.mic, icon: SND_ICON.mic, group: 1, active: x.peaks.mic > 3 });
      rows.push({ key: 'mix:friends', level: 'friends', name: 'Soundboard', sub: 'To friends', volume: x.levels.friends, icon: SND_ICON.friends, group: 1 });
    }
    rows.push({ key: 'mix:headset', level: 'headset', name: 'Soundboard', sub: 'In my headset', volume: x.levels.headset, icon: SND_ICON.headset, group: x.on ? 1 : 2 });
    // only with voice chat on: turning it off gives every app its own level back
    if (x.on) rows.push({ key: 'mix:pc', level: 'pc', name: 'PC audio', sub: 'All apps below', volume: x.levels.pc, icon: SND_ICON.pc, group: 1 });
  }
  const fr = sec.querySelector('[data-friends]');
  fr.hidden = !x;
  sec.querySelector('.bvol').hidden = !!x;    // it's in the mixer then, with the other levels
  fr.classList.toggle('on', !!(x && x.ready));
  fr.classList.toggle('warn', !!(x && x.on && !mixFine(x)));
  (m.apps || []).forEach((a) => rows.push({ key: 'app:' + a.key, app: a.key, name: a.name, volume: a.volume, muted: a.muted, active: a.active }));

  // keep the rows that are still there (a slider may be under his finger)
  const want = rows.map((r) => r.key).join('|');
  if (box.dataset.keys !== want) {
    box.dataset.keys = want;
    box.innerHTML = rows.length ? '' : '<div class="hint">No sound devices.</div>';
    rows.forEach((r, i) => {
      if (i > 0 && rowGroup(r) !== rowGroup(rows[i - 1])) box.insertAdjacentHTML('beforeend', '<div class="mix-sep"></div>');
      box.appendChild(mixRow(r));
    });
  }
  rows.forEach((r) => {
    const el = box.querySelector(`[data-key="${CSS.escape(r.key)}"]`);
    if (!el) return;
    el.classList.toggle('muted', !!r.muted);
    el.classList.toggle('live', !!r.active);
    const mb = el.querySelector('.mute');
    if (mb) mb.innerHTML = r.muted ? (r.off || SND_ICON.speakerOff) : (r.icon || SND_ICON.speaker);
    if (mb) mb.setAttribute('aria-label', r.muted ? `Unmute ${r.name}` : `Mute ${r.name}`);
    if (r.sub) el.querySelector('.sub').textContent = r.sub;
    if (!isHeld(r.key)) {
      el.querySelector('input').value = r.volume;
      showLevel(el, r.volume);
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

const rowGroup = (r) => (r.main ? 0 : r.group || 2);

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
  const icon = r.main || r.level ? `<span class="mic">${r.icon}</span>`
    : r.app === 'system' ? `<span class="mic">${SND_ICON.speaker}</span>`
      : `<img class="mic" alt="" src="${iconUrl('proc=' + encodeURIComponent(r.app))}">`;
  el.innerHTML = `${icon}<div class="who"><b>${esc(r.name)}</b><span class="sub">${esc(r.sub || '')}</span></div>
    <input type="range" min="0" max="100" step="1" value="${r.volume}" aria-label="${esc(r.name)} volume">
    <span class="val">${r.volume}</span>${r.level ? `<b class="pct">${r.volume}</b>` : '<button class="mute round" type="button"></button>'}`;
  const img = el.querySelector('img.mic');
  if (img) img.addEventListener('error', () => {
    const l = document.createElement('span');
    l.className = 'mic letter';
    l.textContent = (r.name || '?')[0].toUpperCase();
    img.replaceWith(l);
  });
  const input = el.querySelector('input');
  input.addEventListener('pointerdown', (e) => e.stopPropagation());
  const send = () => (r.level ? mixOp({ op: 'level', key: r.level, value: +input.value }) : mixerOp(r.app ? { op: 'appvolume', key: r.app, value: +input.value } : { op: 'volume', flow: r.flow, value: +input.value }));
  input.addEventListener('input', () => {
    SND.held[r.key] = Date.now();
    showLevel(el, input.value);
    el.style.setProperty('--v', input.value + '%');
    throttled(r.key, send);
  });
  input.addEventListener('change', () => { SND.held[r.key] = Date.now(); send(); });
  if (!r.level) attachPress(el.querySelector('.mute'), { scale: false, tap: () => {
    const muted = !el.classList.contains('muted');
    el.classList.toggle('muted', muted);
    SND.held[r.key] = Date.now();
    mixerOp(r.app ? { op: 'appmute', key: r.app, value: muted } : { op: 'mute', flow: r.flow, value: muted });
  } });
  return el;
}

function showLevel(el, v) {
  el.querySelectorAll('.val, .pct').forEach((n) => { n.textContent = v; });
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

// ------------------------------------------------------------ voice chat
// Friends hear the mic and the soundboard through a virtual microphone.
const mixFine = (x) => x.ready && x.mic.state === 'ok' && x.headset.state === 'ok';

async function mixOp(body) {
  try {
    const r = await api('/mix', { method: 'POST', body });
    if (r.message) toast(r.message);
    if (r.mix) SND.mix = r.mix;
    if (body.op !== 'level') drawMixer();
    return r;
  } catch (e) { toast(e.message, true); loadMixer(); return null; }
}

function mixSays(side, what) {
  if (side.state === 'ok') return side.name;
  if (side.state === 'off') return side.chosenName || 'The one Windows uses';
  if (side.state === 'missing') return side.chosenName ? `Waiting for ${side.chosenName}` : `No ${what} connected`;
  if (side.state === 'opening') return 'Starting…';
  if (side.state === 'blocked') return 'Windows blocks it: on the PC, open Settings, Privacy & security, Microphone, and let desktop apps use it';
  return side.state;
}

const VB_CREDIT = 'The virtual microphone is VB-CABLE by VB-Audio (www.vb-cable.com). It is donationware: all participations are welcome.';

function friendsSheet() {
  const x = SND.mix;
  if (!x) return;
  if (!x.installed) {
    const sh = openSheet(`<h2>Let friends hear it</h2>
      <p class="sub">Your sounds can play into Discord together with your mic. That needs a virtual microphone on ${esc(pcLabel())}.</p>
      <ol class="steps"><li>On the PC, run <b>install.cmd</b> in the GlassDeck folder and say yes to VB-CABLE.</li><li>Restart the PC.</li><li>Come back here and turn it on.</li></ol>
      <p class="hint">${VB_CREDIT}</p><div class="row"><button class="btn" data-ok>OK</button></div>`);
    sh.querySelector('[data-ok]').addEventListener('click', closeSheet);
    return;
  }
  let timer = 0;
  const sh = openSheet(`<h2>Friends</h2>
    <label class="switch"><span>Friends hear my mic and the soundboard</span><input type="checkbox" data-on></label>
    <div data-sides></div>
    <div class="mix-side" data-check hidden><div class="top"><b>Does it work?</b><button class="btn ghost" type="button" data-run>Check</button></div><div data-lines></div></div>
    <p class="hint">In Discord, open Settings, Voice & Video, pick <b>CABLE Output</b> as the input device and your headset as the output device, and turn noise suppression off: it can remove your sounds. You only do this once. While this is on, GlassDeck keeps your mic open.</p>
    <p class="hint">${VB_CREDIT}</p>`, { wide: true, onClose: () => clearInterval(timer) });
  const on = sh.querySelector('[data-on]');
  on.addEventListener('change', async () => { on.disabled = true; await mixOp({ op: 'on', value: on.checked }); on.disabled = false; draw(); });
  sh.querySelector('[data-run]').addEventListener('click', async () => { checking = true; await mixOp({ op: 'check' }); draw(); });
  let checking = false;
  const names = { mic: 'Mic', cable: 'Friends', head: 'Headset' };
  const drawCheck = (m) => {
    const box = sh.querySelector('[data-check]');
    box.hidden = !m.on || !('check' in m);
    const run = box.querySelector('[data-run]');
    const busy = checking && !!m.check && !m.check.done;
    run.disabled = busy;
    run.textContent = busy ? 'Listening…' : 'Check';
    // a result from before this sheet was opened may no longer be true
    box.querySelector('[data-lines]').innerHTML = checking && m.check
      ? m.check.lines.map((l) => `<div class="check ${esc(l.state)}"><b>${names[l.key]}</b><span>${esc(l.text || 'Waiting…')}</span></div>`).join('')
      : '<p class="hint">It listens to your mic and plays one short beep. Friends in a call hear the beep too.</p>';
  };
  const sides = [['mic', 'Microphone', 'microphone', 1], ['headset', 'Headset', 'headset', 1], ['cable', 'Virtual microphone', 'virtual microphone', 0]];
  const draw = () => {
    const m = SND.mix;
    if (!m) return;
    on.checked = m.on;
    drawCheck(m);
    const box = sh.querySelector('[data-sides]');
    const sig = JSON.stringify(sides.map(([k]) => [m[k].chosen, m[k].devices]));
    if (box.dataset.sig !== sig) {
      box.dataset.sig = sig;
      box.innerHTML = sides.map(([k, title, , auto]) => `<div class="mix-side" data-side="${k}"><div class="top"><b>${title}</b><span></span></div>
        ${k === 'headset' ? '' : '<i class="meter"><i></i></i>'}
        <div class="chips">${auto ? `<button type="button" data-id="" class="${m[k].chosen ? '' : 'on'}">Same as Windows</button>` : ''}${m[k].devices.map((d, i) => `<button type="button" data-id="${esc(d.id)}" class="${d.id === m[k].chosen || (!auto && !m[k].chosen && (m[k].id ? d.id === m[k].id : i === 0)) ? 'on' : ''}">${esc(d.name)}</button>`).join('')}</div></div>`).join('');
      box.querySelectorAll('[data-id]').forEach((b) => b.addEventListener('click', async () => {
        await mixOp({ op: 'device', key: b.closest('[data-side]').dataset.side, id: b.dataset.id }); draw();
      }));
    }
    sides.forEach(([k, , what]) => {
      const el = box.querySelector(`[data-side="${k}"]`);
      el.querySelector('.top span').textContent = mixSays(m[k], what);
      el.classList.toggle('bad', m.on && !['ok', 'opening'].includes(m[k].state));
      const bar = el.querySelector('.meter i');
      if (bar) bar.style.width = `${k === 'mic' ? m.peaks.mic : m.peaks.friends}%`;
    });
  };
  draw();
  timer = setInterval(async () => { try { SND.mix = await api('/mix'); draw(); } catch (e) { /* the offline bar says why */ } }, 500);
}

// ------------------------------------------------------------ soundboard
function drawPads() {
  const sec = soundPage();
  const L = SND.list;
  if (!sec || !L) return;
  const bv = sec.querySelector('[data-bvol]');
  if (!isHeld('board')) { bv.value = L.volume; bv.style.setProperty('--v', L.volume + '%'); }
  const box = sec.querySelector('.pads');
  // a sound that just arrived must be seen, whatever category is open
  const files = L.items.map((i) => i.file);
  if (SND.files && files.some((f) => !SND.files.includes(f))) SND.cat = '';
  SND.files = files;
  if (!(L.categories || []).includes(SND.cat)) SND.cat = '';
  drawCats(sec, L);
  const sig = JSON.stringify([SND.cat, L.items]);
  if (box.dataset.sig === sig) return;
  // a pad under a finger stays until the finger is gone
  if (SND.holding) return;
  box.dataset.sig = sig;
  box.innerHTML = '';
  L.items.filter((it) => !SND.cat || it.cat === SND.cat).forEach((it) => box.appendChild(makePad(it)));
  const add = document.createElement('button');
  add.type = 'button';
  add.className = 'pad add';
  add.innerHTML = `${SND_ICON.plus}<b>Add sounds</b>`;
  attachPress(add, { tap: addSoundsSheet });
  box.appendChild(add);
  if (!L.items.length) box.insertAdjacentHTML('afterbegin', '<div class="hint pads-empty">No sounds yet. Tap <b>Add sounds</b> to get some from the web, or drop MP3s into the GlassDeck Sounds folder on the PC.</div>');
  markPlaying();
}

// PCs with an older GlassDeck send no categories, and can't pause either.
const padExtras = () => !!(SND.list && SND.list.categories);

function drawCats(sec, L) {
  const box = sec.querySelector('.cats');
  box.hidden = !L.categories;
  if (!L.categories) return;
  const sig = JSON.stringify([SND.cat, L.categories]);
  if (box.dataset.sig === sig) return;
  box.dataset.sig = sig;
  box.innerHTML = '';
  const add = (label, on, tap, title) => {
    const b = document.createElement('button');
    b.type = 'button';
    b.className = on ? 'on' : '';
    b.textContent = label;
    if (title) b.setAttribute('aria-label', title);
    attachPress(b, { scale: false, tap });
    box.appendChild(b);
  };
  ['', ...L.categories].forEach((c) => add(c || 'All', c === SND.cat, () => { SND.cat = c; drawPads(); }));
  add('Edit', false, categoriesSheet, 'Edit categories');
}

function categoriesSheet() {
  const sh = openSheet(`<h2>Categories</h2><p class="sub">Put a sound in one with Edit on its pad.</p><div data-list></div>
    <div class="row cat-row"><input type="text" maxlength="20" placeholder="New category" data-new aria-label="New category"><button class="btn" data-add>Add</button></div>`);
  const draw = () => {
    const box = sh.querySelector('[data-list]');
    box.innerHTML = SND.list.categories.map((c, i) => `<div class="row cat-row"><input type="text" maxlength="20" value="${esc(c)}" data-i="${i}" aria-label="Name of ${esc(c)}"><button class="btn ghost" data-del="${i}">Remove</button></div>`).join('');
    box.querySelectorAll('[data-i]').forEach((el) => el.addEventListener('change', async () => {
      const name = SND.list.categories[+el.dataset.i];
      if (el.value.trim() && el.value.trim() !== name) await soundOp({ op: 'category', name, to: el.value.trim() }, true);
      draw();
    }));
    box.querySelectorAll('[data-del]').forEach((el) => el.addEventListener('click', async () => {
      await soundOp({ op: 'category', name: SND.list.categories[+el.dataset.del], to: '' }, true); draw();
    }));
  };
  const add = async () => {
    const el = sh.querySelector('[data-new]');
    if (el.value.trim() && await soundOp({ op: 'category', name: '', to: el.value.trim() }, true)) el.value = '';
    draw();
  };
  sh.querySelector('[data-add]').addEventListener('click', add);
  sh.querySelector('[data-new]').addEventListener('keydown', (e) => { if (e.key === 'Enter') add(); });
  draw();
}

// Plays while the finger is down. The PC also hears "still holding" twice a
// second, so a lost connection can't leave the sound running.
function holdPad(el, it) {
  let down = null;
  const up = async () => {
    if (!down) return;
    const { started, beat } = down;
    down = null; SND.holding = false;
    clearInterval(beat);
    el.classList.remove('pressed');
    await started;      // the stop must not overtake the start
    await soundOp({ op: 'stop', file: it.file }, true);
    setPadPlaying(el, null);
  };
  el.addEventListener('pointerdown', (e) => {
    if (e.button > 0 || down || e.target.closest('.pad-more')) return;
    e.stopPropagation();
    el.setPointerCapture(e.pointerId);
    SND.holding = true;
    el.classList.add('pressed');
    haptic(8);
    setPadPlaying(el, { pos: 0, len: 0 });
    down = { started: soundOp({ op: 'start', file: it.file, hold: true }, true),
      beat: setInterval(() => { api('/sound', { method: 'POST', body: { op: 'holding', file: it.file } }).catch(() => {}); }, 500) };
  });
  ['pointerup', 'pointercancel', 'lostpointercapture'].forEach((n) => el.addEventListener(n, up));
  el.addEventListener('contextmenu', (e) => e.preventDefault());
}

// A small button on a pad. The pad is a button itself, so this one is added
// by script and keeps its presses to itself.
function padButton(cls, icon, label, tap) {
  const b = document.createElement('button');
  b.type = 'button';
  b.className = cls;
  b.innerHTML = icon;
  b.setAttribute('aria-label', label);
  b.addEventListener('pointerdown', (e) => e.stopPropagation());
  b.addEventListener('pointerup', (e) => e.stopPropagation());
  b.addEventListener('click', (e) => { e.stopPropagation(); haptic(8); tap(b); });
  return b;
}

function pausePad(el, it) {
  const pause = !el.classList.contains('paused');
  const p = ((S.state && S.state.playing) || []).find((x) => x.file === it.file);
  if (p) p.paused = pause;
  el.classList.toggle('paused', pause);
  return soundOp({ op: pause ? 'pause' : 'resume', file: it.file }, true);
}

function makePad(it) {
  const el = document.createElement('button');
  el.type = 'button';
  el.className = 'pad';
  el.dataset.file = it.file;
  if (it.color) el.style.setProperty('--pad', it.color);
  el.innerHTML = `<b>${esc(it.name)}</b><span class="meta"><i class="glyph"></i>${it.volume < 100 ? `${it.volume}%` : ''}</span><i class="bar"></i>`;
  const hold = padExtras() && it.hold;
  if (padExtras() && !hold) {
    const ctl = document.createElement('span');
    ctl.className = 'pad-ctl';
    const pp = padButton('pp', SND_ICON.pause + SND_ICON.play, `Pause or resume ${it.name}`, () => pausePad(el, it));
    ctl.append(pp, padButton('', SND_ICON.replay, `Replay ${it.name}`, () => { setPadPlaying(el, null); setPadPlaying(el, { pos: 0, len: 0 }); soundOp({ op: 'start', file: it.file }, true); }));
    el.appendChild(ctl);
  }
  if (hold) {
    el.classList.add('hold');
    el.querySelector('.meta').insertAdjacentText('beforeend', it.volume < 100 ? ' · Hold' : 'Hold');
    el.appendChild(padButton('pad-more', SND_ICON.more, `Options for ${it.name}`, () => padMenu(el, it)));
    holdPad(el, it);
    return el;
  }
  attachPress(el, {
    tap: () => {
      const on = !el.classList.contains('playing');
      setPadPlaying(el, on ? { pos: 0, len: 0 } : null);
      soundOp({ op: 'play', file: it.file }, true);
    },
    long: () => padMenu(el, it),
  });
  return el;
}

function setPadPlaying(el, p) {
  const bar = el.querySelector('.bar');
  if (!p) { el.classList.remove('playing', 'paused'); bar.style.transition = 'none'; bar.style.width = '0'; delete el.dataset.until; return; }
  if (p.paused) {
    el.classList.add('playing', 'paused');
    el.dataset.until = 0;
    bar.style.transition = 'none';
    bar.style.width = p.len ? `${Math.min(100, (p.pos / p.len) * 100)}%` : '0';
    return;
  }
  el.classList.remove('paused');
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
    // just paused or resumed here: the last state poll may be older than that
    if (p && el.classList.contains('playing') && !!p.paused !== el.classList.contains('paused') && isHeld('pad:' + el.dataset.file)) return;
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

function padMenu(el, it) {
  // earlier and later count within the category that is open
  const shown = SND.list.items.filter((x) => !SND.cat || x.cat === SND.cat);
  const i = shown.findIndex((x) => x.file === it.file);
  const n = shown.length;
  const to = (k) => SND.list.items.findIndex((x) => x.file === shown[k].file);
  openMenu(el, `<div><b>${esc(it.name)}</b><small>${esc(it.file)}</small></div>`, [
    { label: 'Edit…', icon: 'rename', action: () => editPadSheet(it) },
    { label: 'Move earlier', disabled: i === 0, action: () => soundOp({ op: 'move', file: it.file, index: to(i - 1) }, true) },
    { label: 'Move later', disabled: i >= n - 1, action: () => soundOp({ op: 'move', file: it.file, index: to(i + 1) }, true) },
    '-',
    { label: 'Delete', icon: 'trash', danger: true, action: async () => {
      if (await confirmSheet(`Delete ${it.name}?`, 'It goes to the Recycle Bin on the PC, so you can get it back from there.', 'Delete', true)) soundOp({ op: 'delete', file: it.file });
    } },
  ]);
}

function editPadSheet(it) {
  let color = it.color || '', cat = it.cat || '';
  const more = padExtras();
  const sh = openSheet(`<h2>Edit sound</h2><p class="sub">${esc(it.file)}</p>
    <input type="text" maxlength="32" value="${esc(it.name)}" data-name aria-label="Name">
    <div class="row pad-vol"><span>Volume</span><input type="range" min="0" max="100" value="${it.volume}" data-vol><b data-volv>${it.volume}%</b></div>
    <div class="row swatches">${PAD_COLORS.map((c) => `<button type="button" class="sw${c === color ? ' on' : ''}" data-c="${c}" style="--c:${c || 'transparent'}" aria-label="${c || 'No colour'}"></button>`).join('')}</div>
    ${more ? `<div class="chips pad-cats">${['', ...SND.list.categories].map((c) => `<button type="button" data-cat="${esc(c)}" class="${c === cat ? 'on' : ''}">${esc(c || 'No category')}</button>`).join('')}</div>
    <label class="switch"><span>Play only while I hold the pad</span><input type="checkbox" data-hold${it.hold ? ' checked' : ''}></label>` : ''}
    <div class="row"><button class="btn" data-save>Save</button><button class="btn ghost" data-try>Play</button><button class="btn ghost" data-close>Cancel</button></div>`);
  sh.querySelectorAll('[data-close]').forEach((b) => b.addEventListener('click', closeSheet));
  const vol = sh.querySelector('[data-vol]');
  vol.style.setProperty('--v', vol.value + '%');
  vol.addEventListener('input', () => { sh.querySelector('[data-volv]').textContent = vol.value + '%'; vol.style.setProperty('--v', vol.value + '%'); });
  sh.querySelectorAll('.sw').forEach((b) => b.addEventListener('click', () => {
    color = b.dataset.c; sh.querySelectorAll('.sw').forEach((o) => o.classList.toggle('on', o === b));
  }));
  sh.querySelectorAll('[data-cat]').forEach((b) => b.addEventListener('click', () => {
    cat = b.dataset.cat; sh.querySelectorAll('[data-cat]').forEach((o) => o.classList.toggle('on', o === b));
  }));
  sh.querySelector('[data-try]').addEventListener('click', () => soundOp({ op: 'play', file: it.file }, true));
  sh.querySelector('[data-save]').addEventListener('click', async () => {
    const r = await soundOp({ op: 'update', file: it.file, name: sh.querySelector('[data-name]').value.trim(), volume: +vol.value, color, ...(more ? { cat, hold: sh.querySelector('[data-hold]').checked } : {}) }, true);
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
