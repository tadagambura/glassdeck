// Tests the dashboard layout model in ui/deck-widgets.js: node --test dev/
import test from 'node:test';
import assert from 'node:assert/strict';
import { createRequire } from 'node:module';

const require = createRequire(import.meta.url);
const { DeckBoards, deckWidget, WG_COLS } = require('../ui/deck-widgets.js');
deckWidget({ type: 'big', w: 3, h: 2, minW: 2, minH: 2, render() {} });
deckWidget({ type: 'small', w: 1, h: 1, render() {} });

const fresh = () => { const saves = []; return { m: new DeckBoards(null, (s) => saves.push(JSON.parse(JSON.stringify(s)))), saves }; };
const rects = (m) => m.board().widgets.map(({ x, y, w, h }) => [x, y, w, h]);

test('starts with one empty dashboard', () => {
  const { m } = fresh();
  assert.equal(m.boards.length, 1);
  assert.deepEqual(m.board().widgets, []);
});

test('add fills the first free space, row by row, and saves', () => {
  const { m, saves } = fresh();
  m.add('big'); m.add('big'); m.add('small');
  assert.deepEqual(rects(m), [[0, 0, 3, 2], [3, 0, 3, 2], [0, 2, 1, 1]]);
  assert.equal(saves.length, 3);
});

test('ids stay unique after a reload', () => {
  const { m } = fresh();
  m.add('small'); m.add('small');
  const m2 = new DeckBoards(m.toJSON());
  const ids = [...m.board().widgets.map((w) => w.id), m2.add('small').id];
  assert.equal(new Set(ids).size, 3);
});

test('move refuses overlaps and the grid edges', () => {
  const { m } = fresh();
  const a = m.add('small'), b = m.add('small');
  assert.equal(m.move(a.id, 1, 0), false, 'b is there');
  assert.equal(m.move(a.id, -1, 0), false, 'left edge');
  assert.equal(m.move(a.id, 0, -1), false, 'top edge');
  assert.equal(m.move(a.id, 0, 1), true);
  assert.deepEqual([a.x, a.y], [0, 1]);
  for (let i = 0; i < WG_COLS; i++) m.move(b.id, 1, 0);
  assert.equal(b.x, WG_COLS - 1, 'stops at the right edge');
});

test('resize keeps the minimum and the grid width', () => {
  const { m, saves } = fresh();
  const a = m.add('big');
  assert.equal(m.resize(a.id, -1, 0), true);
  const n = saves.length;
  assert.equal(m.resize(a.id, -1, 0), false, 'minW is 2');
  assert.equal(saves.length, n, 'a refused change is not saved');
  assert.equal(m.resize(a.id, 4, 0), true);
  assert.equal(a.w, WG_COLS);
  assert.equal(m.resize(a.id, 1, 0), false);
  assert.equal(m.resize(a.id, 0, 2), true);
  assert.equal(m.resize(a.id, 0, 1), false, 'height is capped');
});

test('remove and compact close the gaps', () => {
  const { m } = fresh();
  const a = m.add('big'), b = m.add('big'), c = m.add('small');
  m.remove(a.id); m.remove(b.id);
  assert.equal(c.y, 2);
  assert.equal(m.compact(), true);
  assert.equal(c.y, 0);
});

test('several dashboards: add, switch, rename, delete, last one stays', () => {
  const { m } = fresh();
  m.add('small');
  const b2 = m.addBoard('  Gaming ');
  assert.equal(b2.name, 'Gaming');
  assert.equal(m.current, b2.id);
  assert.deepEqual(m.board().widgets, [], 'a new board is empty');
  assert.equal(m.renameBoard(b2.id, '   '), false);
  assert.equal(m.renameBoard(b2.id, 'Work'), true);
  assert.equal(m.use('nope'), false);
  assert.equal(m.removeBoard(b2.id), true);
  assert.equal(m.boards.length, 1);
  assert.equal(m.board().widgets.length, 1, 'back on the first board');
  assert.equal(m.removeBoard(m.current), false);
});

test('a saved layout reloads as it was; broken entries are dropped', () => {
  const { m } = fresh();
  m.add('big'); m.addBoard('Two'); m.add('small');
  const saved = JSON.parse(JSON.stringify(m.toJSON()));
  const r = new DeckBoards(saved);
  assert.deepEqual(r.toJSON(), saved);
  saved.boards[0].widgets.push({ id: 'w99', type: 'x', x: 5, y: 0, w: 3, h: 1 }, null, { id: 'w98', type: 'x', x: 0, y: 0, w: 1.5, h: 1 });
  assert.equal(new DeckBoards(saved).board(saved.boards[0].id).widgets.length, 1);
  assert.equal(new DeckBoards({ boards: [] }).boards.length, 1, 'junk gives a default');
  assert.equal(new DeckBoards('nonsense').boards.length, 1);
});
