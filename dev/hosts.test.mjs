// Tests the Hosts tab's cards (ui/deck-hosts.js): node --test dev/
import test from 'node:test';
import assert from 'node:assert/strict';
import { createRequire } from 'node:module';

const { hostCards, hostHealth } = createRequire(import.meta.url)('../ui/deck-hosts.js');
const H = [
  { id: 'b', name: 'N95', addr: '192.168.1.10:8788', online: false, can_wake: true },
  { id: 'a', name: 'i7', addr: '192.168.1.219:8788', online: true, can_wake: true },
  { id: 'c', name: 'Inspiron', addr: '192.168.1.20:8788', online: false, can_wake: false },
  { id: 'd', name: 'Desk', addr: '192.168.1.30:8788', online: true, can_wake: false },
];

test('the PC in use comes first with its tools; others can be used', () => {
  const c = hostCards(H, 'a', ['health', 'power', 'network']);
  assert.deepEqual(c.map((x) => x.name), ['i7', 'Desk', 'Inspiron', 'N95']);
  assert.equal(c[0].state, 'in use');
  assert.deepEqual(c[0].tools.map((t) => t[0]), ['health', 'power'], 'only pages this PC offers');
  assert.equal(c[0].use, false);
  assert.ok(c.slice(1).every((x) => x.use && x.tools.length === 0));
});

test('wake only for an offline PC whose MAC the deck knows', () => {
  const c = Object.fromEntries(hostCards(H, 'a', []).map((x) => [x.name, x]));
  assert.equal(c.N95.wake, true);
  assert.equal(c.Inspiron.wake, false);
  assert.equal(c.Desk.wake, false, 'online');
  assert.equal(c.i7.wake, false, 'in use');
  assert.deepEqual(hostCards(null, null, null), []);
});

test('health line from telemetry, and nothing invented without it', () => {
  assert.equal(hostHealth(null), '');
  assert.equal(hostHealth({ cpu: { util_pct: 12.4 }, memory: { used_bytes: 4, total_bytes: 16 } }), 'CPU 12% · memory 25%');
  assert.equal(hostHealth({ cpu: {}, memory: {} }), '');
});

test('a card shows the address in use, or the main one', () => {
  const pc = { id: 'a', name: 'i7', addr: 'i7.tail.ts.net:8788', online: true };
  assert.equal(hostCards([pc], 'a', [])[0].addr, 'i7.tail.ts.net:8788');
  assert.equal(hostCards([{ ...pc, via: '192.168.1.219:8788' }], 'a', [])[0].addr, '192.168.1.219:8788');
});
