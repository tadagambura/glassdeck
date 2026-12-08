'use strict';
// Lighting: effects per device, and the board's fan and strip headers. Each
// header needs the number of LEDs plugged into it, and at 0 it stays dark. Uses
// app.js's helpers: S, api, esc, toast, haptic, attachPress, openSheet,
// closeSheet, refreshState, buildWheel, cleanHex.

const EFFECTS = { off: 'Off', static: 'Static', breathing: 'Breathing', cycle: 'Colour cycle', rainbow: 'Rainbow', wave: 'Wave' };
const EFFECT_COLOR = ['static', 'breathing', 'wave'];
const EFFECT_SPEED = ['breathing', 'cycle', 'rainbow', 'wave'];

const LIGHTS_SUB = 'Each header on the motherboard needs its number of LEDs: the small lights inside the fans. That isn\'t the number of fans, because one fan has many.';

// The Lighting card's buttons and line. st.lights is missing on an older PC
// server and null while OpenRGB isn't answering: the card then looks as it did.
function updateLightsCard(card, st) {
  const btn = card.querySelector('[data-headers]'), sub = card.querySelector('[data-sub]');
  const l = st && st.lights;
  const dark = l ? l.dark : 0, unchecked = l ? l.unchecked : 0;
  card.querySelector('[data-effects]').hidden = !l || !l.parts;
  // once the headers are set up, they're reached from the effects sheet
  btn.hidden = !l || !l.headers || (!dark && !!l.parts);
  btn.classList.toggle('attn', dark > 0);
  btn.firstChild.textContent = dark ? 'Set up' : 'Headers';
  sub.textContent = dark ? `${dark} fan header${dark > 1 ? 's' : ''} set to 0 LEDs` : unchecked ? 'LED count not checked'
    : l && l.profile ? l.profile : l && l.effect ? (l.effect === 'mixed' ? 'Different effects' : EFFECTS[l.effect] || '') : '';
  sub.classList.toggle('attn', dark > 0);
}

const lightsWait = (ms) => new Promise((r) => setTimeout(r, ms));

// Changes run in the background on the PC; this waits for the last one.
async function lightsSettled(first) {
  let l = first || await api('/lights');
  for (let i = 0; i < 60 && l.busy; i++) { await lightsWait(300); l = await api('/lights'); }
  if (l.busy) throw new Error('OpenRGB is taking too long. Try again in a minute.');
  return l;
}

// first: the header to open with. then: what to open when this is closed.
async function lightsSheet(first, then) {
  let heads = [], room = 256, cur = 0, n = 1, finding = false, open = true;
  let sending = false, queued = false, keep = 0;
  const post = (body) => api('/lights', { method: 'POST', body });
  const stop = () => { clearInterval(keep); if (finding) { finding = false; return post({ op: 'cancel' }).catch(() => {}); } return Promise.resolve(); };
  const sh = openSheet(`<h2>Fan and strip lights</h2><p class="sub">${LIGHTS_SUB}</p><div data-body><p class="hint">Asking OpenRGB…</p></div>`,
    { onClose: () => { open = false; stop().then(() => { setTimeout(refreshState, 1500); if (then) then(); }); } });
  const body = sh.querySelector('[data-body]');
  const why = (msg) => { const w = open && sh.querySelector('[data-why]'); if (w) { w.textContent = msg || ''; w.hidden = !msg; } };

  // Only the newest position is sent, one request at a time.
  const mark = async () => {
    if (sending) { queued = true; return; }
    sending = true;
    try {
      do {
        queued = false;
        const h = heads[cur];
        const r = await post({ op: 'find', device: h.device, zone: h.zone, at: n });
        if (r.lights.error) why(r.lights.error);
      } while (queued && finding);
    } catch (e) { why(e.message); }
    sending = false;
  };

  const limit = () => (finding ? Math.min(room, heads[cur].max) : heads[cur].max);
  const setN = (v) => {
    n = Math.max(1, Math.min(limit(), Math.round(v) || 1));
    sh.querySelector('[data-n]').value = n;
    if (finding) mark();
  };

  const draw = () => {
    const h = heads[cur];
    const state = h.empty ? 'Marked as empty.'
      : !h.leds ? 'Set to 0 LEDs, so anything plugged in here stays dark.'
        : h.checked ? `Set to ${h.leds} LED${h.leds > 1 ? 's' : ''}.`
          : `Set to ${h.leds} in OpenRGB and not checked yet. If that's the number of fans, find the right one by eye.`;
    body.innerHTML = `${heads.length > 1 ? `<div class="seg ctabs">${heads.map((x, i) => `<button type="button" data-i="${i}" class="${i === cur ? 'on' : ''}">${esc(x.name || x.zone)}</button>`).join('')}</div>` : ''}
      <p class="lh-state${!h.leds && !h.empty ? ' attn' : ''}">${esc(h.name ? `${h.zone}: ${state}` : state)}</p>
      <div class="lh-grid">
        <div><label for="lhName">What's plugged in</label><input id="lhName" type="text" maxlength="24" data-name placeholder="Case fans, AIO…" value="${esc(h.name)}"></div>
        <div><label for="lhN">LEDs on this header (not fans)</label>
          <div class="lh-step"><button class="key" type="button" data-d="-10">−10</button><button class="key" type="button" data-d="-1" aria-label="One less">−1</button>
            <input id="lhN" type="tel" inputmode="numeric" maxlength="4" data-n value="${n}">
            <button class="key" type="button" data-d="1" aria-label="One more">+1</button><button class="key" type="button" data-d="10">+10</button></div></div>
      </div>
      <p class="hint lh-how" data-how></p>
      <p class="why" data-why hidden></p>
      <div class="row lh-foot"><button class="btn ghost" type="button" data-find></button>
        ${h.leds || h.empty ? '' : '<button class="btn ghost" type="button" data-empty>Nothing plugged in</button>'}<button class="btn" type="button" data-save>Save</button></div>`;
    showFinding();
    body.querySelectorAll('.ctabs button').forEach((b) => b.addEventListener('click', async () => { await stop(); if (open) pick(+b.dataset.i); }));
    body.querySelectorAll('[data-d]').forEach((b) => attachPress(b, { scale: false, tap: () => { haptic(6); setN(n + +b.dataset.d); } }));
    body.querySelector('[data-n]').addEventListener('change', (e) => setN(+e.target.value));
    body.querySelector('[data-find]').addEventListener('click', () => {
      why('');
      if (finding) { stop(); showFinding(); return; }
      finding = true; showFinding(); setN(n);
      // the PC puts the header back if it hears nothing for a minute
      keep = setInterval(() => { if (finding) mark(); }, 20000);
    });
    const save = async (op, btn) => {
      const x = heads[cur], name = body.querySelector('[data-name]').value.trim();
      if (op === 'set') n = Math.max(1, Math.min(x.max, Math.round(+body.querySelector('[data-n]').value) || 1));
      clearInterval(keep); finding = false;
      btn.classList.add('busy'); why('');
      try {
        // a marker still on its way must not land after the save
        while (sending) await lightsWait(50);
        const r = await post({ op, device: x.device, zone: x.zone, name, leds: n });
        const l = await lightsSettled(r.lights);
        if (l.error) throw new Error(l.error);
        if (r.message) toast(r.message);
        refreshState();
        if (!open) return;
        if (then) { closeSheet(); return; }
        heads = l.headers;
        // on to the next header that still needs it
        const next = heads.findIndex((y) => !y.leds && !y.empty);
        pick(next >= 0 ? next : Math.min(cur, heads.length - 1));
      } catch (e) { btn.classList.remove('busy'); showFinding(); why(e.message); }
    };
    body.querySelector('[data-save]').addEventListener('click', (e) => save('set', e.currentTarget));
    const empty = body.querySelector('[data-empty]');
    if (empty) empty.addEventListener('click', (e) => save('empty', e.currentTarget));
  };

  function showFinding() {
    body.querySelector('[data-find]').textContent = finding ? 'Stop' : 'Find it by eye';
    body.querySelector('[data-how]').innerHTML = finding
      ? 'Look at the fans: one LED is <b class="lh-red">red</b> and the ones before it are <b class="lh-blue">blue</b>. Move red to the <b>very last</b> LED, then save. If red disappears, go back. If several fans look the same, they share one signal: count just one of them.'
      : 'Don\'t know the number? <b>Find it by eye</b> lights the LEDs one by one, so you can see where they end.';
  }

  function pick(i) { cur = i; n = Math.max(1, heads[i].leds); draw(); }

  try {
    const l = await lightsSettled(await api('/lights?fresh=1'));
    if (!open) return;
    heads = l.headers; room = l.room || room;
    if (!l.ok || !heads.length) {
      body.innerHTML = `<p class="hint">${l.ok ? 'OpenRGB found no headers that need setting up.' : 'OpenRGB isn\'t answering on the PC.'}</p>`;
      return;
    }
    const asked = first ? heads.findIndex((h) => h.device === first.device && h.zone === first.zone) : -1;
    if (asked >= 0) { pick(asked); return; }
    const need = heads.findIndex((h) => !h.leds && !h.empty), check = heads.findIndex((h) => h.leds && !h.checked);
    pick(need >= 0 ? need : Math.max(0, check));
  } catch (e) { if (open) body.innerHTML = `<p class="why">${esc(e.message)}</p>`; }
}

// An effect for each device and header, or one for all of them. Every change
// goes to the lights at once.
async function effectsSheet(start) {
  let parts = [], order = [], profiles = null, active = '', cur = -1, open = true, look, sending = false, queued = null;
  const sh = openSheet('<h2>Lighting</h2><div data-body><p class="hint">Asking OpenRGB…</p></div>', { onClose: () => { open = false; setTimeout(refreshState, 800); } });
  const body = sh.querySelector('[data-body]');
  const why = (msg) => { const w = open && body.querySelector('[data-why]'); if (w) { w.textContent = msg || ''; w.hidden = !msg; } };
  const chosen = () => (cur < 0 ? parts : [parts[cur]]);

  // Only the newest change is sent, one at a time.
  const send = async () => {
    const p = parts[cur];
    queued = { op: 'look', ...(p ? { device: p.device, zone: p.zone } : { all: true }), ...look };
    if (sending) return;
    sending = true; why('');
    while (queued) {
      const b = queued; queued = null;
      try {
        const l = await lightsSettled((await api('/lights', { method: 'POST', body: b })).lights);
        // a part without the effect got the closest one it has
        for (const x of l.parts || []) { const y = parts.find((z) => z.device === x.device && z.zone === x.zone); if (y) y.look = x.look; }
        active = l.profile || ''; showProfiles();
        if (l.error) throw new Error(l.error);
      } catch (e) { why(e.message); }
    }
    sending = false;
  };

  const draw = () => {
    const sel = chosen(), effects = order.filter((e) => sel.some((p) => p.effects.includes(e)));
    const p = parts[cur], header = p && p.zone && p.zone !== '*';
    body.innerHTML = `${parts.length > 1 ? `<div class="seg ctabs lx-parts">${[{ name: 'All' }, ...parts].map((x, i) => `<button type="button" data-i="${i - 1}" class="${i - 1 === cur ? 'on' : ''}">${esc(x.name)}</button>`).join('')}</div>` : ''}
      <div class="lx-row"><div class="chips">${effects.map((e) => `<button type="button" data-e="${e}">${EFFECTS[e] || esc(e)}</button>`).join('')}</div>
        ${header ? `<button class="pill-btn" type="button" data-count>${p.leds} LEDs${SVG.chevron}</button>` : ''}</div>
      <div class="lx-tune">
        <div class="lx-color" data-color><div class="wheel"><i class="thumb"></i></div>
          <div class="hexrow"><i class="prev"></i><input class="hexin" type="text" maxlength="7" spellcheck="false" autocomplete="off" aria-label="Colour code"></div></div>
        <div class="lx-sliders">
          <div class="row pad-vol" data-for="brightness"><span>Brightness</span><input type="range" min="5" max="100" step="5" data-k="brightness" aria-label="Brightness"><b></b></div>
          <div class="row pad-vol" data-for="speed"><span>Speed</span><input type="range" min="0" max="100" step="5" data-k="speed" aria-label="Speed"><b></b></div>
        </div>
      </div>
      <div class="lx-ask" data-ask hidden><p></p><button class="btn" type="button">Check the count</button></div>
      <p class="why" data-why hidden></p>
      ${profiles ? '<div class="lx-prof" data-prof></div>' : ''}`;
    showProfiles();
    body.querySelectorAll('[data-i]').forEach((b) => b.addEventListener('click', () => pick(+b.dataset.i)));
    body.querySelectorAll('[data-e]').forEach((b) => b.addEventListener('click', () => {
      const e = b.dataset.e, guess = chosen().find((x) => (x.count || []).includes(e));
      haptic(8); ask(guess, e);
      if (guess) return;
      look.effect = e; show(); send();
    }));
    const color = body.querySelector('[data-color]');
    buildWheel(color, (hex) => { haptic(10); look.color = hex; if (look.effect) send(); }, look.color);
    body.querySelectorAll('[data-k]').forEach((r) => {
      const paint = () => { r.style.setProperty('--v', `${((r.value - r.min) / (r.max - r.min)) * 100}%`); r.nextElementSibling.textContent = `${r.value}%`; };
      r.value = look[r.dataset.k]; paint();
      r.addEventListener('input', paint);
      r.addEventListener('change', () => { look[r.dataset.k] = +r.value; if (look.effect) send(); });
    });
    const count = body.querySelector('[data-count]');
    if (count) count.addEventListener('click', () => toHeaders(p));
    show();
  };

  // Saved looks of all the lights: tap to switch, hold to delete.
  function showProfiles() {
    const box = open && body.querySelector('[data-prof]');
    if (!box) return;
    box.innerHTML = `<span>Profiles</span><div class="chips">${profiles.map((n, i) => `<button type="button" data-p="${i}" class="${n === active ? 'on' : ''}">${esc(n)}</button>`).join('')}<button type="button" data-new>Save as…</button></div>`;
    box.querySelectorAll('[data-p]').forEach((b) => {
      const name = profiles[+b.dataset.p];
      attachPress(b, { scale: false, tap: () => { haptic(8); profile('use', name); }, long: () => manage(name) });
    });
    box.querySelector('[data-new]').addEventListener('click', () => nameProfile('', 'Save'));
  }

  async function profile(what, name) {
    why('');
    try {
      const r = await api('/lights', { method: 'POST', body: { op: 'profile', do: what, name } });
      const l = await lightsSettled(r.lights);
      if (r.message && what !== 'use') toast(r.message);
      if (!open) return;
      parts = l.parts || []; profiles = l.profiles || []; active = l.profile || '';
      pick(Math.min(cur, parts.length - 1));
      if (l.error) why(l.error);
    } catch (e) { why(e.message); }
  }

  // The profile row turns into a small form, so the lights stay in view.
  function nameProfile(name, label) {
    const box = body.querySelector('[data-prof]');
    box.innerHTML = `<input type="text" maxlength="24" placeholder="Gaming, Movie night…" value="${esc(name)}" aria-label="Profile name"><button class="btn" type="button">${label}</button><button class="btn ghost" type="button">Cancel</button>`;
    const inp = box.querySelector('input'), [ok, no] = box.querySelectorAll('button');
    const go = () => { const n = inp.value.trim(); if (n) profile('save', n); else inp.focus(); };
    inp.addEventListener('keydown', (e) => { if (e.key === 'Enter') go(); });
    ok.addEventListener('click', go); no.addEventListener('click', showProfiles);
    inp.focus();
  }

  function manage(name) {
    const box = body.querySelector('[data-prof]');
    box.innerHTML = `<span>${esc(name)}</span><button class="btn ghost" type="button">Replace with this look</button><button class="btn danger" type="button">Delete</button><button class="btn ghost" type="button">Cancel</button>`;
    const [put, del, no] = box.querySelectorAll('button');
    put.addEventListener('click', () => profile('save', name)); del.addEventListener('click', () => profile('delete', name)); no.addEventListener('click', showProfiles);
  }

  // An effect that moves along the LEDs looks wrong if their number is a guess.
  function ask(p, e) {
    const a = body.querySelector('[data-ask]');
    a.hidden = !p;
    if (!p) return;
    a.querySelector('p').textContent = `${EFFECTS[e]} moves along the LEDs, so it needs the right number of them. ${p.name} is set to ${p.leds}, which hasn't been checked yet.`;
    a.querySelector('button').onclick = () => toHeaders(p);
  }

  function toHeaders(p) {
    const back = cur < 0 ? null : { device: p.device, zone: p.zone };
    closeSheet();
    lightsSheet({ device: p.device, zone: p.zone || undefined }, () => effectsSheet(back));
  }

  // What the chosen effect can be tuned with; the rest keeps its place.
  function show() {
    body.querySelectorAll('[data-e]').forEach((b) => b.classList.toggle('on', b.dataset.e === look.effect));
    const dim = (el, off) => { el.classList.toggle('lx-off', off); el.querySelectorAll('input').forEach((i) => { i.disabled = off; }); };
    const none = !look.effect;
    dim(body.querySelector('[data-color]'), none || !EFFECT_COLOR.includes(look.effect));
    dim(body.querySelector('[data-for="brightness"]'), none || look.effect === 'off');
    dim(body.querySelector('[data-for="speed"]'), none || !EFFECT_SPEED.includes(look.effect));
  }

  function pick(i) {
    cur = i;
    const looks = chosen().map((p) => p.look), first = looks.find(Boolean);
    look = { effect: '', color: cleanHex((S.state && S.state.rgb) || '') || '64D2FF', brightness: 100, speed: 50, ...first };
    if (look.color === '000000') look.color = '64D2FF';
    // "All" shows an effect as chosen only if everything has it
    if (looks.some((l) => !l || l.effect !== look.effect)) look.effect = '';
    draw();
  }

  try {
    const l = await lightsSettled(await api('/lights?fresh=1'));
    if (!open) return;
    parts = l.parts || []; order = l.effects || []; profiles = l.profiles || null; active = l.profile || '';
    if (!l.ok || !parts.length) { body.innerHTML = `<p class="hint">${l.ok ? 'OpenRGB found no lights.' : 'OpenRGB isn\'t answering on the PC.'}</p>`; return; }
    pick(start ? parts.findIndex((p) => p.device === start.device && p.zone === start.zone) : parts.length > 1 ? -1 : 0);
  } catch (e) { if (open) body.innerHTML = `<p class="why">${esc(e.message)}</p>`; }
}
