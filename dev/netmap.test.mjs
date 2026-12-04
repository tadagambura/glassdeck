// Tests the network map's graph (ui/deck-netmap.js) on data built from the i7's fixtures: node --test dev/
import test from 'node:test';
import assert from 'node:assert/strict';
import { createRequire } from 'node:module';
import { readFileSync } from 'node:fs';

const { netGraph, netLayout, NM_MAX_CTR } = createRequire(import.meta.url)('../ui/deck-netmap.js');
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
  const g = netGraph(SNAP, 'i7');
  const kinds = (k) => g.nodes.filter((n) => n.kind === k);
  assert.equal(kinds('self')[0].label, 'i7');
  assert.equal(kinds('gateway').length, 1);
  assert.equal(kinds('gateway')[0].sub, '192.168.1.254');
  assert.ok(kinds('peer').some((n) => n.label === 'archie-n95'));
  assert.ok(kinds('dnet').some((n) => n.label === 'app-network'));
  assert.ok(!kinds('dnet').some((n) => n.label === 'host'), 'the host network is not a separate network');
  // neighbours only from physical interfaces; Docker bridge neighbours are containers
  assert.ok(kinds('device').every((n) => n.data.neighbour.dev === 'eno1'));
  assert.ok(!kinds('device').some((n) => n.data.neighbour.ip === '192.168.1.254'), 'the router is not also a device');
});

test('big Docker networks collapse into a +N node', () => {
  const g = netGraph(SNAP, 'i7');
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
  const g = netGraph(snap, 'i7');
  const inf = g.links.filter((l) => !l.confirmed);
  assert.equal(inf.filter((l) => l.kind === 'match').length, 1);
  const m = inf.find((l) => l.kind === 'match');
  assert.equal(m.b, `ts:${peer.host}`);
});

test('the layout places every node inside the canvas', () => {
  const g = netGraph(SNAP, 'i7'), pos = netLayout(g);
  for (const n of g.nodes) {
    const p = pos[n.id];
    assert.ok(p, n.id);
    assert.ok(p.x > -60 && p.x < 1060 && p.y > -60 && p.y < 700, `${n.id} at ${p.x},${p.y}`);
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
