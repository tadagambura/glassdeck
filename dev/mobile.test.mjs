// Tests the Mobile Display tab's cards (ui/deck-mobile.js): node --test dev/
import test from 'node:test';
import assert from 'node:assert/strict';
import { createRequire } from 'node:module';

const { mobileCards, mobileRdpTarget, mobileRdpUser, mobileRoute, mobileCantSay } = createRequire(import.meta.url)('../ui/deck-mobile.js');
const archie = { id: 'a', name: 'Archie-MS-7D46', addr: 'archie-ms-7d46.tailc1b5c5.ts.net:8788', online: true, can_wake: true };
const n95 = { id: 'n', name: 'archie-n95', addr: 'archie-n95.tailc1b5c5.ts.net:8788', online: true, can_wake: true };
const known = { n: [
  { host: 'archie-ms-7d46', ip: '192.168.1.219', can_wake: true, can_shutdown: true },
  { host: 'inspiron', ip: '192.168.1.126', can_wake: true, can_shutdown: false },
] };

test('RDP target is the host part of the address', () => {
  assert.equal(mobileRdpTarget('archie-ms-7d46.tailc1b5c5.ts.net:8788'), 'archie-ms-7d46.tailc1b5c5.ts.net');
  assert.equal(mobileRdpTarget('100.88.10.30:8788'), '100.88.10.30');
  assert.equal(mobileRdpTarget('[fd7a::1]:8788'), '[fd7a::1]');
  assert.equal(mobileRdpTarget(''), '');
});

test('sign-in names match what the deck app accepts', () => {
  for (const ok of ['archie', 'tada.g', 'PC\\tada', 'me@example.com', 'José']) assert.equal(mobileRdpUser(ok), ok);
  assert.equal(mobileRdpUser(' archie '), 'archie');
  for (const bad of ['', null, '/f', '-x', 'a b', 'a"b', '\\x', 'x\\', 'a%PATH%']) assert.equal(mobileRdpUser(bad), '', String(bad));
});

test('the running desktop when logged in, else the login screen', () => {
  assert.equal(mobileRoute(null), 'login', 'an agent without power.session');
  assert.equal(mobileRoute({ logged_in: false, locked: false, share_port: null }), 'login');
  assert.equal(mobileRoute({ logged_in: true, locked: false, share_port: 3390 }), 'desktop');
  assert.equal(mobileRoute({ logged_in: true, locked: true, share_port: 3390 }), 'locked');
  assert.equal(mobileRoute({ logged_in: true, locked: false, share_port: null }), 'unshared');
});

test('only a PC that cannot say falls back to the login screen', () => {
  const codes = { method_not_found: -32601, unsupported: -32002, backend: -32010 };
  for (const code of [codes.method_not_found, codes.unsupported]) assert.equal(mobileCantSay({ code }, codes), true);
  for (const e of [{ code: codes.backend }, { kind: 'timeout' }, new Error('closed'), null]) assert.equal(mobileCantSay(e, codes), false);
});

test('an online PC: remote desktop and shut down through the N95', () => {
  const c = mobileCards([archie, n95], known).find((x) => x.key === 'archie-ms-7d46');
  assert.equal(c.state, 'online');
  assert.equal(c.rdp, 'archie-ms-7d46.tailc1b5c5.ts.net');
  assert.equal(c.shutdown, true);
  assert.equal(c.wake, false);
  assert.equal(c.via, 'n');
  assert.equal(c.knownName, 'archie-ms-7d46', 'net.* takes the name from the N95 config');
});

test('an off PC: power on through the N95, no remote desktop', () => {
  const c = mobileCards([{ ...archie, online: false }, n95], known).find((x) => x.key === 'archie-ms-7d46');
  assert.equal(c.state, 'off or away');
  assert.equal(c.wake, true);
  assert.equal(c.wakeBy, 'gateway');
  assert.equal(c.rdp, '');
  assert.equal(c.shutdown, false);
});

test('a known host that is not paired can still be powered on; the gateway itself is not listed', () => {
  const cards = mobileCards([archie, n95], known);
  assert.deepEqual(cards.map((x) => x.key).sort(), ['archie-ms-7d46', 'inspiron']);
  const i = cards.find((x) => x.key === 'inspiron');
  assert.equal(i.state, 'not paired');
  assert.equal(i.wake, true);
});

test('no gateway online: the deck wakes on its own network only', () => {
  const cards = mobileCards([{ ...archie, online: false }, { ...n95, online: false }], known);
  const a = cards.find((x) => x.key === 'archie-ms-7d46');
  assert.equal(a.wakeBy, 'deck');
  assert.equal(a.shutdown, false);
  assert.deepEqual(mobileCards(null, null), []);
});

test('when the deck had to use a LAN address, remote desktop goes there too', () => {
  const onLan = { ...archie, via: '192.168.1.219:8788' };
  for (const by of [known, {}]) assert.equal(mobileCards([onLan, n95], by).find((x) => x.key === 'archie-ms-7d46').rdp, '192.168.1.219');
});

test('Connect is offered for a paired PC that is on or can be woken', () => {
  const at = (hosts, k, key) => mobileCards(hosts, k).find((x) => x.key === key).connect;
  assert.equal(at([archie, n95], known, 'archie-ms-7d46'), true);
  assert.equal(at([{ ...archie, online: false }, n95], known, 'archie-ms-7d46'), true, 'powered on first');
  assert.equal(at([archie, n95], known, 'inspiron'), false, 'not paired: no address to open');
  assert.equal(at([{ ...archie, online: false, can_wake: false }], {}, 'archie-ms-7d46'), false);
});
