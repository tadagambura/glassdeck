// Tests dashboard sync through the hub (ui/deck-boards-sync.js) with a fake hub
// that does compare-and-set like gd-mod-hub: node --test dev/
import test from 'node:test';
import assert from 'node:assert/strict';
import { createRequire } from 'node:module';

const { BoardSync, boardsMerge } = createRequire(import.meta.url)('../ui/deck-boards-sync.js');

function fakeHub() {
  const hub = { doc: { rev: 0, boards: [] }, up: true };
  hub.call = async (m, p) => {
    if (!hub.up) throw new Error('unreachable');
    const doc = JSON.parse(JSON.stringify(hub.doc));
    if (m === 'hub.boards_get') return doc;
    if (p.base_rev !== hub.doc.rev) return { saved: false, doc };
    hub.doc = { rev: hub.doc.rev + 1, boards: JSON.parse(JSON.stringify(p.boards)) };
    return { saved: true, doc: JSON.parse(JSON.stringify(hub.doc)) };
  };
  return hub;
}
const B = (id, name, n = 0) => ({ id, name, widgets: Array.from({ length: n }, (_, i) => ({ id: `w${id}${i}`, type: 'cpu', x: 0, y: i, w: 2, h: 1 })) });
const deck = (hub) => new BoardSync(hub.call, null);

test('the first deck uploads; the second takes the hub copy', async () => {
  const hub = fakeHub();
  const a = deck(hub), b = deck(hub);
  assert.equal(await a.pull([B('b1', 'Main', 2)]), null);
  assert.equal(hub.doc.rev, 1);
  const got = await b.pull([B('b1', 'Dashboard')]); // a fresh deck's default board
  assert.deepEqual(got, [B('b1', 'Main', 2)]);
  assert.equal(b.rev, 1);
});

test('edits flow both ways in turn', async () => {
  const hub = fakeHub();
  const a = deck(hub), b = deck(hub);
  await a.pull([B('b1', 'Main', 1)]);
  await b.pull([B('b1', 'Dashboard')]);
  assert.equal(await a.push([B('b1', 'Main', 3)]), null);
  assert.deepEqual(await b.pull([B('b1', 'Main', 1)]), [B('b1', 'Main', 3)], 'b had no local edits: takes the hub copy');
});

test('a conflict keeps both: the hub copy wins, ours is kept as "(this deck)"', async () => {
  const hub = fakeHub();
  const a = deck(hub), b = deck(hub);
  await a.pull([B('b1', 'Main', 1)]);
  await b.pull([B('b1', 'Dashboard')]);
  await a.push([B('b1', 'Main', 2)]);          // rev 2
  const res = await b.push([B('b1', 'Main', 4)]); // b still thinks rev 1
  assert.deepEqual(res.map((x) => x.name), ['Main', 'Main (this deck)']);
  assert.equal(res[0].widgets.length, 2, "the hub's version");
  assert.equal(res[1].widgets.length, 4, "b's version, kept");
  assert.deepEqual(hub.doc.boards, res, 'and saved');
  assert.equal(new Set(res.map((x) => x.id)).size, 2, 'ids stay unique');
});

test('offline edits survive coming back; untouched deletes on the hub stick', async () => {
  const hub = fakeHub();
  const a = deck(hub), b = deck(hub);
  await a.pull([B('b1', 'Main', 1), B('b2', 'Media')]);
  await b.pull([B('b1', 'Dashboard')]);
  hub.up = false;
  await assert.rejects(b.push([B('b1', 'Main', 1), B('b2', 'Media'), B('b3', 'New', 1)]));
  hub.up = true;
  await a.push([B('b1', 'Main', 1)]);          // meanwhile a deletes Media
  const got = await b.pull([B('b1', 'Main', 1), B('b2', 'Media'), B('b3', 'New', 1)]);
  assert.deepEqual(got.map((x) => x.name), ['Main', 'New'], 'Media stays deleted (b never changed it); New is kept');
  assert.deepEqual(hub.doc.boards.map((x) => x.name), ['Main', 'New']);
});

test('merge rules on their own', () => {
  const base = [B('b1', 'A', 1)];
  assert.deepEqual(boardsMerge([B('b1', 'A', 1)], [B('b1', 'A', 1)], base), [B('b1', 'A', 1)]);
  assert.deepEqual(boardsMerge([], [B('b1', 'A', 2)], base).map((x) => x.name), ['A (this deck)'], 'deleted on the hub but changed here: kept');
  assert.deepEqual(boardsMerge([], [B('b1', 'A', 1)], base), [], 'deleted on the hub, untouched here: gone');
  assert.equal(boardsMerge(Array.from({ length: 32 }, (_, i) => B(`h${i}`, 'x')), [B('n1', 'new')], null).length, 32, 'never past 32');
});

test('schedule debounces to one save', async () => {
  const hub = fakeHub();
  const a = deck(hub);
  await a.pull([B('b1', 'Main')]);
  for (let i = 1; i <= 5; i++) a.schedule([B('b1', 'Main', i)], null, 20);
  await new Promise((r) => setTimeout(r, 80));
  assert.equal(hub.doc.rev, 2);
  assert.equal(hub.doc.boards[0].widgets.length, 5);
});
