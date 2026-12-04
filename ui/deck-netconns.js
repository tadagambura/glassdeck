/* Cyber Networking › Connections: every socket on this PC (net.connections),
   grouped as listening ports and conversations. Tap one to trace it: process →
   local port → interface → next hop → the other end, naming the other end from
   net.snapshot where it's known. Each hop says where it came from; nothing is
   guessed. */
'use strict';

if (typeof deckPage === 'function') deckPage({ id: 'connections', label: 'Connections', parent: 'cyber', more: true, icon: SVG.gear, cap: 'net.connections', order: 20, render: deckRenderConns });

function ncV4(ip) {
  const m = /^(\d+)\.(\d+)\.(\d+)\.(\d+)$/.exec(ip || '');
  return m ? ((+m[1] << 24) | (+m[2] << 16) | (+m[3] << 8) | +m[4]) >>> 0 : null;
}
function ncInNet(ip, net, prefix) {
  const a = ncV4(ip), b = ncV4(net);
  if (a === null || b === null || prefix > 32) return false;
  const mask = prefix === 0 ? 0 : (~0 << (32 - prefix)) >>> 0;
  return ((a & mask) >>> 0) === ((b & mask) >>> 0);
}

/** Who an address is, from the snapshot: { kind, label, src } or null. */
function connWho(ip, snap) {
  if (!ip || !snap) return null;
  if (/^(127\.|::1$)/.test(ip)) return { kind: 'self', label: 'This PC (loopback)', src: 'address' };
  for (const i of snap.interfaces || []) if ((i.addrs || []).some((a) => a.addr === ip)) return { kind: 'self', label: `This PC (${i.name})`, src: 'ip addr' };
  const ts = snap.tailscale;
  for (const p of (ts && ts.peers) || []) if ((p.ips || []).includes(ip)) return { kind: 'peer', label: p.host, src: 'Tailscale' };
  for (const c of (snap.docker && snap.docker.containers) || []) if ((c.networks || []).some((n) => n.ip === ip)) return { kind: 'ctr', label: c.name, src: 'Docker' };
  const gw = (snap.routes || []).find((r) => r.dst === 'default' && r.gateway === ip);
  if (gw) return { kind: 'gateway', label: 'Router', src: 'ip route' };
  const n = (snap.neighbours || []).find((x) => x.ip === ip);
  if (n) return { kind: 'device', label: ip, src: 'ip neigh' };
  return null;
}

/** The hops from this PC to a remote address, from the routing table. */
function connRoute(ip, snap) {
  if (!snap || !ip) return [];
  if (/^(127\.|::1$)/.test(ip)) return [{ label: 'loopback', src: 'address' }];
  const routes = (snap.routes || []).filter((r) => r.dst !== 'default' && r.dst && r.dst.includes('/'));
  let best = null;
  for (const r of routes) {
    const [net, p] = r.dst.split('/');
    if (ncInNet(ip, net, +p) && (!best || +p > best.p)) best = { r, p: +p };
  }
  if (best) return [{ label: `${best.r.dev}${best.r.gateway ? ` via ${best.r.gateway}` : ' (same network)'}`, src: 'ip route' }];
  if (ncV4(ip) !== null) {
    const d = (snap.routes || []).find((r) => r.dst === 'default');
    if (d) return [{ label: `${d.dev} via ${d.gateway || '?'}`, src: 'ip route' }, { label: 'the internet', src: 'default route' }];
  }
  return [];
}

/** Rows → { listening: [...], talks: [{ remote, who, rows }] }, busiest first. */
function connGroups(rows, snap) {
  const listening = [], by = new Map();
  for (const r of rows || []) {
    if (r.state === 'listen') { listening.push(r); continue; }
    if (!r.remote) continue;
    if (!by.has(r.remote)) by.set(r.remote, { remote: r.remote, who: connWho(r.remote, snap), rows: [] });
    by.get(r.remote).rows.push(r);
  }
  const seen = new Set();
  const lis = listening.filter((r) => { const k = `${r.proto}:${r.local_port}:${r.process}`; if (seen.has(k)) return false; seen.add(k); return true; })
    .sort((a, b) => a.local_port - b.local_port);
  const talks = [...by.values()].sort((a, b) => b.rows.length - a.rows.length || a.remote.localeCompare(b.remote));
  return { listening: lis, talks };
}

const NC_KIND = { self: 'this PC', gateway: 'router', device: 'LAN device', peer: 'Tailscale', ctr: 'container' };

function deckRenderConns(sec) {
  let last = null, snap = null, q = '', timer = null;
  sec.innerHTML = `
    <div class="card deck-card deck-wide pr-card">
      <div class="pr-tools">
        <input type="search" class="pr-search" placeholder="Find a port, process or address" autocomplete="off" spellcheck="false" data-q>
        <button type="button" class="btn ghost" data-reload>Refresh</button>
      </div>
      <div class="pr-rows nc-rows" data-rows><span class="hint">Loading…</span></div>
      <span class="hint" data-foot></span>
    </div>`;
  const rows = sec.querySelector('[data-rows]'), foot = sec.querySelector('[data-foot]');
  const proc = (r) => (r.process ? `${esc(r.process)} <em>${r.pid}</em>` : '<em>another user</em>');
  const match = (r, s) => !s || [r.process, r.local, r.remote, String(r.local_port), String(r.remote_port)].some((x) => x && String(x).toLowerCase().includes(s));

  function draw() {
    if (!last) return;
    const s = q.trim().toLowerCase();
    const g = connGroups(last.connections, snap);
    const lis = g.listening.filter((r) => match(r, s));
    const talks = g.talks.filter((t) => t.rows.some((r) => match(r, s)) || (t.who && t.who.label.toLowerCase().includes(s)));
    rows.innerHTML = `
      <h3 class="nc-h">Listening <span class="hint">${lis.length}</span></h3>
      ${lis.map((r) => `<button type="button" class="pr-row nc-row" data-k="l:${r.proto}:${r.local_port}:${r.local}">
        <span class="nc-port">${r.proto} ${r.local_port}</span><span class="pr-name"><b>${proc(r)}</b><em>${esc(r.local)}</em></span></button>`).join('') || '<span class="hint">None.</span>'}
      <h3 class="nc-h">Talking to <span class="hint">${talks.length}</span></h3>
      ${talks.map((t) => `<button type="button" class="pr-row nc-row" data-k="t:${esc(t.remote)}">
        <span class="nc-port">${t.rows.length}×</span>
        <span class="pr-name"><b>${esc(t.who ? t.who.label : t.remote)}</b><em>${esc(t.remote)} · ${esc([...new Set(t.rows.map((r) => r.process || 'another user'))].join(', '))}</em></span>
        <span class="nc-kind nck-${t.who ? t.who.kind : 'unknown'}">${t.who ? NC_KIND[t.who.kind] : 'not on the map'}</span></button>`).join('') || '<span class="hint">None.</span>'}`;
    foot.textContent = `${last.total} sockets · ${last.unowned} belong to processes this agent's user can't see${last.total > last.connections.length ? ` · first ${last.connections.length} shown` : ''}`;
  }

  function trace(k) {
    if (k.startsWith('l:')) {
      const [, proto, port, local] = k.split(':');
      const r = last.connections.find((x) => x.state === 'listen' && x.proto === proto && String(x.local_port) === port);
      if (!r) return;
      openSheet(`<h2>${proto.toUpperCase()} ${port}</h2><div class="nc-trace">
        <div class="nc-hop"><b>${proc(r)}</b><span class="hint">process · /proc</span></div>
        <div class="nc-hop"><b>listening on ${esc(local === '0.0.0.0' || local === '::' ? 'every address' : local)} : ${port}</b><span class="hint">socket · /proc/net</span></div></div>`);
      return;
    }
    const remote = k.slice(2), t = connGroups(last.connections, snap).talks.find((x) => x.remote === remote);
    if (!t) return;
    const hops = connRoute(remote, snap);
    openSheet(`<h2>${esc(t.who ? t.who.label : remote)}</h2><p class="sub">Traced from this PC's sockets and routing table</p><div class="nc-trace">
      ${t.rows.map((r) => `<div class="nc-hop"><b>${proc(r)}</b><span class="hint">${r.proto} ${esc(r.local)}:${r.local_port} → :${r.remote_port} · ${esc(r.state)}</span></div>`).join('')}
      ${hops.map((h) => `<div class="nc-hop nc-arrow"><b>${esc(h.label)}</b><span class="hint">${esc(h.src)}</span></div>`).join('') || '<div class="nc-hop nc-arrow"><span class="hint">No route known from this PC\'s routing table.</span></div>'}
      <div class="nc-hop nc-arrow"><b>${esc(remote)}</b><span class="hint">${t.who ? `${esc(t.who.label)} · ${esc(t.who.src)}` : 'not on the network map'}</span></div></div>`);
  }

  async function load() {
    try {
      const [c, s] = await Promise.all([deckCall('net.connections', {}), deckCap('net.snapshot') ? deckCall('net.snapshot').catch(() => null) : null]);
      last = c; snap = s || snap; draw();
    } catch (e) { rows.innerHTML = `<span class="hint">${esc(deckErrText(e))}</span>`; }
  }
  sec.querySelector('[data-q]').addEventListener('input', (e) => { q = e.target.value; draw(); });
  sec.querySelector('[data-reload]').addEventListener('click', load);
  rows.addEventListener('click', (e) => { const b = e.target.closest('[data-k]'); if (b) trace(b.dataset.k); });
  load();
  timer = setInterval(() => { if (!document.hidden) load(); }, 10000);
  return () => clearInterval(timer);
}

if (typeof module !== 'undefined') module.exports = { connWho, connRoute, connGroups, ncInNet };
