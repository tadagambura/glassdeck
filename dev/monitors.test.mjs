// Displays › Monitors geometry (ui/deck-monitors.js): node --test dev/
import test from 'node:test';
import assert from 'node:assert/strict';
import { createRequire } from 'node:module';

const require = createRequire(import.meta.url);
const { MonLayout, monScreens } = require('../ui/deck-monitors.js');

// the i7 as GNOME reported it on 2026-12-04: Lenovo main, the RTK turned to portrait on its right
const I7 = {
  layout_mode: 1, can_change: true, revert_after_s: 15,
  monitors: [
    { connector: 'DP-1', name: 'Lenovo 24"', virtual: false, modes: [
      { id: '1920x1080@99.930', width: 1920, height: 1080, refresh: 99.93, scales: [1, 1.25], current: false, preferred: false },
      { id: '1920x1080@60.000', width: 1920, height: 1080, refresh: 60, scales: [1, 1.25], current: true, preferred: true }] },
    { connector: 'HDMI-1', name: 'RTK 27"', virtual: false, modes: [{ id: '1920x1080@60.000', width: 1920, height: 1080, refresh: 60, scales: [1], current: true, preferred: true }] },
    { connector: 'Meta-0', name: 'Virtual', virtual: true, modes: [{ id: '1920x1080@60.000', width: 1920, height: 1080, refresh: 60, scales: [1], current: true, preferred: true }] },
  ],
  logical: [
    { x: 1920, y: 0, scale: 1, transform: 1, primary: false, monitors: [{ connector: 'HDMI-1', mode: '1920x1080@60.000' }] },
    { x: 0, y: 394, scale: 1, transform: 0, primary: true, monitors: [{ connector: 'DP-1', mode: '1920x1080@60.000' }] },
    { x: 3000, y: 0, scale: 1, transform: 0, primary: false, monitors: [{ connector: 'Meta-0', mode: '1920x1080@60.000' }] },
  ],
};

test('screens come from the real layout, portrait swapped', () => {
  const s = monScreens(I7);
  const hdmi = s.find((x) => x.connector === 'HDMI-1');
  assert.deepEqual([hdmi.w, hdmi.h, hdmi.x], [1080, 1920, 1920]);
  assert.equal(s.find((x) => x.connector === 'Meta-0').virtual, true);
});

test('scale shrinks a screen in logical layout mode only', () => {
  const m = { width: 1920, height: 1080 };
  assert.deepEqual({ ...MonLayout.size(m, 1.25, 0, 1) }, { w: 1536, h: 864 });
  assert.deepEqual({ ...MonLayout.size(m, 1.25, 0, 2) }, { w: 1920, h: 1080 });
  assert.deepEqual({ ...MonLayout.size(m, 1, 3, 1) }, { w: 1080, h: 1920 });
});

test('a dropped screen snaps against its neighbour and never overlaps', () => {
  const dp = { x: 0, y: 0, w: 1920, h: 1080 };
  // dropped a little right of DP-1 and slightly low: lands touching, tops aligned
  assert.deepEqual({ ...MonLayout.snap({ x: 1990, y: 50, w: 1920, h: 1080 }, [dp]) }, { x: 1920, y: 0 });
  // dropped on top of it: pushed to the nearest free side
  const r = MonLayout.snap({ x: 300, y: 100, w: 1920, h: 1080 }, [dp]);
  assert.equal(MonLayout.overlaps({ ...r, w: 1920, h: 1080 }, dp), false);
  // dropped above
  assert.deepEqual({ ...MonLayout.snap({ x: 30, y: -1200, w: 1920, h: 1080 }, [dp]) }, { x: 0, y: -1080 });
});

test('the request is normalised to 0,0 and names one mode per screen', () => {
  const s = MonLayout.normalise(monScreens(I7).filter((x) => !x.virtual));
  assert.equal(Math.min(...s.map((x) => x.x)), 0);
  assert.equal(Math.min(...s.map((x) => x.y)), 0);
  const p = MonLayout.params(s);
  assert.equal(p.logical.length, 2);
  assert.equal(p.logical.filter((l) => l.primary).length, 1);
  assert.deepEqual({ ...p.logical[0].monitors[0] }, { connector: 'HDMI-1', mode: '1920x1080@60.000' });
});

test('a dragged window snaps like the first GlassDeck: top = full, sides = halves, corners = quarters', () => {
  const { WinZones } = require('../ui/deck-monitors.js');
  assert.equal(WinZones.at(0.5, 0.05, false), 'full');
  assert.equal(WinZones.at(0.05, 0.5, false), 'left');
  assert.equal(WinZones.at(0.95, 0.5, false), 'right');
  assert.equal(WinZones.at(0.05, 0.1, false), 'tl');
  assert.equal(WinZones.at(0.95, 0.9, false), 'br');
  assert.equal(WinZones.at(0.5, 0.5, false), 'move');
  // portrait: top and bottom halves, sides are just moves
  assert.equal(WinZones.at(0.05, 0.3, true), 'top');
  assert.equal(WinZones.at(0.5, 0.8, true), 'bottom');
  assert.equal(WinZones.at(0.05, 0.5, true), 'move');
});

test('the move preview keeps the window its size, centred on the finger, on the screen', () => {
  const { WinZones } = require('../ui/deck-monitors.js');
  const screen = { w: 2000, h: 1000 };
  const [x, y, w, h, label] = WinZones.box('move', 0.5, 0.5, { width: 1000, height: 500, maximized: false }, screen);
  assert.deepEqual([x, y, w, h, label], [0.25, 0.25, 0.5, 0.5, 'Move here']);
  // near the edge it stays on the screen
  assert.deepEqual(WinZones.box('move', 0.99, 0.01, { width: 1000, height: 500 }, screen).slice(0, 2), [0.5, 0]);
  // a maximized window comes out at 70%
  assert.deepEqual(WinZones.box('move', 0.5, 0.5, { width: 2000, height: 1000, maximized: true }, screen).slice(2, 4), [0.7, 0.7]);
  assert.equal(WinZones.box('tr', 0.9, 0.1, {}, screen)[4], 'Top-right quarter');
});

test('fit: the arrangement fills its room, wholly inside it, screens apart', () => {
  const screens = monScreens(I7);
  for (const [W, H] of [[850, 530], [752, 388], [990, 300]]) {
    const { k, rects } = MonLayout.fit(screens, W, H, 8, 10);
    const right = Math.max(...rects.map((r) => r.l + r.w)), bottom = Math.max(...rects.map((r) => r.t + r.h));
    const left = Math.min(...rects.map((r) => r.l)), top = Math.min(...rects.map((r) => r.t));
    assert.ok(left >= 7.99 && top >= 7.99 && right <= W - 7.99 && bottom <= H - 7.99, `inside ${W}x${H}`);
    assert.ok(Math.abs(right - left - (W - 16)) < 0.01 || Math.abs(bottom - top - (H - 16)) < 0.01, `fills ${W}x${H}`);
    const [a, b] = [...rects].sort((x, y) => x.l - y.l);
    assert.ok(Math.abs(b.l - (a.l + a.w) - 10) < 0.01, 'a gap between them');
    assert.ok(rects.every((r) => Math.abs(r.w - r.s.w * k) < 0.01));
  }
});

test('the same layout is the same in any order, and any change shows', () => {
  const copy = JSON.parse(JSON.stringify(I7));
  copy.logical.reverse();
  assert.ok(MonLayout.same(I7, copy));
  for (const [k, v] of [['x', 5], ['y', 5], ['scale', 1.25], ['transform', 2], ['primary', true], ['monitors', [{ connector: 'HDMI-1', mode: 'other' }]]]) {
    const d = JSON.parse(JSON.stringify(I7));
    d.logical[0][k] = v;
    assert.ok(!MonLayout.same(I7, d), k);
  }
  assert.ok(!MonLayout.same(I7, { logical: I7.logical.slice(1) }), 'a screen fewer');
});
