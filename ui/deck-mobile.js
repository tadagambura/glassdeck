/* Displays › Mobile Display: Archie's own screen from anywhere. Separate from
   Extra Display (this deck as a second monitor). Away from home the deck
   reaches Tada's PCs over the tailnet, so each card offers:
   - Power on / Shut down, sent by a paired PC that stays on at home (the N95,
     net.wake / net.shutdown for its config's known hosts), or Wake-on-LAN from
     the deck itself when no such PC answers;
   - Connect: opens the PC's screen in the system's RDP client (mstsc on a
     Windows deck) at the address the deck already uses for it. A PC that's off
     is powered on first, and its screen opens once it answers.
   The RDP client's prompt wants the PC's remote desktop name and password, which
   on GNOME (Archie) aren't the person's own login. So the deck asks for that name
   once per PC, fills it in, and says which password goes where. It never sees
   or keeps the password. */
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
    connect: !!c.hostId && (c.online || c.canWake || c.deckWake),
    wakeBy: !c.online && c.canWake ? 'gateway' : !c.online && c.deckWake ? 'deck' : null,
    shutdown: c.online && c.canShut,
    rdp: c.online ? mobileRdpTarget(c.addr) : '',
  })).sort((a, b) => (b.state === 'online') - (a.state === 'online') || (b.wake - a.wake) || a.name.localeCompare(b.name));
}

/** A typed sign-in name, or '' if the deck app would refuse it (rdp_user_ok in kiosk.rs). */
function mobileRdpUser(v) {
  const u = String(v || '').trim();
  return u.length <= 104 && /^[\p{L}\p{N}._@][\p{L}\p{N}._@\\-]*$/u.test(u) && !u.endsWith('\\') ? u : '';
}

/** Says which login each prompt wants and asks for the first one's name.
    Saves it for this PC. Resolves to the name, or '' if closed. */
function mobileSignIn(c, okLabel) {
  const users = S.prefs.rdpUser || {};
  return new Promise((resolve) => {
    let name = '';
    const s = openSheet(`<h2>Signing in to ${esc(c.name)}</h2>
      <p class="sub">There can be two sign-ins, with different passwords.</p>
      <p class="deck-p"><b>1. The Windows prompt</b> wants the remote desktop name and password set up on ${esc(c.name)}. Not your Microsoft account.</p>
      <p class="deck-p"><b>2. ${esc(c.name)}'s login screen</b>, if it shows one, wants your usual login for that PC.</p>
      <form data-form><label for="rdpUser">Remote desktop name (for the Windows prompt)</label>
        <input type="text" id="rdpUser" maxlength="104" autocomplete="off" autocapitalize="none" spellcheck="false" value="${esc(users[c.hostId] || '')}">
        <p class="hint" data-bad role="alert"></p>
        <div class="row"><button class="btn" type="submit">${esc(okLabel)}</button></div></form>`, { onClose: () => resolve(name) });
    s.querySelector('[data-form]').addEventListener('submit', (e) => {
      e.preventDefault();
      const u = mobileRdpUser(s.querySelector('#rdpUser').value);
      if (!u) { s.querySelector('[data-bad]').textContent = 'Enter the name without spaces.'; return; }
      name = u;
      S.prefs.rdpUser = Object.assign({}, S.prefs.rdpUser, { [c.hostId]: u });
      savePrefs();
      closeSheet();
    });
  });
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
  let knownBy = DECK.knownBy || {};
  const waiting = new Map(); // card key -> what it's waiting for, while a PC starts
  let loaded = false;
  sec.innerHTML = `<div class="card deck-card deck-wide"><b class="c-title">Your PCs from anywhere</b>
      <p class="deck-p">Power a PC on, open its screen, and shut it down when you're done. Away from home this goes over Tailscale; the N95 at home sends the power signals.</p></div>
    <div class="hs-grid" data-cards><span class="hint">Looking for your PCs…</span></div>`;
  const box = sec.querySelector('[data-cards]');
  const userOf = (c) => (S.prefs.rdpUser || {})[c.hostId] || '';

  function draw() {
    const cards = mobileCards(hosts, knownBy);
    if (!cards.length) { box.innerHTML = loaded ? deckNote('No PCs yet', 'Pair one from Add a PC.') : '<span class="hint">Looking for your PCs…</span>'; return; }
    box.innerHTML = cards.map((c) => `
      <div class="card deck-card hs-card${c.state === 'online' ? ' cur' : ''}" data-key="${esc(c.key)}">
        <div class="hs-top"><span class="status lv-${c.state === 'online' ? 'ok' : ''}"><i></i></span>
          <div><b>${esc(c.name)}</b><span class="hint">${c.via ? `power through ${esc(c.viaName)}` : c.wakeBy === 'deck' ? 'wakes from this deck on the same network' : ''}</span></div>
          <span class="hs-state">${c.state}</span></div>
        <div class="hs-acts">
          ${waiting.has(c.key) ? `<span class="hint deck-found-wait"><span class="deck-spin sm"></span>${esc(waiting.get(c.key))}</span>` : `
          ${c.connect && canRdp ? `<button type="button" class="btn" data-act="connect">${c.wake ? 'Power on and connect' : 'Connect'}</button>` : ''}
          ${c.wake ? `<button type="button" class="btn${c.connect && canRdp ? ' ghost' : ''}" data-act="wake">${c.connect && canRdp ? 'Just power on' : 'Power on'}</button>` : ''}`}
          ${c.connect && canRdp && userOf(c) ? `<button type="button" class="btn ghost" data-act="signin">Signs in as ${esc(userOf(c))}</button>` : ''}
          ${c.shutdown ? '<button type="button" class="btn ghost" data-act="shutdown">Shut down</button>' : ''}
          ${c.rdp && !canRdp ? `<span class="hint">Remote desktop opens from the Windows deck. Elsewhere, use an RDP app with ${esc(c.rdp)}.</span>` : ''}
          ${!c.rdp && !c.wake && c.state !== 'online' ? '<span class="hint">No PC at home can power this one on.</span>' : ''}
        </div>
      </div>`).join('');
  }

  async function load() {
    // ask every PC, not only those with an open session: the N95 must be found
    // for it to power the others on
    try { ({ hosts, knownBy } = await deckScan()); } catch (e) { /* keep what we had */ }
    loaded = true;
    if (box.isConnected) draw();
  }

  /** Opens a PC's screen at the address its session uses now. */
  async function openScreen(c) {
    const h = (await GD.hosts()).find((x) => x.id === c.hostId);
    await GD.app.remoteDesktop(mobileRdpTarget(h ? h.via || h.addr : c.rdp), userOf(c));
    toast(`Opening ${c.name}'s screen. First the remote desktop password for ${userOf(c)}, then your usual login.`);
  }

  /** Powers a PC on; for a paired one, waits for it and then opens its screen if asked. */
  async function powerOn(c, thenOpen) {
    const say = (t) => { if (t) waiting.set(c.key, t); else waiting.delete(c.key); if (box.isConnected) draw(); };
    say(`Waking ${c.name}…`);
    try {
      if (!c.hostId) { // only the PC at home knows it, so nothing here can tell when it's up
        const r = await GD.call(c.via, 'net.wake', { host: c.knownName });
        toast(`${r.detail || 'Wake signal sent'}. It takes about a minute to come up.`);
        return;
      }
      const by = await deckPowerOn(hosts.find((h) => h.id === c.hostId));
      say(`${by || 'This deck'} sent the wake signal. Waiting for ${c.name} to start…`);
      if (!(await deckWaitFor(c.hostId, 120000, () => !box.isConnected))) {
        if (box.isConnected) toast(wakeFailText(c.name, by), true);
        return;
      }
      await load();
      if (thenOpen && box.isConnected) await openScreen(c);
      else toast(`${c.name} is on.`);
    } finally { say(''); }
  }

  box.addEventListener('click', async (e) => {
    const b = e.target.closest('[data-act]');
    const card = e.target.closest('[data-key]');
    if (!b || !card) return;
    const c = mobileCards(hosts, knownBy).find((x) => x.key === card.dataset.key);
    if (!c) return;
    b.disabled = true;
    try {
      if (b.dataset.act === 'signin') { await mobileSignIn(c, 'Save'); draw(); return; }
      // asked before waking, so a PC that takes a minute to start isn't kept waiting
      if (b.dataset.act === 'connect' && !userOf(c)) {
        if (!(await mobileSignIn(c, c.wake ? 'Power on and connect' : 'Connect'))) return;
        draw();
      }
      if (b.dataset.act === 'connect' && !c.wake) {
        await openScreen(c);
      } else if (b.dataset.act === 'connect' || b.dataset.act === 'wake') {
        await powerOn(c, b.dataset.act === 'connect');
      } else if (b.dataset.act === 'shutdown') {
        const r = await mobileCallOn(c.via, 'net.shutdown', { host: c.knownName }, { title: `Shut down ${c.name}?`, text: 'Open apps close and any remote desktop session ends.', ok: 'Shut down' });
        if (r) { toast(r.detail || `${c.name} is shutting down.`); setTimeout(load, 20000); }
      }
    } catch (err) {
      toast(`${b.dataset.act === 'connect' || !c.via ? c.name : c.viaName}: ${deckErrText(err)}`, true);
    } finally { b.disabled = false; }
  });

  draw();
  load();
  const timer = setInterval(() => { if (!document.hidden) load(); }, 30000);
  return () => clearInterval(timer);
}

if (typeof module !== 'undefined') module.exports = { mobileCards, mobileRdpTarget, mobileRdpUser };
