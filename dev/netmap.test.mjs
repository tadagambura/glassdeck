// Tests the network map's graph (ui/deck-netmap.js) on data built from the i7's fixtures: node --test dev/
import test from 'node:test';
import assert from 'node:assert/strict';
import { createRequire } from 'node:module';
import { readFileSync } from 'node:fs';

const { netGraph, netLayout, isAway, netDnsName, NM_MAX_CTR } = createRequire(import.meta.url)('../ui/deck-netmap.js');
const SNAP = JSON.parse(readFileSync(new URL('./mock-net.json', import.meta.url), 'utf8'));

test('every node and link comes from a source, and links join real nodes', () => {
  const g = netGraph(SNAP, 'i7');
  const ids = new Set(g.nodes.map((n) => n.id));
  assert.equal(ids.size, g.nodes.length, 'node ids are unique');
  for (const n of g.nodes) assert.ok(n.src, `${n.id} has a source`);
  for (const l of g.links) {
    assert.ok(ids.has(l.a) && ids.has(l.b), `${l.a} → ${l.b}`);
    assert.ok(l.src);
    if (!l.confirmed) assert.ok(l.why, 'an inferred link says why');
  }
});

test('the i7: router, LAN neighbours, the tailnet and Docker', () => {
  const g = netGraph(SNAP, 'i7', 'mine');
  const b = netGraph(SNAP, 'i7', 'building');
  const kinds = (k) => g.nodes.filter((n) => n.kind === k);
  assert.equal(kinds('self')[0].label, 'i7');
  assert.equal(kinds('gateway').length, 1);
  assert.equal(kinds('gateway')[0].sub, '192.168.1.254');
  assert.ok(kinds('peer').some((n) => n.label === 'archie-n95'));
  assert.ok(kinds('dnet').some((n) => n.label === 'app-network'));
  assert.ok(!kinds('dnet').some((n) => n.label === 'host'), 'the host network is not a separate network');
  // neighbours only from physical interfaces; Docker bridge neighbours are containers
  const bdev = b.nodes.filter((n) => n.kind === 'device');
  assert.ok(bdev.length > 0);
  assert.ok(bdev.every((n) => n.data.neighbour.dev === 'eno1'));
  assert.ok(!bdev.some((n) => n.data.neighbour.ip === '192.168.1.254'), 'the router is not also a device');
});

test('big Docker networks collapse into a +N node', () => {
  const g = netGraph(SNAP, 'i7', 'mine');
  for (const net of g.nodes.filter((n) => n.kind === 'dnet')) {
    const kids = g.nodes.filter((n) => n.parent === net.id && n.kind === 'ctr');
    assert.ok(kids.length <= NM_MAX_CTR);
    const total = SNAP.docker.containers.filter((c) => c.networks.some((x) => x.name === net.label)).length;
    const more = g.nodes.find((n) => n.id === `more:${net.label}`);
    if (total > NM_MAX_CTR) assert.equal(more.label, `+${total - NM_MAX_CTR} more`);
    else assert.equal(more, undefined);
  }
});

test('nothing is invented: an empty snapshot draws only this PC', () => {
  const g = netGraph({ interfaces: [], routes: [], neighbours: [], tailscale: null, docker: null, notes: [], taken_at: '' });
  assert.deepEqual(g.nodes.map((n) => n.kind), ['self']);
  assert.deepEqual(g.links, []);
  assert.deepEqual(netGraph(null), { nodes: [], links: [] });
});

test('a LAN device with a Tailscale address gets an inferred link only', () => {
  const snap = structuredClone(SNAP);
  const peer = snap.tailscale.peers[0];
  snap.neighbours.push({ ip: peer.ips[0], mac: '02:00:00:00:99:99', dev: 'eno1', state: 'reachable' });
  const g = netGraph(snap, 'i7', 'mine');
  const inf = g.links.filter((l) => !l.confirmed);
  assert.equal(inf.filter((l) => l.kind === 'match').length, 1);
  const m = inf.find((l) => l.kind === 'match');
  assert.equal(m.b, `ts:${peer.host}`);
});

test('the layout places every node inside the canvas', () => {
  for (const v of ['mine', 'building']) {
  const g = netGraph(SNAP, 'i7', v), pos = netLayout(g);
  for (const n of g.nodes) {
    const p = pos[n.id];
    assert.ok(p, n.id);
    assert.ok(p.x > -60 && p.x < 1060 && p.y > -60 && p.y < 700, `${n.id} at ${p.x},${p.y}`);
  }
  }
});

test('LAN neighbours hang off the router, not this PC, as inferred LAN links', () => {
  const g = netGraph(SNAP, 'i7');
  const gw = g.nodes.find((n) => n.kind === 'gateway');
  for (const d of g.nodes.filter((n) => n.kind === 'device')) {
    const ls = g.links.filter((l) => l.b === d.id && l.kind === 'lan');
    assert.equal(ls.length, 1, d.id);
    assert.equal(ls[0].a, gw.id, 'under the router');
    assert.equal(ls[0].confirmed, false);
    assert.ok(/physically/.test(ls[0].why));
    assert.ok(!g.links.some((l) => l.a === 'self' && l.b === d.id), 'never linked straight to this PC');
  }
  assert.ok(g.links.every((l) => ['route', 'lan', 'tailnet', 'docker', 'match'].includes(l.kind)));
});

test('My Network: centred on this PC; a probed own host on the LAN is named and tied to its Tailscale peer', () => {
  const snap = structuredClone(SNAP);
  snap.known = [{ host: 'archie-n95', ip: '192.168.1.65', source: 'agent config' }];
  snap.neighbours.push({ ip: '192.168.1.65', mac: '02:00:00:00:00:65', dev: 'eno1', state: 'reachable' });
  const g = netGraph(snap, 'i7', 'mine');
  const d = g.nodes.find((n) => n.id === 'host:archie-n95');
  assert.equal(d.label, 'archie-n95');
  const m = g.links.find((l) => l.a === d.id && l.b === 'ts:archie-n95');
  assert.ok(m && m.confirmed && m.kind === 'match');
  assert.ok(g.links.some((l) => l.b === d.id && l.kind === 'lan'), 'linked to the router');
  assert.ok(!g.nodes.some((n) => n.kind === 'device' && !n.mine), 'strangers stay on My Building Network');
  assert.equal(netLayout(g).self.x, 500, 'this PC is the centre');
});

test('My Building Network: centred on the router; no tailnet or Docker', () => {
  const g = netGraph(SNAP, 'i7', 'building');
  assert.ok(g.nodes.every((n) => n.group === 'lan' || n.kind === 'self'));
  const gw = g.nodes.find((n) => n.kind === 'gateway'), pos = netLayout(g);
  assert.deepEqual([pos[gw.id].x, Math.round(pos[gw.id].y)], [500, Math.round(640 * 0.44)]);
});

test('a paired PC is named on the LAN from its address, never added without a neighbour entry', () => {
  const g = netGraph(SNAP, 'i7', 'mine', [{ name: 'Inspiron', addr: '192.168.1.250' }]);
  assert.ok(!g.nodes.some((n) => n.label === 'Inspiron'), 'not in the neighbour table, so not drawn');
  const ip = SNAP.neighbours.find((n) => n.dev === 'eno1' && n.ip !== '192.168.1.254').ip;
  const g2 = netGraph(SNAP, 'i7', 'mine', [{ name: 'Inspiron', addr: ip }]);
  assert.ok(g2.nodes.some((n) => n.label === 'Inspiron' && n.sub === ip));
});

test('Mobile Network Map: on only when the deck comes in over Tailscale', () => {
  assert.equal(isAway('192.168.1.224'), false);
  assert.equal(isAway('[::ffff:192.168.1.224]:49985'), false);
  assert.equal(isAway('100.85.145.70'), true);
  assert.equal(isAway(''), false);
  const peer = SNAP.tailscale.peers[0];
  const g = netGraph(SNAP, 'i7', 'mobile', [], `${peer.ips[0]}:8788`);
  assert.equal(g.away, true);
  assert.ok(g.nodes.some((n) => n.id === `ts:${peer.host}`), 'the deck, as its Tailscale peer');
  assert.ok(g.nodes.some((n) => n.kind === 'gateway') && g.nodes.some((n) => n.kind === 'self'));
  assert.ok(!g.nodes.some((n) => n.kind === 'device'), 'no home LAN strangers');
});

test("Mobile Network Map: the deck's own network hangs off the deck", () => {
  const peer = SNAP.tailscale.peers[0];
  const g = netGraph(SNAP, 'i7', 'mobile', [], `${peer.ips[0]}:8788`, [{ name: 'Wi-Fi', network: 'Cafe', ip: '10.1.2.3', gateway: '10.1.2.1' }]);
  const gw = g.nodes.find((n) => n.id === 'dgw:10.1.2.1');
  assert.equal(gw.label, 'Cafe');
  assert.ok(g.links.some((l) => l.a === `ts:${peer.host}` && l.b === gw.id && l.confirmed));
  const pos = netLayout(g);
  for (const n of g.nodes) assert.ok(pos[n.id], n.id);
});

test('Device Network Map: a known host that is offline stays, greyed, and keeps its actions', () => {
  const snap = structuredClone(SNAP);
  snap.known = [{ host: 'inspiron', ip: '192.168.1.126', source: 'agent config', can_wake: true, can_shutdown: true }];
  const g = netGraph(snap, 'i7', 'mine');
  const n = g.nodes.find((x) => x.id === 'host:inspiron');
  assert.ok(n && n.off && n.label === 'inspiron');
  assert.equal(n.data.known.can_wake, true);
  assert.ok(g.links.some((l) => l.b === n.id && !l.confirmed));
  assert.ok(!netGraph(snap, 'i7', 'building').nodes.some((x) => x.id === n.id), 'the Home map keeps no memory');
});

test('Device map memory: offline shows the last online state; back online it updates, no duplicate', () => {
  const snap = structuredClone(SNAP);
  snap.known = [{ host: 'inspiron', ip: '192.168.1.126', source: 'agent config' }];
  const mem = { inspiron: { neighbour: { ip: '192.168.1.140', mac: '8c:ec:4b:b4:f7:c5', dev: 'eno1', state: 'reachable' }, at: 'yesterday' } };
  const off = netGraph(snap, 'i7', 'mine', [], '', null, mem).nodes.filter((n) => n.label === 'inspiron');
  assert.equal(off.length, 1);
  assert.equal(off[0].sub, '192.168.1.140');
  assert.match(off[0].data.neighbour.state, /last seen yesterday/);
  snap.neighbours.push({ ip: '192.168.1.126', mac: '8c:ec:4b:b4:f7:c5', dev: 'eno1', state: 'reachable' });
  const on = netGraph(snap, 'i7', 'mine', [], '', null, mem).nodes.filter((n) => n.label === 'inspiron');
  assert.equal(on.length, 1);
  assert.ok(!on[0].off && on[0].sub === '192.168.1.126');
});

test('a reverse DNS name is a label with its source: never an identity, and a given name wins', () => {
  const snap = structuredClone(SNAP);
  const add = (ip, name) => snap.neighbours.push({ ip, mac: '02:00:00:00:aa:01', dev: 'eno1', state: 'reachable', name, name_src: name && 'reverse-dns' });
  add('192.168.1.201', 'printer.example');
  add('192.168.1.202', 'archie-n95'); // borrows the name of one of Tada's machines
  add('192.168.1.203', 'wrong.example');
  add('192.168.1.204', null);
  snap.known = [{ host: 'study-pc', ip: '192.168.1.203', source: 'agent config' }];
  const at = (view, ip) => netGraph(snap, 'i7', view).nodes.find((n) => n.kind === 'device' && n.data.neighbour.ip === ip);
  const p = at('building', '192.168.1.201');
  assert.deepEqual([p.id, p.label, p.sub, p.mine], ['ip:192.168.1.201', 'printer.example', '192.168.1.201 · DNS name', false]);
  assert.match(p.src, /reverse DNS, not verified/);
  assert.equal(at('building', '192.168.1.202').mine, false);
  assert.equal(at('mine', '192.168.1.202'), undefined, "not on Tada's own map");
  const own = at('building', '192.168.1.203');
  assert.deepEqual([own.label, own.mine], ['study-pc', true]);
  assert.doesNotMatch(own.src, /DNS/);
  assert.equal(at('building', '192.168.1.204').label, '192.168.1.204');
});

test('a DNS name is untrusted text', () => {
  const nm = (name, name_src = 'reverse-dns') => netDnsName({ name, name_src });
  assert.equal(nm('<img src=x onerror=a()>\u202e\n'), 'imgsrcxonerrora');
  assert.equal(nm('a'.repeat(300)).length, 64);
  assert.equal(nm('tv.example', 'somewhere'), '', 'only from a source we know');
  for (const x of [null, undefined, 5, {}]) assert.equal(nm(x), '');
  assert.equal(netDnsName(null), '');
});
