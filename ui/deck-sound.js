/* Sound (Audio Studio, brief 5.7): the PC's mixer and its soundboard.
   The mixer follows audio.mixer live; rows are updated in place so a slider
   under a finger isn't redrawn. Each app stream has its own volume and mute
   and can be moved to another output. Outputs and inputs show a live level
   from audio.levels: real PipeWire peaks, so a quiet device shows nothing.
   Switching the default device and moving a stream are consequential, so
   the deck asks first. Pads play on tap and edit on long-press. */
'use strict';

deckPage({ id: 'sound', label: 'Sound', parent: 'media', icon: SVG.volup, cap: 'audio.mixer', order: 30, render: deckRenderSound });

const SB_COLORS = ['', '#5cb8f2', '#22c55e', '#f5a524', '#ef4444', '#9d6cf5', '#ec4899', '#14b8a6'];
const SB_FORMATS = ['mp3', 'wav', 'ogg', 'flac', 'm4a'];

function deckRenderSound(sec) {
  const offs = [];
  const board = deckCap('soundboard');
  const hasBoard = !!board && board.status !== 'unsupported';
  sec.innerHTML = `
    <div class="card deck-card snd sd-mixer"><div class="snd-head"><h3>Mixer</h3></div>
      <div class="mix-rows" data-mix><span class="hint">Loading…</span></div></div>
    ${hasBoard ? `<div class="card deck-card snd sd-board"><div class="snd-head"><h3>Soundboard</h3>
      <label class="bvol" title="Soundboard volume">${SVG.volup}<input type="range" min="0" max="100" step="1" data-bvol></label></div>
      <div class="pads" data-pads><span class="hint">Loading…</span></div><span class="hint" data-folder></span></div>` : ''}`;
  offs.push(deckMixer(sec.querySelector('[data-mix]')));
  if (hasBoard) offs.push(deckBoard(sec.querySelector('.sd-board')));
  return () => offs.forEach((f) => f && f());
}

// ------------------------------------------------------------------ mixer
function deckMixer(el) {
  let shape = '';
  const rows = new Map(); // key -> { el, slider, item }

  let mx = null;
  const keyOf = (kind, x) => (kind === 'app' ? `app:${x.kind}:${x.app}` : kind === 'stream' ? `st:${x.id}` : `dev:${x.id}`);
  const devName = (id) => { const d = mx && [...(mx.outputs || []), ...(mx.inputs || [])].find((x) => x.id === id); return d ? d.name : null; };
  const pool = (x) => (mx ? (x.kind === 'record' ? mx.inputs : mx.outputs) || [] : []);
  const streamSub = (x) => `${x.kind === 'record' ? 'Recording' : 'Playing'}${devName(x.device) ? ` · ${x.kind === 'record' ? 'from' : 'on'} ${devName(x.device)}` : ''}`;
  const send = (kind, x, patch) => (kind === 'stream'
    ? deckCall('audio.stream_set', Object.assign({ id: x.id }, patch))
    : kind === 'app'
    ? deckCall('audio.app_volume', Object.assign({ app: x.app, kind: x.kind }, patch))
    : 'volume_pct' in patch ? deckCall('audio.set_volume', { id: x.id, volume_pct: patch.volume_pct })
      : deckCall('audio.set_mute', { id: x.id, muted: patch.muted }));

  function rowHTML(kind, x) {
    const name = kind === 'dev' ? x.name : x.app;
    const sub = kind === 'stream' ? streamSub(x) : kind === 'app'
      ? `${x.kind === 'record' ? 'Recording' : 'Playing'}${x.streams > 1 ? ` · ${x.streams} streams` : ''}`
      : x.default ? (x.kind === 'input' ? 'Default input' : 'Default output') : 'Tap to make default';
    const icon = kind !== 'dev' ? deckLetter(name, 'mic letter') : `<span class="mic">${x.kind === 'input' ? DECK_ICONS.mic : SVG.volup}</span>`;
    const canMove = kind === 'stream' && pool(x).length > 1;
    return `<div class="mix${x.muted ? ' muted' : ''}${(kind !== 'dev' && x.active) || x.default ? ' live' : ''}" data-key="${esc(keyOf(kind, x))}">
      ${icon}<button type="button" class="who" data-who${canMove ? ` aria-label="Move ${esc(name)} to another ${x.kind === 'record' ? 'input' : 'output'}"` : ''}><b>${esc(name)}</b><span class="sub">${esc(sub)}${canMove ? ' · <u>move</u>' : ''}</span>${kind === 'dev' ? '<i class="lvl" aria-hidden="true"><i></i></i>' : ''}</button>
      <input type="range" min="0" max="100" step="1" value="${Math.round(x.volume_pct || 0)}" aria-label="${esc(name)} volume">
      <span class="val">${Math.round(x.volume_pct || 0)}</span>
      <button type="button" class="round mute" aria-label="Mute">${x.muted ? SVG.mute : SVG.volup}</button></div>`;
  }

  function build(m) {
    // per-stream rows when the PC lists streams (Audio Studio); merged app rows from older agents
    const apps = Array.isArray(m.streams) ? ['Apps', 'stream', m.streams] : ['Apps', 'app', m.apps || []];
    const groups = [['Outputs', 'dev', m.outputs || []], ['Inputs', 'dev', m.inputs || []], apps];
    rows.clear();
    el.innerHTML = groups.filter(([, , xs]) => xs.length)
      .map(([title, kind, xs]) => `<div class="sd-group">${esc(title)}</div>${xs.map((x) => rowHTML(kind, x)).join('')}`).join('')
      || '<span class="hint">The PC has no sound devices.</span>';
    for (const [, kind, xs] of groups) {
      for (const x of xs) {
        const r = el.querySelector(`[data-key="${CSS.escape(keyOf(kind, x))}"]`);
        if (!r) continue;
        const entry = { el: r, item: x, kind };
        const val = r.querySelector('.val');
        entry.slider = deckSlider(r.querySelector('input'), (v) => { val.textContent = v; return send(kind, entry.item, { volume_pct: v }); });
        r.querySelector('.mute').addEventListener('click', async () => {
          const muted = !entry.item.muted;
          paint(entry, Object.assign({}, entry.item, { muted }));
          try { await send(kind, entry.item, { muted }); } catch (e) { toast(deckErrText(e), true); }
        });
        if (kind === 'dev') {
          r.querySelector('[data-who]').addEventListener('click', async () => {
            const d = entry.item;
            if (d.default) return;
            const what = d.kind === 'input' ? 'input' : 'output';
            if (!await confirmSheet(`Use ${d.name}?`, `New sound will ${d.kind === 'input' ? 'be recorded from' : 'play on'} ${d.name}. Apps already ${d.kind === 'input' ? 'recording' : 'playing'} may follow.`, `Make default ${what}`)) return;
            try { await deckCall('audio.set_default', { id: d.id }); toast(`Now using ${d.name}`); } catch (e) { toast(deckErrText(e), true); }
          });
        }
        if (kind === 'stream') r.querySelector('[data-who]').addEventListener('click', () => moveSheet(entry.item));
        rows.set(keyOf(kind, x), entry);
      }
    }
  }

  function paint(entry, x) {
    entry.item = x;
    entry.el.classList.toggle('muted', !!x.muted);
    entry.el.classList.toggle('live', entry.kind === 'app' ? !!x.active : !!x.default);
    entry.el.querySelector('.mute').innerHTML = x.muted ? SVG.mute : SVG.volup;
    if (entry.kind === 'dev') entry.el.querySelector('.sub').textContent = x.default ? (x.kind === 'input' ? 'Default input' : 'Default output') : 'Tap to make default';
    if (entry.kind === 'stream') entry.el.querySelector('.sub').innerHTML = esc(streamSub(x)) + (pool(x).length > 1 ? ' · <u>move</u>' : '');
    const input = entry.el.querySelector('input');
    if (!deckDragging(input)) {
      entry.slider.set(Math.round(x.volume_pct || 0));
      entry.el.querySelector('.val').textContent = Math.round(x.volume_pct || 0);
    }
  }

  async function moveSheet(x) {
    const to = pool(x).filter((d) => d.id !== x.device);
    if (!to.length) return;
    const where = x.kind === 'record' ? 'input' : 'output';
    const pick = await new Promise((resolve) => {
      const s = openSheet(`<h2>Move ${esc(x.app)}</h2><p class="sub">${esc(streamSub(x))}. Pick another ${where}.</p>
        <div class="mv-list">${to.map((d) => `<button type="button" class="btn ghost mv" data-id="${d.id}">${esc(d.name)}${d.default ? ' <span class="hint">default</span>' : ''}</button>`).join('')}</div>`, { onClose: () => resolve(null) });
      s.querySelectorAll('[data-id]').forEach((b) => b.addEventListener('click', () => { resolve(to.find((d) => d.id === +b.dataset.id)); closeSheet(); }));
    });
    if (!pick) return;
    if (!await confirmSheet(`Move ${x.app} to ${pick.name}?`, `Its sound will ${x.kind === 'record' ? 'come from' : 'play on'} ${pick.name} from now on.`, 'Move')) return;
    try { await deckCall('audio.move_stream', { id: x.id, device: pick.id }); toast(`${x.app} moved to ${pick.name}`); } catch (e) { toast(deckErrText(e), true); }
  }

  function levels(ev) {
    for (const l of ev.levels || []) {
      const e = rows.get(`dev:${l.id}`);
      const bar = e && e.el.querySelector('.lvl > i');
      if (!bar) continue;
      // dBFS -60…0 across the bar; null (no data) shows nothing
      const w = l.db == null ? 0 : Math.max(0, Math.min(100, ((l.db + 60) / 60) * 100));
      bar.style.width = `${w}%`;
      bar.classList.toggle('hot', l.db != null && l.db > -3);
    }
  }

  function update(m) {
    mx = m;
    const streams = Array.isArray(m.streams);
    const all = [...(m.outputs || []).map((x) => ['dev', x]), ...(m.inputs || []).map((x) => ['dev', x]),
      ...(streams ? m.streams.map((x) => ['stream', x]) : (m.apps || []).map((x) => ['app', x]))];
    const s = all.map(([k, x]) => keyOf(k, x)).join('|') + `#${(m.outputs || []).length},${(m.inputs || []).length}`;
    if (s !== shape) { shape = s; build(m); return; }
    for (const [k, x] of all) { const e = rows.get(keyOf(k, x)); if (e) paint(e, x); }
  }

  const offMix = deckSubscribe('audio.mixer', { interval_ms: 1000 }, update, (err) => {
    shape = '';
    el.innerHTML = `<span class="hint">${esc(err ? deckErrText(err) : 'The PC stopped sending the mixer.')}</span>`;
  });
  // older agents have no levels topic: the bars just stay empty
  const offLvl = deckSubscribe('audio.levels', { interval_ms: 100 }, levels, () => {});
  return () => { offMix(); offLvl(); };
}

// ------------------------------------------------------------- soundboard
function deckBoard(card) {
  const pads = card.querySelector('[data-pads]');
  const bvol = card.querySelector('[data-bvol]');
  const folder = card.querySelector('[data-folder]');
  let board = null;
  let dead = false;

  const vol = deckSlider(bvol, (v) => deckCall('soundboard.set_volume', { volume_pct: v }));

  async function load() {
    try {
      board = await deckCall('soundboard.list');
    } catch (e) {
      pads.innerHTML = `<span class="hint pads-empty">${esc(deckErrText(e))}</span>`;
      return;
    }
    if (dead) return;
    vol.set(Math.round(board.volume_pct));
    folder.textContent = `Sounds live in ${board.folder} on the PC.`;
    const canUpload = typeof GD.putBlob === 'function' && (deckCap('soundboard.upload') || {}).status === 'available';
    pads.innerHTML = board.items.map((it) => `
      <button type="button" class="pad" data-id="${esc(it.id)}" ${it.color ? `style="--pad:${esc(it.color)}"` : ''}>
        <b>${esc(it.name)}</b><span class="meta"><i class="glyph"></i>${esc(fmtDur(it.length_ms))}</span><i class="bar"></i></button>`).join('')
      + (canUpload ? `<label class="pad add">${SVG.files}<span>Add sound</span><input type="file" accept="audio/*,.mp3,.wav,.ogg,.flac,.m4a" hidden data-file></label>` : '')
      || '<span class="hint pads-empty">No sounds yet. Put audio files in the folder below on the PC.</span>';
    pads.querySelectorAll('.pad[data-id]').forEach((b) => {
      const it = board.items.find((x) => x.id === b.dataset.id);
      attachPress(b, {
        tap: async () => { try { await deckCall('soundboard.play', { id: it.id }); } catch (e) { toast(deckErrText(e), true); } },
        long: () => deckPadSheet(it, load),
      });
    });
    const file = pads.querySelector('[data-file]');
    if (file) file.addEventListener('change', () => { if (file.files[0]) deckUpload(file.files[0], load); file.value = ''; });
  }

  function playing(ev) {
    const now = new Map((ev.playing || []).map((p) => [p.id, p]));
    pads.querySelectorAll('.pad[data-id]').forEach((b) => {
      const p = now.get(b.dataset.id);
      b.classList.toggle('playing', !!p);
      b.querySelector('.bar').style.width = p && p.len_ms ? `${Math.min(100, (100 * p.pos_ms) / p.len_ms)}%` : '0';
    });
  }

  load();
  const stop = deckSubscribe('soundboard.playing', {}, playing);
  return () => { dead = true; stop(); };
}

function deckPadSheet(it, reload) {
  const s = openSheet(`<h2>Edit sound</h2><p class="sub">${esc(it.id)}</p>
    <input type="text" maxlength="200" value="${esc(it.name)}" data-name>
    <div class="row pad-vol"><span>Volume</span><input type="range" min="0" max="100" step="1" value="${Math.round(it.volume_pct)}" style="--v:${Math.round(it.volume_pct)}%" data-vol></div>
    <div class="row swatches">${SB_COLORS.map((c) => `<button type="button" class="sw${(it.color || '') === c ? ' on' : ''}" data-c="${c}" style="--c:${c || 'transparent'}" aria-label="${c || 'No colour'}"></button>`).join('')}</div>
    <div class="row"><button class="btn" data-save>Save</button><button class="btn ghost danger-ink" data-del>Move to trash</button><button class="btn ghost" data-close>Cancel</button></div>`);
  let color = it.color || '';
  const volIn = s.querySelector('[data-vol]');
  volIn.addEventListener('input', () => volIn.style.setProperty('--v', `${volIn.value}%`));
  s.querySelectorAll('.sw').forEach((b) => b.addEventListener('click', () => {
    color = b.dataset.c;
    s.querySelectorAll('.sw').forEach((x) => x.classList.toggle('on', x === b));
  }));
  s.querySelector('[data-save]').addEventListener('click', async () => {
    const name = s.querySelector('[data-name]').value.trim();
    const patch = { id: it.id, volume_pct: Number(volIn.value), color: color || null };
    if (name) patch.name = name;
    closeSheet();
    try { await deckCall('soundboard.update', patch); reload(); } catch (e) { toast(deckErrText(e), true); }
  });
  s.querySelector('[data-del]').addEventListener('click', async () => {
    closeSheet();
    const ask = { title: `Move ${it.name} to the trash?`, text: "It goes to the PC's trash, so it can be restored there.", ok: 'Move to trash' };
    if (!(await confirmSheet(ask.title, ask.text, ask.ok, true))) return;
    try { if (await deckCall('soundboard.delete', { id: it.id }, ask)) { toast('Moved to the trash'); reload(); } } catch (e) { toast(deckErrText(e), true); }
  });
}

async function deckUpload(file, reload) {
  const ext = (file.name.split('.').pop() || '').toLowerCase();
  const format = SB_FORMATS.includes(ext) ? ext : null;
  if (!format) { toast('That isn\'t a sound file the board plays (mp3, wav, ogg, flac or m4a).', true); return; }
  if (file.size > 8 * 1024 * 1024) { toast('A sound can be at most 8 MB.', true); return; }
  const name = file.name.replace(/\.[^.]+$/, '').slice(0, 200) || 'Sound';
  toast(`Adding ${name}…`);
  try {
    const t = await deckCall('soundboard.upload_token', { name, bytes: file.size, format });
    await GD.putBlob(DECK.host.id, t.path, new Uint8Array(await file.arrayBuffer()));
    toast(`Added ${name}`);
    reload();
  } catch (e) {
    toast(deckErrText(e), true);
  }
}
