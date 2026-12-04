// Tests the Connections tab's logic (ui/deck-netconns.js): node --test dev/
import test from 'node:test';
import assert from 'node:assert/strict';
import { createRequire } from 'node:module';
import { readFileSync } from 'node:fs';

const { connWho, connRoute, connGroups, ncInNet } = createRequire(import.meta.url)('../ui/deck-netconns.js');
const SNAP = JSON.parse(readFileSync(new URL('./mock-net.json', import.meta.url), 'utf8'));
const row = (o) => ({ proto: 'tcp', local: '192.168.1.219', local_port: 50000, remote: null, remote_port: null, state: 'established', pid: 1, process: 'x', ...o });

test('subnet matching', () => {
  assert.ok(ncInNet('192.168.1.7', '192.168.1.0', 24));
  assert.ok(!ncInNet('192.168.2.7', '192.168.1.0', 24));
  assert.ok(ncInNet('8.8.8.8', '0.0.0.0', 0));
  assert.ok(!ncInNet('fe80::1', '192.168.1.0', 24));
});

test('addresses are named only from the snapshot', () => {
  const gw = SNAP.routes.find((r) => r.dst === 'default').gateway;
  assert.equal(connWho(gw, SNAP).kind, 'gateway');
  const peer = SNAP.tailscale.peers[0];
  assert.equal(connWho(peer.ips[0], SNAP).label, peer.host);
  const c = SNAP.docker.containers.find((x) => x.networks.some((n) => n.ip));
  assert.equal(connWho(c.networks.find((n) => n.ip).ip, SNAP).label, c.name);
  assert.equal(connWho('127.0.0.1', SNAP).kind, 'self');
  assert.equal(connWho('203.0.113.9', SNAP), null, 'unknown stays unknown');
  assert.equal(connWho('1.2.3.4', null), null);
});

test('routes come from the routing table', () => {
  const lan = connRoute('192.168.1.78', SNAP);
  assert.equal(lan.length, 1);
  assert.match(lan[0].label, /same network/);
  const out = connRoute('203.0.113.9', SNAP);
  assert.equal(out.at(-1).label, 'the internet');
  assert.ok(out.every((h) => h.src));
  assert.deepEqual(connRoute('203.0.113.9', null), []);
});

test('grouping: listening ports once each, conversations busiest first', () => {
  const g = connGroups([
    row({ state: 'listen', local: '0.0.0.0', local_port: 22, process: null, pid: null }),
    row({ state: 'listen', local: '0.0.0.0', local_port: 22, process: null, pid: null }),
    row({ state: 'listen', local: '::', local_port: 8788, process: 'glassdeck' }),
    row({ remote: '203.0.113.9', remote_port: 443 }),
    row({ remote: '198.51.100.7', remote_port: 443 }),
    row({ remote: '198.51.100.7', remote_port: 443, local_port: 50001 }),
    row({ state: 'time_wait', remote: null }),
  ], SNAP);
  assert.deepEqual(g.listening.map((r) => r.local_port), [22, 8788]);
  assert.deepEqual(g.talks.map((t) => [t.remote, t.rows.length]), [['198.51.100.7', 2], ['203.0.113.9', 1]]);
});
