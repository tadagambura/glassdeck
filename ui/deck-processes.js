/* Processes: what's running on the PC, live, by processor or memory use, with
   a way to end one (process.end asks first; system processes can't be ended). */
'use strict';

deckPage({ id: 'processes', label: 'Processes', parent: 'home', icon: SVG.task, cap: 'process.list', order: 10, render: deckRenderProcesses });

function deckRenderProcesses(sec) {
  let sort = store.get('deckProcSort', 'cpu');
  let filter = '';
  let last = null;
  let stop = null;
  const LIMIT = 80;

  sec.innerHTML = `
    <div class="card deck-card deck-wide pr-card">
      <div class="pr-tools">
        <input type="search" class="pr-search" placeholder="Find a process" autocomplete="off" spellcheck="false" data-q>
        <div class="seg" data-sort>${[['cpu', 'Processor'], ['memory', 'Memory'], ['name', 'Name']]
          .map(([k, l]) => `<button type="button" data-k="${k}" class="${k === sort ? 'on' : ''}">${l}</button>`).join('')}</div>
      </div>
      <div class="pr-head"><span>Name</span><span>User</span><span class="num">CPU</span><span class="num">Memory</span></div>
      <div class="pr-rows" data-rows><span class="hint">Loading…</span></div>
      <span class="hint" data-foot></span>
    </div>`;
  const rows = sec.querySelector('[data-rows]');
  const foot = sec.querySelector('[data-foot]');

  function draw() {
    if (!last) return;
    const q = filter.trim().toLowerCase();
    const list = (last.processes || []).filter((p) => !q || p.name.toLowerCase().includes(q) || String(p.pid) === q
      || (p.app_id || '').toLowerCase().includes(q) || (p.user || '').toLowerCase() === q);
    rows.innerHTML = list.map((p) => `
      <button type="button" class="pr-row${p.protected ? ' prot' : ''}" data-pid="${p.pid}">
        <span class="pr-name"><b>${esc(p.name)}</b><em>${p.pid}${p.threads > 1 ? ` · ${p.threads} threads` : ''}</em></span>
        <span class="pr-user">${esc(p.user || '')}</span>
        <span class="num${p.cpu_pct >= 50 ? ' hot' : ''}">${p.cpu_pct == null ? '–' : p.cpu_pct.toFixed(1)}%</span>
        <span class="num">${fmtBytes(p.mem_bytes)}</span>
      </button>`).join('') || `<span class="hint">${q ? 'Nothing matches.' : 'No processes.'}</span>`;
    foot.textContent = `${list.length} shown of ${last.total} running${q ? '' : `, top ${LIMIT} by ${sort === 'name' ? 'name' : sort === 'cpu' ? 'processor' : 'memory'}`}`;
  }

  function listen() {
    if (stop) stop();
    stop = deckSubscribe('process.list', { interval_ms: 2000, sort, limit: LIMIT }, (d) => { last = d; draw(); }, (err) => {
      rows.innerHTML = `<span class="hint">${esc(err ? deckErrText(err) : 'The PC stopped sending the list.')}</span>`;
    });
  }

  sec.querySelector('[data-q]').addEventListener('input', (e) => { filter = e.target.value; draw(); });
  sec.querySelector('[data-sort]').addEventListener('click', (e) => {
    const b = e.target.closest('button[data-k]');
    if (!b || b.dataset.k === sort) return;
    sort = b.dataset.k;
    store.set('deckProcSort', sort);
    sec.querySelectorAll('[data-sort] button').forEach((x) => x.classList.toggle('on', x === b));
    listen();
  });
  rows.addEventListener('click', (e) => {
    const b = e.target.closest('[data-pid]');
    const p = b && last && last.processes.find((x) => String(x.pid) === b.dataset.pid);
    if (p) deckProcSheet(p);
  });

  listen();
  return () => { if (stop) stop(); };
}

function deckProcSheet(p) {
  const row = (k, v) => (v == null || v === '' ? '' : `<div class="deck-kv"><span>${esc(k)}</span><b>${esc(v)}</b></div>`);
  const canEnd = !p.protected && !!deckCap('process.list');
  const s = openSheet(`<h2>${esc(p.name)}</h2><p class="sub">Process ${p.pid}${p.user ? ` · ${esc(p.user)}` : ''}</p>
    <div class="deck-kvs">${row('Processor', p.cpu_pct == null ? null : `${p.cpu_pct.toFixed(1)}%`)}${row('Memory', fmtBytes(p.mem_bytes))}
      ${row('Threads', p.threads)}${row('App', p.app_id)}</div>
    ${p.protected ? '<p class="deck-p">This is part of the system or of GlassDeck, so the deck won\'t end it.</p>' : ''}
    <div class="row">${canEnd ? '<button class="btn danger" data-end>End process</button>' : ''}<button class="btn ghost" data-close>Close</button></div>`);
  const end = s.querySelector('[data-end]');
  if (!end) return;
  end.addEventListener('click', async () => {
    closeSheet();
    // process.end is "consequential": the PC doesn't ask, so the deck does
    const ask = { title: `End ${p.name}?`, text: "It gets 5 seconds to close by itself, then it's stopped. Anything unsaved in it is lost.", ok: 'End it' };
    if (!(await confirmSheet(ask.title, ask.text, ask.ok, true))) return;
    try {
      const r = await deckCall('process.end', { pid: p.pid, start_ticks: p.start_ticks }, ask);
      if (r) toast(r.how === 'killed' ? `${p.name} didn't close, so it was stopped` : `${p.name} closed`);
    } catch (e) {
      toast(deckErrText(e), true);
    }
  });
}
