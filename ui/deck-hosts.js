/* Cyber Networking › Hosts: every PC this deck is paired with. The one in use
   shows live health and opens its Health, Power, Services and Processes pages.
   The others can be switched to, or woken (Wake-on-LAN, sent by the deck) when
   they're off and the deck knows their MAC. One PC at a time, directly; the
   hub's inventory comes later (docs/CYBER.md step 6). */
'use strict';

if (typeof deckPage === 'function') deckPage({ id: 'hosts', label: 'Hosts', parent: 'cyber', icon: SVG.gear, order: 5, render: deckRenderHosts });

const HOST_TOOLS = [['health', 'Health'], ['power', 'Power'], ['services', 'Services'], ['processes', 'Processes']];

/** hosts (GD.hosts()) → cards: { id, name, addr, state, wake, use, tools }.
    pages are the page ids this PC offers (deckPages()), for the one in use. */
function hostCards(hosts, curId, pages) {
  return (hosts || []).map((h) => {
    const cur = h.id === curId;
    const state = cur ? 'in use' : h.online ? 'online' : 'offline';
    return {
      id: h.id, name: h.name, addr: h.addr, state,
      wake: !cur && !h.online && !!h.can_wake,
      use: !cur,
      tools: cur ? HOST_TOOLS.filter(([id]) => (pages || []).includes(id)) : [],
    };
  }).sort((a, b) => (b.state === 'in use') - (a.state === 'in use') || a.name.localeCompare(b.name));
}

/** One line of live health from a telemetry reading, or '' without one. */
function hostHealth(t) {
  if (!t) return '';
  const out = [];
  if (t.cpu && t.cpu.util_pct != null) out.push(`CPU ${Math.round(t.cpu.util_pct)}%`);
  const m = t.memory || {};
  if (m.used_bytes != null && m.total_bytes) out.push(`memory ${Math.round((100 * m.used_bytes) / m.total_bytes)}%`);
  if (t.uptime_s != null && typeof fmtUptime === 'function') out.push(`up ${fmtUptime(t.uptime_s)}`);
  return out.join(' · ');
}

function deckRenderHosts(sec) {
  let hosts = DECK.hosts || [];
  sec.innerHTML = `<div class="hs-grid" data-cards><span class="hint">Loading…</span></div>`;
  const box = sec.querySelector('[data-cards]');
  function draw() {
    const cards = hostCards(hosts, DECK.host && DECK.host.id, deckPages().map((p) => p.id));
    box.innerHTML = cards.map((c) => `
      <div class="card deck-card hs-card${c.state === 'in use' ? ' cur' : ''}" data-id="${esc(c.id)}">
        <div class="hs-top"><span class="status lv-${c.state === 'offline' ? '' : 'ok'}"><i></i></span>
          <div><b>${esc(c.name)}</b><span class="hint">${esc(c.addr || '')}</span></div>
          <span class="hs-state">${c.state}</span></div>
        ${c.state === 'in use' ? '<p class="hs-health hint" data-health></p><div class="hi-box" data-hist hidden></div>' : ''}
        <div class="hs-acts">
          ${c.tools.map(([id, l]) => `<button type="button" class="btn ghost" data-go="${id}">${l}</button>`).join('')}
          ${c.wake ? '<button type="button" class="btn" data-wake>Wake</button>' : ''}
          ${c.use ? `<button type="button" class="btn ghost" data-use>Use this PC</button>` : ''}
          ${c.state === 'offline' && !c.wake ? '<span class="hint">Off or unreachable. The deck learns its MAC for Wake-on-LAN once it has connected while the PC was on.</span>' : ''}
        </div>
      </div>`).join('') || deckNote('No PCs yet', 'Pair one from Add a PC.');
    const h = box.querySelector('[data-health]');
    if (h) h.textContent = hostHealth(DECK.tele) || 'No live health from this PC.';
    const hist = box.querySelector('[data-hist]');
    // the hub records each PC under its hostname (hello.host.name)
    if (hist && typeof deckHistory === 'function') deckHistory(hist, (DECK.hello && DECK.hello.host && DECK.hello.host.name) || (DECK.host && DECK.host.name));
  }
  async function load() {
    try { hosts = await GD.hosts(); DECK.hosts = hosts; } catch (e) { /* keep what we had */ }
    draw();
  }
  box.addEventListener('click', async (e) => {
    const card = e.target.closest('[data-id]');
    if (!card) return;
    const host = hosts.find((x) => x.id === card.dataset.id);
    const go = e.target.closest('[data-go]');
    if (go) { deckGo(go.dataset.go); return; }
    if (e.target.closest('[data-use]')) { deckUse(host); deckConnect(); return; }
    if (e.target.closest('[data-wake]')) {
      try { await GD.wake(host.id); toast(`Wake signal sent to ${host.name}. Give it 30 seconds.`); setTimeout(load, 30000); }
      catch (err) { toast(`Couldn't wake ${host.name}: ${deckErrText(err)}`, true); }
    }
  });
  draw();
  load();
  const offTele = deckOnTele((t) => { const h = box.querySelector('[data-health]'); if (h) h.textContent = hostHealth(t) || 'No live health from this PC.'; });
  const timer = setInterval(() => { if (!document.hidden) load(); }, 20000);
  return () => { offTele(); clearInterval(timer); };
}

if (typeof module !== 'undefined') module.exports = { hostCards, hostHealth, HOST_TOOLS };
