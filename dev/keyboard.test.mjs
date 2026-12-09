// Tests the deck's key map for the Extra Display (ui/deck-display.js): node --test dev/
import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import vm from 'node:vm';

const SRC = readFileSync(new URL('../ui/deck-display.js', import.meta.url), 'utf8');

function keys() {
  const ctx = vm.createContext({ Math, Number, Map, JSON, Object, TextDecoder, TextEncoder, Uint8Array, DataView, setInterval: () => 0, clearInterval() {} });
  vm.runInContext(SRC + '\nthis.DISPLAY_KEYS = DISPLAY_KEYS;', ctx);
  return ctx.DISPLAY_KEYS;
}

test('KeyboardEvent codes map to Linux evdev numbers', () => {
  const k = keys();
  assert.equal(k.KeyA, 30);
  assert.equal(k.KeyC, 46);
  assert.equal(k.KeyB, 48);
  assert.equal(k.ControlLeft, 29);
  assert.equal(k.ShiftLeft, 42);
  assert.equal(k.AltLeft, 56);
  assert.equal(k.Tab, 15);
  assert.equal(k.Delete, 111);
  assert.equal(k.Digit1, 2);
  assert.equal(k.Digit0, 11);
  assert.equal(k.F1, 59);
  assert.equal(k.F12, 88);
});
