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
