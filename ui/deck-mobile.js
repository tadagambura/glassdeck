/* Displays › Mobile Display: Archie's own screen from anywhere. Separate from
   Extra Display (this deck as a second monitor). Away from home the deck
   reaches Tada's PCs over the tailnet, so each card offers:
   - Power on / Shut down, sent by a paired PC that stays on at home (the N95,
     net.wake / net.shutdown for its config's known hosts), or Wake-on-LAN from
     the deck itself when no such PC answers;
   - Remote desktop: opens the PC's screen in the system's RDP client (mstsc on
     a Windows deck) at the address the deck already uses for it. */
'use strict';

if (typeof deckPage === 'function') deckPage({ id: 'mobile-display', label: 'Mobile Display', parent: 'displays', icon: SVG.monitor, cap: null, order: 2, render: deckRenderMobile });

/** "name:8788", "1.2.3.4:8788" or "[::1]:8788" → the host part for RDP. */
function mobileRdpTarget(addr) {
  const a = String(addr || '').trim();
  if (!a) return '';
  if (a.startsWith('[')) return a.slice(0, a.indexOf(']') + 1);
  return a.split(':')[0];
}

const lc = (s) => String(s || '').toLowerCase();

/** paired hosts (GD.hosts()) + known hosts per gateway ({ gatewayId: snapshot.known })
    → cards: { key, name, state, via, viaName, wake, shutdown, rdp, hostId }.
    A known host matches a paired one by name, without case. A gateway is only
    used while it's online; the first online one that can act wins. */
function mobileCards(hosts, knownBy) {
  hosts = hosts || [];
  const byId = new Map(hosts.map((h) => [h.id, h]));
  const cards = new Map();
  for (const [gw, known] of Object.entries(knownBy || {})) {
    const g = byId.get(gw);
    if (!g || !g.online) continue;
    for (const k of known || []) {
      if (!k || !k.host || (!k.can_wake && !k.can_shutdown)) continue;
      if (lc(k.host) === lc(g.name)) continue; // a PC can't power itself on
      const key = lc(k.host);
      if (cards.has(key)) continue;
      const h = hosts.find((x) => lc(x.name) === key) || null;
      cards.set(key, { key, name: h ? h.name : k.host, knownName: k.host, hostId: h ? h.id : null, addr: h ? h.via || h.addr : '',
        online: !!(h && h.online), via: gw, viaName: g.name, canWake: !!k.can_wake, canShut: !!k.can_shutdown, deckWake: false });
    }
  }
  // paired PCs no gateway covers: the deck's own Wake-on-LAN (works at home only)
  for (const h of hosts) {
    if (cards.has(lc(h.name))) continue;
    if (h.online && (knownBy || {})[h.id]) continue; // a gateway stays on at home; nothing to do for it here
    cards.set(lc(h.name), { key: lc(h.name), name: h.name, knownName: h.name, hostId: h.id, addr: h.via || h.addr, online: !!h.online,
      via: null, viaName: '', canWake: false, canShut: false, deckWake: !!h.can_wake });
  }
  return [...cards.values()].map((c) => ({
    key: c.key, name: c.name, knownName: c.knownName, hostId: c.hostId, via: c.via, viaName: c.viaName,
    state: c.online ? 'online' : c.hostId ? 'off or away' : 'not paired',
    wake: !c.online && (c.canWake || c.deckWake),
    wakeBy: !c.online && c.canWake ? 'gateway' : !c.online && c.deckWake ? 'deck' : null,
    shutdown: c.online && c.canShut,
    rdp: c.online ? mobileRdpTarget(c.addr) : '',
  })).sort((a, b) => (b.state === 'online') - (a.state === 'online') || (b.wake - a.wake) || a.name.localeCompare(b.name));
}

/** GD.call on a given PC, asking first for a destructive method (see deckCall). */
async function mobileCallOn(hostId, method, params, ask) {
  try {
    return await GD.call(hostId, method, params);
  } catch (e) {
    if (e.code !== GD.CODES.confirm_required || !e.data || !e.data.confirm_token) throw e;
    if (!(await pinConfirm(ask.title, ask.text, ask.ok))) return null;
    return GD.call(hostId, method, Object.assign({}, params, { $confirm: e.data.confirm_token }));
  }
}

function deckRenderMobile(sec) {
  const canRdp = !!(GD.app && GD.app.remoteDesktop);
  let hosts = DECK.hosts || [];
  let knownBy = {};
  let loaded = false;
  sec.innerHTML = `<div class="card deck-card deck-wide"><b class="c-title">Your PCs from anywhere</b>
      <p class="deck-p">Power a PC on, open its screen, and shut it down when you're done. Away from home this goes over Tailscale; the N95 at home sends the power signals.</p></div>
    <div class="hs-grid" data-cards><span class="hint">Looking for your PCs…</span></div>`;
  const box = sec.querySelector('[data-cards]');

  function draw() {
    const cards = mobileCards(hosts, knownBy);
    if (!cards.length) { box.innerHTML = loaded ? deckNote('No PCs yet', 'Pair one from Add a PC.') : '<span class="hint">Looking for your PCs…</span>'; return; }
    box.innerHTML = cards.map((c) => `
      <div class="card deck-card hs-card${c.state === 'online' ? ' cur' : ''}" data-key="${esc(c.key)}">
        <div class="hs-top"><span class="status lv-${c.state === 'online' ? 'ok' : ''}"><i></i></span>
          <div><b>${esc(c.name)}</b><span class="hint">${c.via ? `power through ${esc(c.viaName)}` : c.wakeBy === 'deck' ? 'wakes from this deck on the same network' : ''}</span></div>
          <span class="hs-state">${c.state}</span></div>
        <div class="hs-acts">
          ${c.rdp && canRdp ? '<button type="button" class="btn" data-act="rdp">Remote desktop</button>' : ''}
          ${c.wake ? '<button type="button" class="btn" data-act="wake">Power on</button>' : ''}
          ${c.shutdown ? '<button type="button" class="btn ghost" data-act="shutdown">Shut down</button>' : ''}
          ${c.rdp && !canRdp ? `<span class="hint">Remote desktop opens from the Windows deck. Elsewhere, use an RDP app with ${esc(c.rdp)}.</span>` : ''}
          ${!c.rdp && !c.wake && c.state !== 'online' ? '<span class="hint">No PC at home can power this one on.</span>' : ''}
        </div>
      </div>`).join('');
  }

  async function load() {
    try { hosts = await GD.hosts(); DECK.hosts = hosts; } catch (e) { /* keep what we had */ }
    const next = {};
    await Promise.all(hosts.filter((h) => h.online).map(async (h) => {
      try { const s = await GD.call(h.id, 'net.snapshot', {}); if (s && s.known && s.known.length) next[h.id] = s.known; }
      catch (e) { /* no net module or not allowed: not a gateway */ }
    }));
    knownBy = next;
    loaded = true;
    draw();
  }

  box.addEventListener('click', async (e) => {
    const b = e.target.closest('[data-act]');
    const card = e.target.closest('[data-key]');
    if (!b || !card) return;
    const c = mobileCards(hosts, knownBy).find((x) => x.key === card.dataset.key);
    if (!c) return;
    b.disabled = true;
    try {
      if (b.dataset.act === 'rdp') {
        await GD.app.remoteDesktop(c.rdp);
        toast(`Opening ${c.name}'s screen. Sign in with your remote desktop password.`);
      } else if (b.dataset.act === 'wake') {
        if (c.wakeBy === 'gateway') {
          const r = await mobileCallOn(c.via, 'net.wake', { host: c.knownName }, { title: `Power on ${c.name}?`, text: `${c.viaName} sends the wake signal at home.`, ok: 'Power on' });
          if (r) toast(`${r.detail || 'Wake signal sent'}. It takes about a minute to come up.`);
        } else {
          await GD.wake(c.hostId);
          toast(`Wake signal sent to ${c.name}. Give it a minute.`);
        }
        setTimeout(load, 45000);
      } else if (b.dataset.act === 'shutdown') {
        const r = await mobileCallOn(c.via, 'net.shutdown', { host: c.knownName }, { title: `Shut down ${c.name}?`, text: 'Open apps close and any remote desktop session ends.', ok: 'Shut down' });
        if (r) { toast(r.detail || `${c.name} is shutting down.`); setTimeout(load, 20000); }
      }
    } catch (err) {
      toast(`${b.dataset.act === 'rdp' || !c.via ? c.name : c.viaName}: ${deckErrText(err)}`, true);
    } finally { b.disabled = false; }
  });

  draw();
  load();
  const timer = setInterval(() => { if (!document.hidden) load(); }, 30000);
  return () => clearInterval(timer);
}

if (typeof module !== 'undefined') module.exports = { mobileCards, mobileRdpTarget };
