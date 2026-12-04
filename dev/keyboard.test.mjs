// Tests the deck's on-screen keyboard logic (ui/deck-display.js): node --test dev/
import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import vm from 'node:vm';

const SRC = readFileSync(new URL('../ui/deck-display.js', import.meta.url), 'utf8');

function keys() {
  const ctx = vm.createContext({ Math, Number, Map, JSON, Object, TextDecoder, TextEncoder, Uint8Array, DataView, setInterval: () => 0, clearInterval() {} });
  vm.runInContext(SRC + '\nthis.DeckKeys = DeckKeys; this.DISPLAY_KEYS = DISPLAY_KEYS; this.deckKeyLabel = deckKeyLabel;', ctx);
  const sent = [];
  const k = new ctx.DeckKeys({ send: (m) => sent.push(`${m.code}${m.down ? 'v' : '^'}`) });
  return { k, sent, ctx };
}

test('a plain key goes down and up', () => {
  const { k, sent } = keys();
  k.press('KeyA');
  assert.deepEqual(sent, ['30v', '30^']);
});

test('a tapped modifier applies to the next key only', () => {
  const { k, sent } = keys();
  k.tapMod('ControlLeft');
  k.press('KeyC');
  k.press('KeyC');
  assert.deepEqual(sent, ['29v', '46v', '46^', '29^', '46v', '46^']);
});

test('a double-tapped modifier locks until tapped again', () => {
  const { k, sent } = keys();
  k.tapMod('ShiftLeft'); k.tapMod('ShiftLeft');
  k.press('KeyA'); k.press('KeyB');
  assert.deepEqual(sent, ['42v', '30v', '30^', '42^', '42v', '48v', '48^', '42^']);
  k.tapMod('ShiftLeft');
  sent.length = 0;
  k.press('KeyA');
  assert.deepEqual(sent, ['30v', '30^']);
});

test('modifiers combine and release in reverse order', () => {
  const { k, sent } = keys();
  k.tapMod('ControlLeft'); k.tapMod('AltLeft');
  k.press('Delete');
  assert.deepEqual(sent, ['29v', '56v', '111v', '111^', '56^', '29^']);
});

test('shortcuts send a whole chord; every key on the board is known', () => {
  const { k, sent, ctx } = keys();
  k.combo(['AltLeft', 'Tab']);
  assert.deepEqual(sent, ['56v', '15v', '15^', '56^']);
  for (const row of ctx.DeckKeys.ROWS) for (const c of row) assert.ok(ctx.DISPLAY_KEYS[c], c);
  for (const [, codes] of ctx.DeckKeys.SHORTCUTS) for (const c of codes) assert.ok(ctx.DISPLAY_KEYS[c], c);
  for (const [c] of ctx.DeckKeys.MODS) assert.ok(ctx.DISPLAY_KEYS[c], c);
  assert.equal(ctx.deckKeyLabel('Backslash'), '\\');
  assert.equal(ctx.deckKeyLabel('KeyQ'), 'Q');
});
