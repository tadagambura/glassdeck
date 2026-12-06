// Tests finding and waking PCs (ui/deck-refresh.js): node --test dev/
import test from 'node:test';
import assert from 'node:assert/strict';
import { createRequire } from 'node:module';

const { deckPowerOn, wakeGateway, tailDevices, scanSummary, wakeFailText } = createRequire(import.meta.url)('../ui/deck-refresh.js');
const archie = { id: 'a', name: 'Archie-MS-7D46', online: false, can_wake: true };
const n95 = { id: 'n', name: 'archie-n95', online: true, can_wake: true };
const knownBy = { n: [{ host: 'archie-ms-7d46', can_wake: true }, { host: 'inspiron', can_wake: false }] };

test('a PC is woken by an online PC that knows it', () => {
  assert.deepEqual(wakeGateway(archie, [archie, n95], knownBy), { id: 'n', name: 'archie-n95', knownName: 'archie-ms-7d46' });
  assert.equal(wakeGateway(archie, [archie, { ...n95, online: false }], knownBy), null);
  assert.equal(wakeGateway({ id: 'i', name: 'inspiron' }, [n95], knownBy), null, 'known, but no MAC');
  assert.equal(wakeGateway(n95, [n95], { n: [{ host: 'archie-n95', can_wake: true }] }), null, 'not by itself');
  assert.equal(wakeGateway(archie, null, null), null);
});

function rig({ cached, found, call }) {
  const log = [];
  globalThis.DECK = { hosts: cached, knownBy: cached.some((h) => h.online) ? knownBy : {} };
  globalThis.GD = {
    refresh: async () => { log.push('refresh'); return found; },
    call: async (id, method, params) => {
      if (method === 'net.snapshot') return { known: knownBy[id] };
      log.push(`${method} ${id} ${params.host}`);
      return call ? call(log) : {};
    },
    wake: async (id) => { log.push(`deck wake ${id}`); },
  };
  return log;
}

test('away from home with no session to the N95 yet: it is found, and it sends the signal', async () => {
  const log = rig({ cached: [archie, { ...n95, online: false }], found: [archie, n95] });
  assert.equal(await deckPowerOn(archie), 'archie-n95');
  assert.deepEqual(log, ['refresh', 'net.wake n archie-ms-7d46'], 'never the deck\'s own packet');
});

test('a gateway that dropped is looked for again', async () => {
  const log = rig({ cached: [archie, n95], found: [archie, n95],
    call: (l) => { if (!l.includes('refresh')) throw Object.assign(new Error('gone'), { kind: 'closed' }); return {}; } });
  assert.equal(await deckPowerOn(archie), 'archie-n95');
  assert.deepEqual(log, ['net.wake n archie-ms-7d46', 'refresh', 'net.wake n archie-ms-7d46']);
});

test('no gateway: the deck sends it itself; a refusal is shown, not hidden', async () => {
  const log = rig({ cached: [archie], found: [archie] });
  assert.equal(await deckPowerOn(archie), '');
  assert.deepEqual(log, ['refresh', 'deck wake a']);
  rig({ cached: [archie, n95], found: [archie, n95], call: () => { throw Object.assign(new Error('not allowed'), { kind: 'rpc' }); } });
  await assert.rejects(deckPowerOn(archie), /not allowed/);
});

test('the summary covers paired PCs and the rest of the tailnet', () => {
  const tails = tailDevices([
    { tailscale: { self: { host: 'archie-n95', online: true }, peers: [{ host: 'archie-ms-7d46', online: false }, { host: 'phone', online: true }] } },
    { tailscale: null }, null,
  ]);
  assert.equal(scanSummary([archie, n95], tails), 'Online: archie-n95. Off or unreachable: Archie-MS-7D46. Also on Tailscale: phone.');
  assert.equal(scanSummary([archie], [{ name: 'archie-ms-7d46', online: true }]), "On Tailscale, but GlassDeck isn't answering: Archie-MS-7D46.");
  assert.equal(scanSummary([], []), 'No PCs are paired yet.');
});

test('a PC that did not wake: who tried decides the advice', () => {
  assert.match(wakeFailText('Archie', 'archie-n95'), /archie-n95 sent .* BIOS/);
  assert.match(wakeFailText('Archie', ''), /same network/);
});
