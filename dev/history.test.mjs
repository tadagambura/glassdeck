// Tests the hub history chart path (ui/deck-history.js): node --test dev/
import test from 'node:test';
import assert from 'node:assert/strict';
import { createRequire } from 'node:module';

const { histPath } = createRequire(import.meta.url)('../ui/deck-history.js');
const pts = (list) => list.map(([ts, v]) => ({ ts, v }));

test('a steady series is one line', () => {
  const d = histPath(pts([[0, 0], [10, 50], [20, 100]]), 0, 20, 100, 10);
  assert.equal(d, 'M0.0,10.0 L50.0,5.0 L100.0,0.0');
});

test('a gap starts a new segment instead of joining across it', () => {
  const d = histPath(pts([[0, 10], [10, 10], [20, 10], [80, 10], [90, 10]]), 0, 100, 100, 10);
  assert.equal((d.match(/M/g) || []).length, 2);
});

test('nothing to draw draws nothing; values are clamped', () => {
  assert.equal(histPath([], 0, 10), '');
  assert.equal(histPath(null, 0, 10), '');
  assert.equal(histPath(pts([[5, 50]]), 10, 0), '');
  assert.equal(histPath(pts([[0, 150], [10, -5], [20, NaN]]), 0, 10, 100, 10), 'M0.0,0.0 L100.0,10.0');
});
