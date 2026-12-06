/* Which PCs are on, and turning one on, from wherever the deck is.

   - deckScan() asks every paired PC now (GD.refresh: the tailnet and the LAN),
     then asks those that answer what they see: Tailscale's devices, and the
     PCs they can power on (net.snapshot).
   - The Refresh button beside Home's title runs it and says what it found.
   - deckPowerOn() sends Wake-on-LAN from a paired PC at home that knows the
     sleeping one (the N95, net.wake). The deck's own packet only reaches its
     own network, so it's used only when no such PC answers. */
'use strict';

const lower = (s) => String(s || '').toLowerCase();

/** The online paired PC that can power `host` on: { id, name, knownName }, or null.
    knownBy = { pcId: net.snapshot's known }. */
function wakeGateway(host, hosts, knownBy) {
  for (const g of hosts || []) {
    if (!g.online || g.id === host.id) continue;
    const k = ((knownBy || {})[g.id] || []).find((x) => x && x.can_wake && lower(x.host) === lower(host.name));
    if (k) return { id: g.id, name: g.name, knownName: k.host };
  }
  return null;
}

/** Every device in the tailnet, from the online PCs' snapshots: [{ name, online }]. */
function tailDevices(snaps) {
  const by = new Map();
  for (const s of snaps || []) {
    const t = s && s.tailscale;
    if (!t) continue;
    for (const p of [t.self, ...(t.peers || [])]) {
      if (!p || !p.host) continue;
      const was = by.get(lower(p.host));
      by.set(lower(p.host), { name: p.host, online: !!p.online || !!(was && was.online) });
    }
  }
  return [...by.values()];
}

/** One line on what a scan found. */
function scanSummary(hosts, tails) {
  const names = (l) => l.map((x) => x.name).join(', ');
  const tailOn = (h) => (tails || []).some((t) => t.online && lower(t.name) === lower(h.name));
  const off = (hosts || []).filter((h) => !h.online);
  const parts = [
    ['Online', (hosts || []).filter((h) => h.online)],
    ['On Tailscale, but GlassDeck isn\'t answering', off.filter(tailOn)],
    ['Off or unreachable', off.filter((h) => !tailOn(h))],
    ['Also on Tailscale', (tails || []).filter((t) => t.online && !(hosts || []).some((h) => lower(h.name) === lower(t.name)))],
  ];
  return parts.filter(([, l]) => l.length).map(([what, l]) => `${what}: ${names(l)}.`).join(' ') || 'No PCs are paired yet.';
}

let deckScanning = null;
/** Asks every paired PC now. Calls made while one runs share its answer.
    -> { hosts, knownBy, tails }, also kept in DECK.hosts and DECK.knownBy. */
function deckScan() {
  if (!deckScanning) deckScanning = scan().finally(() => { deckScanning = null; });
  return deckScanning;
  async function scan() {
    const hosts = await GD.refresh();
    const knownBy = {};
    const snaps = [];
    await Promise.all(hosts.filter((h) => h.online).map(async (h) => {
      try {
        const s = await GD.call(h.id, 'net.snapshot', {});
        snaps.push(s);
        if (s && s.known && s.known.length) knownBy[h.id] = s.known;
      } catch (e) { /* no net module, or not allowed: it can't tell us more */ }
    }));
    DECK.hosts = hosts;
    DECK.knownBy = knownBy;
    return { hosts, knownBy, tails: tailDevices(snaps) };
  }
}

/** Sends the wake signal for a paired PC. -> the name of the PC that sent it,
    or '' when the deck sent it itself. Throws if neither could. */
async function deckPowerOn(host) {
  // first with what the last scan knew; if that PC has gone quiet, after a new one
  for (const look of [async () => DECK, deckScan]) {
    const s = await look();
    const gw = wakeGateway(host, s.hosts, s.knownBy);
    if (!gw) continue;
    try {
      await GD.call(gw.id, 'net.wake', { host: gw.knownName });
      return gw.name;
    } catch (e) {
      if (e.kind === 'rpc') throw e; // it answered and said why not
      console.warn(`${gw.name} didn't answer: ${e.message}`);
    }
  }
  await GD.wake(host.id);
  return '';
}

/** Asks a PC every few seconds until it answers. -> whether it did before
    `ms` ran out or stop() said to give up. */
async function deckWaitFor(hostId, ms = 120000, stop = () => false) {
  const until = Date.now() + ms;
  while (Date.now() < until && !stop()) {
    try { await GD.hello(hostId); return true; } catch (e) { /* still starting */ }
    await new Promise((r) => setTimeout(r, 4000));
  }
  return false;
}

/** Why a PC may not have come up, by who sent the signal ('' is the deck). */
function wakeFailText(name, by) {
  return by
    ? `${by} sent the wake signal, but ${name} didn't come up. Check that Wake-on-LAN is on in its BIOS.`
    : `${name} didn't come up. This deck can only wake it on the same network, and no PC at home answered to do it instead.`;
}

/** The Refresh button beside Home's title. */
async function deckRefreshAll() {
  const b = $('#refreshBtn');
  if (b.classList.contains('busy')) return;
  b.classList.add('busy');
  b.setAttribute('aria-busy', 'true');
  try {
    const s = await deckScan();
    const cur = DECK.host && s.hosts.find((h) => h.id === DECK.host.id);
    if (cur && cur.online && DECK.hello) {
      deckShow('online');
      if (deckMainOf(DECK.page) === 'home') deckGo(DECK.page);
    } else {
      // the PC in use is off: use one that answers, as when connecting
      const next = cur && cur.online ? cur : s.hosts.find((h) => h.online);
      if (next) {
        if (next !== cur) deckUse(next);
        await deckConnect(false);
      } else if (DECK.host) deckShow('offline', 'None of your PCs answer. Is this deck online, with Tailscale connected?');
    }
    toast(scanSummary(s.hosts, s.tails));
  } catch (e) {
    toast(`Couldn't refresh: ${deckErrText(e)}`, true);
  } finally {
    b.classList.remove('busy');
    b.removeAttribute('aria-busy');
  }
}

if (typeof module !== 'undefined') module.exports = { deckPowerOn, wakeGateway, tailDevices, scanSummary, wakeFailText };
