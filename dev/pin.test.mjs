// Tests the confirm PIN's rules in ui/deck-pin.js: node --test dev/
import test from 'node:test';
import assert from 'node:assert/strict';
import { createRequire } from 'node:module';

const require = createRequire(import.meta.url);
globalThis.gdHmac = require('../ui/hmac.js').gdHmac;
const { PIN_FREE_TRIES, PIN_LOCK_BASE_MS, PIN_LOCK_MAX_MS, pinHash, pinLockMs, pinVault } = require('../ui/deck-pin.js');

const memKv = () => { const m = new Map(); return { get: (k, d) => (m.has(k) ? JSON.parse(m.get(k)) : d), set: (k, v) => m.set(k, JSON.stringify(v)), m }; };

test('only a salted hash is stored, never the PIN', () => {
  const kv = memKv();
  const v = pinVault(kv);
  assert.equal(v.isSet(), false);
  v.set('4821', 'salt-a');
  assert.equal(v.isSet(), true);
  const raw = [...kv.m.values()].join('');
  assert.ok(!raw.includes('4821'), 'the digits are not stored');
  assert.notEqual(pinHash('salt-a', '4821'), pinHash('salt-b', '4821'), 'the salt changes the hash');
});

test('a PIN must be exactly 4 digits', () => {
  const v = pinVault(memKv());
  for (const bad of ['', '123', '12345', '12a4', ' 1234']) assert.throws(() => v.set(bad, 's'), /4 digits/, bad);
});

test('right PIN passes; wrong ones count down, then lock with doubling waits, capped', () => {
  let t = 1_000_000;
  const v = pinVault(memKv(), () => t);
  v.set('1234', 's');
  assert.deepEqual(v.check('1234'), { ok: true, left: PIN_FREE_TRIES, lockMs: 0 });
  for (let i = 1; i < PIN_FREE_TRIES; i++) {
    const r = v.check('0000');
    assert.equal(r.ok, false);
    assert.equal(r.left, PIN_FREE_TRIES - i);
    assert.equal(r.lockMs, 0);
  }
  let r = v.check('0000');
  assert.equal(r.lockMs, PIN_LOCK_BASE_MS, 'the 5th wrong PIN locks');
  assert.equal(v.check('1234').ok, false, 'even the right PIN waits out the lock');
  assert.equal(v.lockedFor(), PIN_LOCK_BASE_MS);
  t += PIN_LOCK_BASE_MS;
  assert.equal(v.lockedFor(), 0);
  r = v.check('9999');
  assert.equal(r.lockMs, PIN_LOCK_BASE_MS * 2, 'the next wrong one doubles it');
  t += r.lockMs;
  assert.equal(v.check('1234').ok, true, 'the right PIN after the wait resets the count');
  assert.equal(v.check('0000').lockMs, 0);
  assert.equal(pinLockMs(PIN_FREE_TRIES + 20), PIN_LOCK_MAX_MS);
});

test('the lock survives a reload (it lives in the store, not in memory)', () => {
  const kv = memKv();
  let t = 5;
  pinVault(kv, () => t).set('1111', 's');
  for (let i = 0; i < PIN_FREE_TRIES; i++) pinVault(kv, () => t).check('2222');
  assert.equal(pinVault(kv, () => t).lockedFor(), PIN_LOCK_BASE_MS);
});
