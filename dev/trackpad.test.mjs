// Tests ui/deck-display.js's trackpad gestures: node --test dev/
import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import vm from 'node:vm';

const SRC = readFileSync(new URL('../ui/deck-display.js', import.meta.url), 'utf8');

function pad(opts = {}) {
  const ctx = vm.createContext({ Math, Number, Map, JSON, Object, TextDecoder, TextEncoder, Uint8Array, DataView, setInterval: () => 0, clearInterval() {} });
  vm.runInContext(SRC + '\nthis.DeckTrackpad = DeckTrackpad;', ctx);
  const sent = [];
  const p = new ctx.DeckTrackpad({ send: (m) => sent.push({ ...m }), size: () => ({ w: 1000, h: 500 }), speed: 1, ...opts });
  return { p, sent };
}
const clicks = (sent) => sent.filter((m) => m.t === 'pointer').map((m) => m.buttons);

test('one finger moves the pointer relative to where it was', () => {
  const { p, sent } = pad();
  p.down(1, 100, 100, 0);
  p.move(1, 200, 150);
  p.up(1, 500);
  assert.deepEqual(sent.at(-1), { t: 'pointer', x: 0.6, y: 0.6, buttons: 0 });
  // a new touch somewhere else doesn't jump the pointer
  p.down(1, 900, 400, 1000);
  p.move(1, 890, 400);
  assert.equal(sent.at(-1).x, 0.59);
  assert.ok(!clicks(sent).includes(1), 'moving never clicks');
});

test('with an older agent, the absolute pointer stays on the display', () => {
  const { p, sent } = pad();
  p.down(1, 0, 0, 0);
  p.move(1, -5000, 9000);
  assert.deepEqual([sent.at(-1).x, sent.at(-1).y], [0, 1]);
});

test('a tap clicks; a long or moving touch does not', () => {
  const { p, sent } = pad();
  p.down(1, 10, 10, 0); p.up(1, 100);
  assert.deepEqual(clicks(sent), [1, 0]);
  sent.length = 0;
  p.down(1, 10, 10, 1000); p.up(1, 1600);
  p.down(1, 10, 10, 3000); p.move(1, 60, 10); p.up(1, 3100);
  assert.ok(!clicks(sent).includes(1));
});

test('tap then hold drags, and lets go when the finger lifts', () => {
  const { p, sent } = pad();
  p.down(1, 10, 10, 0); p.up(1, 100);
  sent.length = 0;
  p.down(1, 10, 10, 250);
  p.move(1, 110, 10);
  assert.deepEqual(clicks(sent), [1, 1], 'button held while moving');
  p.up(1, 900);
  assert.equal(clicks(sent).at(-1), 0);
});

test('a double tap is exactly two clicks', () => {
  for (const relative of [false, true]) {
    const { p, sent } = pad({ relative });
    p.down(1, 10, 10, 0); p.up(1, 80);
    p.down(1, 10, 10, 200); p.up(1, 280);
    assert.deepEqual(sent.map((m) => m.buttons), [1, 0, 1, 0]);
    // and the next tap is a click of its own, not a drag
    sent.length = 0;
    p.down(1, 10, 10, 400);
    assert.equal(sent.length, 0);
    p.up(1, 480);
    assert.deepEqual(sent.map((m) => m.buttons), [1, 0]);
  }
});

test('two fingers scroll, and a two-finger tap right-clicks', () => {
  const { p, sent } = pad();
  p.down(1, 100, 300, 0); p.down(2, 200, 300, 5);
  p.move(1, 100, 200); p.move(2, 200, 200);
  p.up(1, 600); p.up(2, 610);
  const dy = sent.filter((m) => m.t === 'wheel').reduce((a, m) => a + m.dy, 0);
  assert.ok(dy > 50, `scrolled ${dy}`);
  assert.ok(!clicks(sent).includes(2));
  sent.length = 0;
  p.down(1, 100, 300, 1000); p.down(2, 200, 300, 1005);
  p.up(1, 1100); p.up(2, 1110);
  assert.deepEqual(clicks(sent), [2, 0]);
});

test('switching it off lets go of a drag', () => {
  const { p, sent } = pad();
  p.down(1, 10, 10, 0); p.up(1, 100); p.down(1, 10, 10, 200);
  p.reset();
  assert.equal(clicks(sent).at(-1), 0);
});

// Tada, 2026-12-05: the pointer stuck at the Extra Display's edge, only going
// up and down. With an agent that takes `move`, motion is relative to the
// real pointer, so nothing on the deck pins it to this display.
test('with a relative-pointer agent, motion is never pinned to this display', () => {
  const { p, sent } = pad({ relative: true });
  p.down(1, 0, 0, 0);
  p.move(1, -5000, 250);
  assert.deepEqual(sent.at(-1), { t: 'move', dx: -5, dy: 0.5, buttons: 0 });
  p.move(1, -6000, 250);
  assert.equal(sent.at(-1).dx, -1, 'still moving left past the edge');
  assert.ok(sent.every((m) => m.t === 'move'), 'no absolute pointer at all');
});

test('with a relative-pointer agent, taps and drags click where the pointer is', () => {
  const { p, sent } = pad({ relative: true });
  const btn = () => sent.filter((m) => m.t === 'move' && !('dx' in m)).map((m) => m.buttons);
  p.down(1, 10, 10, 0); p.up(1, 100);
  assert.deepEqual(btn(), [1, 0]);
  sent.length = 0;
  p.down(1, 10, 10, 250); p.move(1, 110, 10);
  assert.deepEqual(sent.at(-1), { t: 'move', dx: 0.1, dy: 0, buttons: 1 }, 'held while dragging');
  p.up(1, 900);
  assert.equal(sent.at(-1).buttons, 0);
});
