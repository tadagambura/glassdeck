/* Cyber Networking › Network: the map of what this PC can see (docs/CYBER.md
   §1.1). It's drawn from net.snapshot only: interfaces, the default gateway,
   the kernel's neighbour table, Tailscale peers, and Docker networks and
   containers. Every node and link names its source, and is labelled confirmed
   or inferred. Nothing is drawn that no source reported, and nothing moves
   unless a reading changed.

   netGraph(snapshot) has no DOM in it, so dev/netmap.test.mjs runs it in node. */
'use strict';

const NM_MAX_CTR = 8; // containers drawn per Docker network; the rest are one "+N" node

/** What the network calls a neighbour (reverse DNS), or ''. The device may have
    chosen it, so it's untrusted: only name characters, a length cap, and it
    never makes a device Tada's. Callers still escape it. */
function netDnsName(n) {
  if (!n || n.name_src !== 'reverse-dns' || typeof n.name !== 'string') return '';
  return [...n.name.replace(/[^\p{L}\p{N}._-]/gu, '')].slice(0, 64).join('');
}

/** Turns a net.snapshot into { nodes, links }. A node is { id, kind, label,
    sub, group, src, data }; a link is { a, b, how, src, confirmed, why }. */
function netGraph(snap, hostName = 'This PC', view = 'building', paired = [], deckAddr = '', local = null, memory = {}) {
  const nodes = [], links = [];
  const add = (n) => { nodes.push(n); return n.id; };
  // kind: route (IP routing), lan (same layer-2 network, physical path unknown),
  // tailnet, docker, match (two views of one machine)
  const link = (a, b, how, src, confirmed = true, why = '', kind = 'route') => links.push({ a, b, how, src, confirmed, why, kind });
  if (!snap) return { nodes, links };
  const ifs = snap.interfaces || [];
  const v4 = (i) => (i.addrs || []).filter((a) => /^\d+\.\d+\.\d+\.\d+$/.test(a.addr));
  const me = add({ id: 'self', kind: 'self', label: hostName, group: 'self', src: 'this agent',
    sub: ifs.filter((i) => i.up && (i.kind === 'ethernet' || i.kind === 'wifi')).flatMap(v4).map((a) => a.addr).join(' · '), data: { interfaces: ifs } });

  // the LAN: the default route's gateway, and neighbours on physical interfaces
  const lanDevs = new Set(ifs.filter((i) => i.kind === 'ethernet' || i.kind === 'wifi').map((i) => i.name));
  const gw = (snap.routes || []).find((r) => r.dst === 'default' && r.gateway);
  const gwMac = gw && (snap.neighbours || []).find((n) => n.ip === gw.gateway);
  if (gw) {
    add({ id: `ip:${gw.gateway}`, kind: 'gateway', label: 'Router', sub: gw.gateway, group: 'lan', src: 'routing table (default route)', data: { route: gw, neighbour: gwMac || null } });
    link(me, `ip:${gw.gateway}`, gw.dev, 'routing table', true, '', 'route');
  }
  // Tada's own machines on the LAN: the agent's probed known hosts and the
  // deck's paired PCs. Only these make a neighbour Tada's, and their name wins;
  // a reverse DNS name is only a label, marked as DNS.
  const own = new Map();
  for (const k of snap.known || []) if (k.ip) own.set(k.ip, { name: k.host, src: `known hosts (${k.source || 'agent config'})` });
  for (const h of paired || []) if (h.addr && !own.has(h.addr)) own.set(h.addr.replace(/:\d+$/, ''), { name: h.name, src: 'paired PC on this deck' });
  const tsIps = new Set(((snap.tailscale && snap.tailscale.peers) || []).flatMap((p) => p.ips || []));
  for (const n of snap.neighbours || []) {
    if (!lanDevs.has(n.dev) || (gw && n.ip === gw.gateway) || !/^\d+\.\d+\.\d+\.\d+$/.test(n.ip)) continue;
    const o = own.get(n.ip), dns = o ? '' : netDnsName(n);
    // Tada's own machines are keyed by name, so a new address updates the node, never duplicates it
    const nid = o ? `host:${o.name.toLowerCase()}` : `ip:${n.ip}`;
    if (nodes.some((x) => x.id === nid)) continue; // seen on Wi-Fi and Ethernet both
    add({ id: nid, kind: 'device', label: o ? o.name : dns || n.ip, sub: o ? n.ip : dns ? `${n.ip} · DNS name` : n.mac || 'no MAC', group: 'lan', mine: !!o || tsIps.has(n.ip), src: `neighbour table on ${n.dev} (${n.state || 'seen'})${o ? `; named by ${o.src}` : dns ? '; name from reverse DNS, not verified' : ''}`, data: { neighbour: n, own: o || null, known: (snap.known || []).find((k) => k.ip === n.ip) || null } });
    // seen in this PC's neighbour table proves it shares the LAN, not that it
    // connects through this PC: it hangs off the router, as an inferred LAN link
    const hub = gw ? `ip:${gw.gateway}` : me;
    link(hub, nid, 'same LAN', 'neighbour table', false,
      `in this PC's neighbour table on ${n.dev}; how it physically connects (cable, Wi-Fi, booster) isn't discoverable`, 'lan');
  }

  // Tada's known hosts the neighbour table doesn't have right now: kept in
  // place, greyed (offline or not answering), never dropped from the map
  for (const k of snap.known || []) {
    const kid = `host:${k.host.toLowerCase()}`;
    if (nodes.some((x) => x.id === kid)) continue;
    // the last state it was seen in, from this deck's memory (Device map only)
    const last = memory[k.host.toLowerCase()];
    const nb = last ? { ...last.neighbour, state: `offline · last seen ${last.at || ''}`.trim() } : { ip: k.ip, mac: null, dev: '', state: 'offline · not seen yet' };
    add({ id: kid, kind: 'device', label: k.host, sub: nb.ip, group: 'lan', mine: true, off: true,
      src: `known hosts (${k.source || 'agent config'}); not answering now`, data: { neighbour: nb, own: { name: k.host, src: 'known hosts' }, known: k } });
    if (gw) link(`ip:${gw.gateway}`, kid, 'offline', 'known hosts', false, `${k.host} is in this PC's known hosts but isn't answering`, 'lan');
  }
  const ts = snap.tailscale;
  if (ts && ts.self) {
    for (const p of ts.peers || []) {
      const id = `ts:${p.host}`;
      add({ id, kind: 'peer', label: p.host, sub: (p.ips || [])[0] || '', group: 'tailnet', src: 'Tailscale (tailscaled status)', data: { peer: p } });
      const how = p.path === 'direct' ? 'direct' : p.path === 'relay' ? `relay ${p.relay || ''}`.trim() : p.online ? 'idle' : 'offline';
      link(me, id, how, 'Tailscale', true, '', 'tailnet');
    }
  }

  // Docker
  const dk = snap.docker;
  if (dk) {
    for (const net of dk.networks || []) {
      if (net.driver === 'host') continue;
      const nid = `dn:${net.name}`;
      add({ id: nid, kind: 'dnet', label: net.name, sub: (net.subnets || []).join(', ') || net.driver, group: 'docker', src: 'Docker Engine API', data: { network: net } });
      link(me, nid, net.driver, 'Docker Engine API', true, '', 'docker');
      const cs = (dk.containers || []).filter((c) => (c.networks || []).some((x) => x.name === net.name));
      cs.slice(0, NM_MAX_CTR).forEach((c) => {
        const id = `ct:${c.name}`;
        if (!nodes.some((x) => x.id === id)) add({ id, kind: 'ctr', label: c.name, sub: c.state, group: 'docker', parent: nid, src: 'Docker Engine API', data: { container: c } });
        const ip = (c.networks.find((x) => x.name === net.name) || {}).ip;
        link(nid, id, ip || '', 'Docker Engine API', true, '', 'docker');
      });
      if (cs.length > NM_MAX_CTR) {
        const id = `more:${net.name}`;
        add({ id, kind: 'more', label: `+${cs.length - NM_MAX_CTR} more`, sub: 'containers', group: 'docker', parent: nid, src: 'Docker Engine API', data: { containers: cs.slice(NM_MAX_CTR) } });
        link(nid, id, '', 'Docker Engine API', true, '', 'docker');
      }
    }
  }

  // inferred: a LAN device whose address is also a Tailscale peer's is probably that peer
  for (const n of nodes.filter((x) => x.kind === 'device')) {
    if (tsIps.has(n.data.neighbour.ip)) {
      const p = ts.peers.find((x) => (x.ips || []).includes(n.data.neighbour.ip));
      link(n.id, `ts:${p.host}`, 'same machine?', 'address match', false, `${n.data.neighbour.ip} is also ${p.host}'s Tailscale address`, 'match');
    } else if (n.data.own && ts) {
      const p = (ts.peers || []).find((x) => x.host.toLowerCase() === n.data.own.name.toLowerCase());
      if (p) link(n.id, `ts:${p.host}`, 'same machine', 'known hosts + neighbour table', true, '', 'match');
    }
  }
  if (view === 'mobile') {
    // the deck reaches this PC over Tailscale: the deck, its tunnel, this PC and this PC's way out
    const ip = String(deckAddr).replace(/^\[|\]?:\d+$/g, '');
    const p = ts && (ts.peers || []).find((x) => (x.ips || []).includes(ip));
    const out = [], ol = [];
    out.push(nodes.find((n) => n.id === 'self'));
    if (p) out.push(nodes.find((n) => n.id === `ts:${p.host}`)), ol.push(...links.filter((l) => l.b === `ts:${p.host}`));
    const r = nodes.find((n) => n.kind === 'gateway');
    if (r) out.push(r), ol.push(...links.filter((l) => l.b === r.id && l.a === 'self'));
    // the deck's own side, from the deck itself: each network it's on and that network's router
    const deckId = p ? `ts:${p.host}` : null;
    for (const i of local || []) {
      const id = `dgw:${i.gateway}`;
      if (out.some((n) => n && n.id === id)) continue;
      out.push({ id, kind: 'gateway', label: i.network || i.name || 'Router', sub: i.gateway, group: 'mobile', src: "this deck's own network settings", data: { route: { gateway: i.gateway, dev: i.name, src: i.ip }, neighbour: null } });
      if (deckId) ol.push({ a: deckId, b: id, how: i.name || '', src: "this deck's routing", confirmed: true, why: '', kind: 'route' });
    }
    return { nodes: out.filter(Boolean), links: ol, view, away: isAway(deckAddr) };
  }
  if (view === 'mine') {
    // this PC, Tada's own machines (LAN and tailnet), Docker, and the router as the way out
    const keep = new Set(nodes.filter((n) => n.group !== 'lan' || n.kind === 'gateway' || n.mine).map((n) => n.id));
    return { nodes: nodes.filter((n) => keep.has(n.id)), links: links.filter((l) => keep.has(l.a) && keep.has(l.b)), view };
  }
  // building: the router and the LAN, with this PC as one machine on it
  // no memory here: only what's online now
  const keep = new Set(nodes.filter((n) => (n.group === 'lan' && !n.off) || n.kind === 'self').map((n) => n.id));
  return { nodes: nodes.filter((n) => keep.has(n.id)), links: links.filter((l) => keep.has(l.a) && keep.has(l.b)), view };
}

/** The deck is away when it reaches this PC over Tailscale (100.64.0.0/10)
    rather than on the LAN: it has internet but no direct path to Tada's devices. */
function isAway(addr) {
  const m = /^\[?(?:::ffff:)?(\d+)\.(\d+)\./.exec(String(addr || ''));
  return !!m && +m[1] === 100 && +m[2] >= 64 && +m[2] < 128;
}

/** Places nodes: this PC in the middle, the LAN to the left, the tailnet to
    the right, Docker below, containers fanned out around their network. */
function netLayout(g, W = 1000, H = 640) {
  const pos = {}, cx = W / 2, cy = H * 0.44, R = Math.min(W, H);
  pos.self = { x: cx, y: cy };
  const arc = (list, ang0, ang1, r, ox = cx, oy = cy) => list.forEach((n, i) => {
    const t = list.length === 1 ? 0.5 : i / (list.length - 1);
    const a = ang0 + (ang1 - ang0) * t;
    pos[n.id] = { x: ox + r * Math.cos(a), y: oy + r * Math.sin(a) };
  });
  const by = (grp) => g.nodes.filter((n) => n.group === grp && !n.parent);
  if (g.view === 'building') {
    // the router is the centre; this PC and every LAN device ring it, two staggered rings when many
    const r0 = g.nodes.find((n) => n.kind === 'gateway');
    const ring = g.nodes.filter((n) => n !== r0);
    if (r0) pos[r0.id] = { x: cx, y: cy }; else ring.splice(ring.findIndex((n) => n.kind === 'self'), 1);
    const n = ring.length, rr = Math.min(W * 0.3, H * 0.34);
    ring.forEach((x, i) => {
      const a = -Math.PI / 2 + (2 * Math.PI * i) / Math.max(n, 1), k = n > 10 && i % 2 ? 0.62 : 1;
      pos[x.id] = { x: cx + rr * k * Math.cos(a) * (W / H > 1.3 ? 1.35 : 1), y: cy + rr * k * Math.sin(a) };
    });
    return pos;
  }
  const gw = by('lan').filter((n) => n.kind === 'gateway');
  const devs = by('lan').filter((n) => n.kind !== 'gateway');
  // the router to the left, LAN devices fanned above it, the tailnet to the right
  // the router low on the left; devices fan over the upper left, in two
  // staggered rings when there are many, so labels don't stack
  // the router to the left of this PC; LAN devices fan out around the router
  // (they hang off it, not off this PC), in two staggered rings when many
  arc(gw, Math.PI, Math.PI, R * 0.42);
  const hub = gw.length ? pos[gw[0].id] : pos.self;
  const r1 = Math.min(R * 0.3, hub.x - 40);
  arc(devs, Math.PI * 0.62, Math.PI * 1.38, r1, hub.x, hub.y);
  if (devs.length > 6) devs.forEach((n, i) => {
    if (i % 2) {
      const p = pos[n.id], k = 0.62;
      pos[n.id] = { x: hub.x + (p.x - hub.x) * k, y: hub.y + (p.y - hub.y) * k };
    }
  });
  arc(by('tailnet'), -Math.PI * 0.3, Math.PI * 0.12, R * 0.4);
  // Docker networks below, their containers fanned out further down
  const dn = by('docker');
  arc(dn, Math.PI * 0.66, Math.PI * 0.34, H * 0.3);
  for (const d of dn) {
    const kids = g.nodes.filter((n) => n.parent === d.id);
    const p = pos[d.id], a = Math.atan2(p.y - cy, p.x - cx);
    const spread = Math.min(1.1, 0.16 * Math.max(kids.length - 1, 1));
    arc(kids, a - spread, a + spread, Math.min(120, R * 0.16), p.x, p.y);
  }
  // the deck's own networks (Mobile map) fan out beyond the deck, on the far right
  arc(g.nodes.filter((n) => n.group === 'mobile'), -Math.PI * 0.25, Math.PI * 0.25, Math.min(W * 0.45, R * 0.7));
  return pos;
}

if (typeof module !== 'undefined') module.exports = { netGraph, netLayout, isAway, netDnsName, NM_MAX_CTR };

/* ---- the page ------------------------------------------------------------ */

if (typeof deckPage === 'function') {
  deckPage({ id: 'mynet', label: 'Device Network Map', parent: 'cyber', icon: SVG.monitor, cap: 'net.snapshot', showUnsupported: true, order: 0, render: (sec) => deckRenderNetMap(sec, 'mine') });
  deckPage({ id: 'network', label: 'Home Network Map', parent: 'cyber', icon: SVG.monitor, cap: 'net.snapshot', showUnsupported: true, order: 10, render: (sec) => deckRenderNetMap(sec, 'building') });
  deckPage({ id: 'mobile', label: 'Mobile Network Map', parent: 'cyber', icon: SVG.monitor, cap: 'net.snapshot', showUnsupported: true, order: 15, render: (sec) => {
    if (!isAway(DECK.host && DECK.host.addr)) {
      sec.innerHTML = deckNote('At home', 'This deck is on the Home Network, so the Mobile Network Map is off. It switches on by itself when the deck reaches your PC over Tailscale from somewhere else.');
      return null;
    }
    return deckRenderNetMap(sec, 'mobile');
  } });
}

const NM_KIND = {
  self: ['This PC', 'nm-self'], gateway: ['Router', 'nm-gw'], device: ['LAN device', 'nm-dev'], peer: ['Tailscale peer', 'nm-peer'],
  dnet: ['Docker network', 'nm-dnet'], ctr: ['Container', 'nm-ctr'], more: ['More containers', 'nm-ctr'],
};

function deckRenderNetMap(sec, mode = 'building') {
  const cap = deckCap('net.snapshot');
  if (!cap || cap.status === 'unsupported') {
    sec.innerHTML = deckNote("This PC doesn't share its network view", (cap && cap.note) || 'Its agent has no net module yet. Update GlassDeck on the PC.');
    return null;
  }
  let snap = null, local = null, g = null, pos = null, picked = store.get(`deckNetPick-${mode}`, mode === 'building' ? '' : 'self'), prev = new Map();
  let view = { x: 0, y: 0, k: 1 };
  sec.innerHTML = `
    <div class="nm-wrap">
      <div class="nm-stage card deck-card" data-noswipe>
        <svg class="nm-svg" viewBox="0 0 1000 640" preserveAspectRatio="xMidYMid meet" aria-label="Network map"><g class="nm-world"></g></svg>
        <div class="nm-legend"><span><i class="nm-l solid"></i>confirmed</span><span><i class="nm-l dash"></i>inferred</span><span><i class="nm-l lan"></i>same LAN, path unknown</span>
          <button type="button" class="btn ghost nm-fit" data-fit>Fit</button></div>
        <p class="hint nm-when"></p>
      </div>
      <aside class="nm-panel card deck-card" aria-live="polite"></aside>
    </div>`;
  const svg = sec.querySelector('.nm-svg'), world = sec.querySelector('.nm-world'), panel = sec.querySelector('.nm-panel'), when = sec.querySelector('.nm-when');
  const host = (DECK.host && DECK.host.name) || 'This PC';

  const apply = () => {
    world.setAttribute('transform', `translate(${view.x} ${view.y}) scale(${view.k})`);
    world.classList.toggle('zoomed', view.k >= 1.6);
  };

  let W = 1000, H = 640;
  function size() {
    const r = svg.getBoundingClientRect();
    if (r.width > 0 && r.height > 0) H = Math.round((1000 * r.height) / r.width);
    svg.setAttribute('viewBox', `0 0 ${W} ${H}`);
  }
  function draw() {
    size();
    const mem = mode === 'mine' ? store.get('deckNetLast', {}) : {};
    g = netGraph(snap, host, mode, DECK.hosts || [], DECK.host && DECK.host.addr, local, mem);
    if (mode === 'mine') {
      // remember each own machine's latest online state, replacing the old one
      for (const n of g.nodes) if (n.kind === 'device' && n.mine && !n.off && n.data.own) mem[n.data.own.name.toLowerCase()] = { neighbour: n.data.neighbour, at: new Date().toLocaleString() };
      store.set('deckNetLast', mem);
    }
    pos = netLayout(g, W, H);
    const P = (id) => pos[id] || { x: 500, y: 300 };
    const sig = (n) => JSON.stringify(n.data);
    const linkSvg = g.links.map((l) => {
      const a = P(l.a), b = P(l.b), mx = (a.x + b.x) / 2, my = (a.y + b.y) / 2;
      const toCtr = /^(ct|more):/.test(l.b) || /^dev:/.test(l.b);
      const cls = `nm-link k-${l.kind} ${l.confirmed ? '' : 'inferred'} ${/relay/.test(l.how) ? 'relay' : ''} ${/offline/.test(l.how) ? 'off' : ''} ${toCtr ? 'to-ctr' : ''}`;
      return `<g class="${cls}" data-la="${esc(l.a)}" data-lb="${esc(l.b)}"><line x1="${a.x}" y1="${a.y}" x2="${b.x}" y2="${b.y}"/>
        ${l.how ? `<text x="${mx}" y="${my - 4}" class="nm-lt">${esc(l.how)}</text>` : ''}</g>`;
    }).join('');
    const nodeSvg = g.nodes.map((n) => {
      const p = P(n.id), r = n.kind === 'self' ? 30 : n.kind === 'ctr' || n.kind === 'more' ? 9 : 16;
      const changed = prev.has(n.id) && prev.get(n.id) !== sig(n);
      const off = n.kind === 'peer' && !n.data.peer.online;
      const down = (n.kind === 'ctr' && n.data.container.state !== 'running') || !!n.off;
      return `<g class="nm-node ${NM_KIND[n.kind][1]}${n.id === picked ? ' on' : ''}${changed ? ' pulse' : ''}${off || down ? ' off' : ''}" data-id="${esc(n.id)}" transform="translate(${p.x} ${p.y})" tabindex="0" role="button" aria-label="${esc(`${NM_KIND[n.kind][0]} ${n.label}`)}">
        <circle class="nm-hit" r="${Math.max(r, 22)}"/><circle class="nm-dot" r="${r}"/>
        <text class="nm-name" y="${r + 17}">${esc(n.label.length > 22 ? `${n.label.slice(0, 21)}…` : n.label)}</text>
        ${n.kind === 'ctr' || n.kind === 'more' ? '' : `<text class="nm-sub" y="${r + 32}">${esc(n.sub || '')}</text>`}</g>`;
    }).join('');
    world.innerHTML = linkSvg + nodeSvg;
    prev = new Map(g.nodes.map((n) => [n.id, sig(n)]));
    apply();
    side();
    const notes = (snap.notes || []).join(' · ');
    when.textContent = `Read ${new Date(snap.taken_at).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit', second: '2-digit' })}${notes ? ` · ${notes}` : ''}`;
  }

  function side() {
    const n = g.nodes.find((x) => x.id === picked) || g.nodes.find((x) => x.kind === (mode === 'building' ? 'gateway' : 'self')) || g.nodes[0];
    if (!n) { panel.innerHTML = ''; return; }
    const kv = (k, v) => (v == null || v === '' ? '' : `<div class="deck-kv"><span>${esc(k)}</span><b>${esc(v)}</b></div>`);
    const ls = g.links.filter((l) => l.a === n.id || l.b === n.id);
    let body = '';
    const d = n.data;
    if (n.kind === 'self') body = (d.interfaces || []).filter((i) => i.kind !== 'veth' && i.kind !== 'loopback').map((i) => `
      <div class="nm-if"><b>${esc(i.name)}</b> <span class="hint">${esc(i.kind)} · ${i.up ? 'up' : 'down'}</span>
        ${i.addrs.filter((a) => !a.addr.startsWith('fe80')).map((a) => `<code>${esc(a.addr)}/${a.prefix}</code>`).join('')}</div>`).join('');
    if (n.kind === 'gateway') body = kv('Address', d.route.gateway) + kv('Through', d.route.dev) + kv('MAC', d.neighbour && d.neighbour.mac) + kv('This PC as', d.route.src);
    if (n.kind === 'device' && d.known && (d.known.can_wake || d.known.can_shutdown)) body += `<div class="hs-acts nm-acts">
      ${d.known.can_wake ? `<button type="button" class="btn" data-act="wake" data-host="${esc(d.known.host)}">Power on</button>` : ''}
      ${d.known.can_shutdown ? `<button type="button" class="btn ghost" data-act="shutdown" data-host="${esc(d.known.host)}">Shut down</button>` : ''}</div>`;
    if (n.kind === 'device') body += kv('Address', d.neighbour.ip) + kv('MAC', d.neighbour.mac) + kv('Seen on', d.neighbour.dev) + kv('State', d.neighbour.state) + (d.own ? kv('Name', d.own.name) : kv(netDnsName(d.neighbour) ? 'DNS name' : 'Name', netDnsName(d.neighbour) || 'unknown'));
    if (n.kind === 'peer') body = kv('Tailscale name', d.peer.dns) + kv('Addresses', (d.peer.ips || []).join(', ')) + kv('System', d.peer.os) + kv('Online', d.peer.online ? 'yes' : 'no')
      + kv('Path', d.peer.path === 'relay' ? `relayed through ${d.peer.relay || 'DERP'}` : d.peer.path) + kv('Last seen', d.peer.last_seen && new Date(d.peer.last_seen).toLocaleString());
    if (n.kind === 'dnet') body = kv('Driver', d.network.driver) + kv('Subnets', d.network.subnets.join(', ')) + kv('Gateway', d.network.gateway)
      + kv('Containers', String(((snap.docker && snap.docker.containers) || []).filter((c) => c.networks.some((x) => x.name === d.network.name)).length));
    if (n.kind === 'ctr') body = kv('Image', d.container.image) + kv('State', d.container.status || d.container.state)
      + kv('Networks', d.container.networks.map((x) => `${x.name}${x.ip ? ` ${x.ip}` : ''}`).join(', '))
      + kv('Ports', d.container.ports.map((p) => `${p.public ? `${p.public}→` : ''}${p.private}/${p.proto}`).join(', '));
    if (n.kind === 'more') body = d.containers.map((c) => kv(c.name, c.state)).join('');
    panel.innerHTML = `<span class="nm-kind ${NM_KIND[n.kind][1]}">${esc(NM_KIND[n.kind][0])}</span><b class="c-title">${esc(n.label)}</b>
      <div class="deck-kvs">${body}</div>
      <p class="hint nm-src">Source: ${esc(n.src)}</p>
      ${ls.length ? `<div class="nm-links"><b class="hint">Links</b>${ls.map((l) => {
        const other = g.nodes.find((x) => x.id === (l.a === n.id ? l.b : l.a));
        return `<div class="nm-lrow"><span class="nm-badge ${l.confirmed ? 'ok' : 'inf'}">${l.confirmed ? 'confirmed' : 'inferred'}</span>
          <span>${esc(other ? other.label : '?')}${l.how ? ` · ${esc(l.how)}` : ''}</span><em class="hint">${esc(l.confirmed ? l.src : l.why)}</em></div>`;
      }).join('')}</div>` : ''}`;
  }

  panel.addEventListener('click', async (e) => {
    const b = e.target.closest('[data-act]');
    if (!b) return;
    const what = b.dataset.act, host = b.dataset.host;
    // shutting down takes a second tap within four seconds
    if (what === 'shutdown' && !b.dataset.armed) {
      b.dataset.armed = '1'; b.textContent = `Tap again to shut down ${host}`;
      setTimeout(() => { delete b.dataset.armed; b.textContent = 'Shut down'; }, 4000);
      return;
    }
    b.disabled = true;
    try { const r = await deckCall(`net.${what}`, { host }); toast(r.detail || 'Done'); }
    catch (err) { toast(`${host}: ${deckErrText(err)}`, true); }
    b.disabled = false;
  });

  // tap to pick, drag to pan, pinch or wheel to zoom
  const pts = new Map();
  let moved = false, start = null, downOn = null;
  const toWorld = (e) => {
    const r = svg.getBoundingClientRect(), s = Math.min(r.width / W, r.height / H);
    const ox = (r.width - W * s) / 2, oy = (r.height - H * s) / 2;
    return { x: (e.clientX - r.left - ox) / s, y: (e.clientY - r.top - oy) / s, s };
  };
  svg.addEventListener('pointerdown', (e) => {
    // capture retargets pointerup to the svg, so note the node now
    if (!pts.size) downOn = (e.target.closest && e.target.closest('[data-id]')) || null;
    svg.setPointerCapture(e.pointerId);
    pts.set(e.pointerId, toWorld(e));
    moved = false;
    start = { view: { ...view }, pts: new Map(pts) };
  });
  svg.addEventListener('pointermove', (e) => {
    if (!pts.has(e.pointerId)) return;
    pts.set(e.pointerId, toWorld(e));
    const now = [...pts.values()], was = [...start.pts.values()];
    if (now.length === 1 && was.length >= 1) {
      const dx = now[0].x - was[0].x, dy = now[0].y - was[0].y;
      if (Math.hypot(dx, dy) > 6) moved = true;
      view.x = start.view.x + dx; view.y = start.view.y + dy;
    } else if (now.length >= 2 && was.length >= 2) {
      const d0 = Math.hypot(was[0].x - was[1].x, was[0].y - was[1].y), d1 = Math.hypot(now[0].x - now[1].x, now[0].y - now[1].y);
      const k = Math.max(0.4, Math.min(4, start.view.k * (d1 / Math.max(d0, 1))));
      const m = { x: (was[0].x + was[1].x) / 2, y: (was[0].y + was[1].y) / 2 };
      view.k = k; view.x = m.x - ((m.x - start.view.x) * k) / start.view.k; view.y = m.y - ((m.y - start.view.y) * k) / start.view.k;
      moved = true;
    }
    apply();
  });
  const up = (e) => {
    pts.delete(e.pointerId);
    if (!moved && !pts.size) {
      if (downOn) { picked = downOn.dataset.id; store.set(`deckNetPick-${mode}`, picked); draw(); }
    }
    start = { view: { ...view }, pts: new Map(pts) };
  };
  svg.addEventListener('pointerup', up);
  svg.addEventListener('pointercancel', up);
  svg.addEventListener('wheel', (e) => {
    e.preventDefault();
    const m = toWorld(e), k = Math.max(0.4, Math.min(4, view.k * (e.deltaY < 0 ? 1.15 : 1 / 1.15)));
    view.x = m.x - ((m.x - view.x) * k) / view.k; view.y = m.y - ((m.y - view.y) * k) / view.k; view.k = k;
    apply();
  }, { passive: false });
  svg.addEventListener('keydown', (e) => {
    const t = e.target.closest && e.target.closest('[data-id]');
    if (t && (e.key === 'Enter' || e.key === ' ')) { e.preventDefault(); picked = t.dataset.id; draw(); }
  });
  sec.querySelector('[data-fit]').addEventListener('click', () => { view = { x: 0, y: 0, k: 1 }; apply(); });

  let alive = true;
  async function load() {
    try {
      snap = await deckCall('net.snapshot');
      if (mode === 'mobile' && GD.localNet) local = await GD.localNet().catch(() => null);
      if (alive) draw();
    } catch (e) {
      if (alive && !snap) sec.querySelector('.nm-stage').innerHTML = `<p class="deck-p">${esc(deckErrText(e))}</p>`;
    }
  }
  load();
  const t = setInterval(() => { if (!document.hidden) load(); }, 15000);
  return () => { alive = false; clearInterval(t); };
}
