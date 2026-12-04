/* Services: the PC's systemd services, system-wide and the user's own, with
   their state, and a way to start, stop, restart, enable or disable one.
   Start, stop and restart are "consequential": the PC doesn't ask, so the deck
   does. Enable and disable are "destructive": the PC asks through deckCall.
   Protected units (the desktop, D-Bus, networking, GlassDeck) can't be stopped. */
'use strict';

if (typeof deckPage === 'function') deckPage({ id: 'services', label: 'Services', parent: 'cyber', more: true, icon: SVG.gear, cap: 'services', order: 25, render: deckRenderServices });

const SV_FILTERS = [['running', 'Running'], ['failed', 'Failed'], ['all', 'All']];

function deckRenderServices(sec) {
  let filter = store.get('deckSvcFilter', 'running');
  let q = '';
  let last = null;
  sec.innerHTML = `
    <div class="card deck-card deck-wide pr-card">
      <div class="pr-tools">
        <input type="search" class="pr-search" placeholder="Find a service" autocomplete="off" spellcheck="false" data-q>
        <div class="seg" data-f>${SV_FILTERS.map(([k, l]) => `<button type="button" data-k="${k}" class="${k === filter ? 'on' : ''}">${l}</button>`).join('')}</div>
        <button type="button" class="btn ghost" data-reload>Refresh</button>
      </div>
      <div class="pr-rows" data-rows><span class="hint">Loading…</span></div>
      <span class="hint" data-foot></span>
    </div>`;
  const rows = sec.querySelector('[data-rows]'), foot = sec.querySelector('[data-foot]');

  const state = (u) => (u.active === 'failed' ? 'bad' : u.active === 'active' ? 'ok' : u.active.endsWith('ing') ? 'warn' : '');
  function draw() {
    if (!last) return;
    const s = q.trim().toLowerCase();
    const list = last.units.filter((u) => (filter === 'all' || (filter === 'failed' ? u.active === 'failed' : u.active === 'active'))
      && (!s || u.name.toLowerCase().includes(s) || (u.description || '').toLowerCase().includes(s)));
    rows.innerHTML = list.map((u) => `
      <button type="button" class="pr-row sv-row" data-name="${esc(u.name)}" data-bus="${u.bus}">
        <span class="pr-name"><b>${esc(u.name.replace(/\.service$/, ''))}</b><em>${esc(u.description || '')}</em></span>
        <span class="sv-bus">${u.bus === 'user' ? 'Yours' : 'System'}</span>
        <span class="sv-state ${state(u)}">${esc(u.active)}${u.sub && u.sub !== u.active ? ` · ${esc(u.sub)}` : ''}</span>
        <span class="sv-en">${esc(u.enabled || '')}</span>
      </button>`).join('') || `<span class="hint">${s ? 'Nothing matches.' : filter === 'failed' ? 'Nothing has failed.' : 'No services.'}</span>`;
    const missing = ['system', 'user'].filter((b) => !last.buses[b]);
    foot.textContent = `${list.length} shown of ${last.units.length}${missing.length ? ` · the ${missing.join(' and ')} manager didn't answer` : ''}`;
  }

  async function load() {
    try { last = await deckCall('services.list', { bus: 'all' }); draw(); }
    catch (e) { rows.innerHTML = `<span class="hint">${esc(deckErrText(e))}</span>`; }
  }

  sec.querySelector('[data-q]').addEventListener('input', (e) => { q = e.target.value; draw(); });
  sec.querySelector('[data-reload]').addEventListener('click', load);
  sec.querySelector('[data-f]').addEventListener('click', (e) => {
    const b = e.target.closest('button[data-k]');
    if (!b) return;
    filter = b.dataset.k; store.set('deckSvcFilter', filter);
    sec.querySelectorAll('[data-f] button').forEach((x) => x.classList.toggle('on', x === b));
    draw();
  });
  rows.addEventListener('click', (e) => {
    const b = e.target.closest('[data-name]');
    const u = b && last && last.units.find((x) => x.name === b.dataset.name && x.bus === b.dataset.bus);
    if (u) deckSvcSheet(u, load);
  });
  load();
  const t = setInterval(() => { if (!document.hidden) load(); }, 10000);
  return () => clearInterval(t);
}

/** What a service can do from its state: [verb, label, danger]. */
function deckSvcVerbs(u) {
  const on = u.active === 'active' || u.active === 'activating' || u.active === 'reloading';
  const v = on ? [['restart', 'Restart'], ['stop', 'Stop', true]] : [['start', 'Start']];
  if (u.enabled === 'enabled') v.push(['disable', "Don't start at boot", true]);
  else if (u.enabled === 'disabled') v.push(['enable', 'Start at boot']);
  return u.protected ? v.filter(([k]) => k === 'start' || k === 'enable') : v;
}

const SV_ASK = {
  start: (n) => ({ title: `Start ${n}?`, text: 'It runs until it stops or the PC restarts.', ok: 'Start' }),
  stop: (n) => ({ title: `Stop ${n}?`, text: 'Whatever it does stops until it is started again.', ok: 'Stop' }),
  restart: (n) => ({ title: `Restart ${n}?`, text: 'It stops and starts again. Anything using it may drop for a moment.', ok: 'Restart' }),
  enable: (n) => ({ title: `Start ${n} at boot?`, text: 'It will start every time the PC starts.', ok: 'Start at boot' }),
  disable: (n) => ({ title: `Stop starting ${n} at boot?`, text: "It won't start by itself any more. It keeps running for now.", ok: "Don't start at boot" }),
};

function deckSvcSheet(u, reload) {
  const row = (k, v) => (v ? `<div class="deck-kv"><span>${esc(k)}</span><b>${esc(v)}</b></div>` : '');
  const verbs = deckSvcVerbs(u);
  const s = openSheet(`<h2>${esc(u.name.replace(/\.service$/, ''))}</h2><p class="sub">${esc(u.description || u.name)}</p>
    <div class="deck-kvs">${row('State', `${u.active} · ${u.sub}`)}${row('At boot', u.enabled)}${row('Manager', u.bus === 'user' ? 'Your own (systemctl --user)' : 'System')}${row('Loaded', u.load)}</div>
    ${u.protected ? '<p class="deck-p">This keeps the PC usable from here (the desktop, the network or GlassDeck), so the deck won\'t stop or disable it.</p>' : ''}
    ${u.bus === 'system' ? '<p class="hint">System services usually need an administrator on the PC. If it says no, run the same command there with sudo.</p>' : ''}
    <div class="row">${verbs.map(([k, l, d]) => `<button class="btn ${d ? 'danger' : ''}" data-v="${k}">${esc(l)}</button>`).join('')}<button class="btn ghost" data-close>Close</button></div>`);
  s.querySelectorAll('[data-close]').forEach((b) => b.addEventListener('click', closeSheet));
  s.querySelectorAll('[data-v]').forEach((b) => b.addEventListener('click', async () => {
    const verb = b.dataset.v, name = u.name.replace(/\.service$/, '');
    const ask = SV_ASK[verb](name);
    closeSheet();
    // start, stop and restart are consequential: the PC doesn't ask, so the deck does
    if (['start', 'stop', 'restart'].includes(verb) && !(await confirmSheet(ask.title, ask.text, ask.ok, verb === 'stop'))) return;
    try {
      const r = await deckCall(`services.${verb}`, { name: u.name, bus: u.bus }, ask);
      if (r) { toast(`${ask.ok}: ${name}`); reload(); }
    } catch (e) { toast(deckErrText(e), true); }
  }));
}

if (typeof module !== 'undefined') module.exports = { deckSvcVerbs };
