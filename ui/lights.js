'use strict';
// Lighting: the board's fan and strip headers. Each needs the number of LEDs
// plugged into it, and at 0 it stays dark. Uses app.js's helpers: S, api, esc,
// toast, haptic, attachPress, openSheet, refreshState.

const LIGHTS_SUB = 'Each header on the motherboard needs its number of LEDs: the small lights inside the fans. That isn\'t the number of fans, because one fan has many.';

// The Lighting card's button and line. st.lights is missing on an older PC
// server and null while OpenRGB isn't answering: the card then looks as it did.
function updateLightsCard(card, st) {
  const btn = card.querySelector('[data-headers]'), sub = card.querySelector('[data-sub]');
  const l = st && st.lights;
  btn.hidden = !l || !l.headers;
  const dark = l ? l.dark : 0, unchecked = l ? l.unchecked : 0;
  btn.classList.toggle('attn', dark > 0);
  btn.firstChild.textContent = dark ? 'Set up' : 'Headers';
  sub.textContent = dark ? `${dark} fan header${dark > 1 ? 's' : ''} set to 0 LEDs` : unchecked ? 'LED count not checked' : '';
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

async function lightsSheet() {
  let heads = [], room = 256, cur = 0, n = 1, finding = false, open = true;
  let sending = false, queued = false, keep = 0;
  const post = (body) => api('/lights', { method: 'POST', body });
  const stop = () => { clearInterval(keep); if (finding) { finding = false; return post({ op: 'cancel' }).catch(() => {}); } return Promise.resolve(); };
  const sh = openSheet(`<h2>Fan and strip lights</h2><p class="sub">${LIGHTS_SUB}</p><div data-body><p class="hint">Asking OpenRGB…</p></div>`,
    { onClose: () => { open = false; stop().then(() => setTimeout(refreshState, 1500)); } });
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
    const need = heads.findIndex((h) => !h.leds && !h.empty), check = heads.findIndex((h) => h.leds && !h.checked);
    pick(need >= 0 ? need : Math.max(0, check));
  } catch (e) { if (open) body.innerHTML = `<p class="why">${esc(e.message)}</p>`; }
}
