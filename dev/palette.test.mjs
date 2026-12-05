// Tests the command palette's catalog and search in ui/deck-palette.js: node --test dev/
import test from 'node:test';
import assert from 'node:assert/strict';
import { createRequire } from 'node:module';
import { readFileSync } from 'node:fs';

const require = createRequire(import.meta.url);
const { PAL_METHODS, PAL_LISTED, palConfirm, palRisk, palMatch, palRank } = require('../ui/deck-palette.js');
const bundle = (mod) => JSON.parse(readFileSync(new URL(`../protocol/v1/${mod}.schema.json`, import.meta.url), 'utf8'));

test('every palette method exists in protocol/v1', () => {
  for (const m of [...PAL_METHODS, ...PAL_LISTED]) {
    const [mod, type] = m.schema.split(':');
    assert.equal(m.method.split('.')[0], mod, `${m.method} is in ${mod}`);
    const def = bundle(mod).$defs[type];
    assert.ok(def, `${m.schema} is missing for ${m.method}`);
    assert.equal(def.$id, `urn:glassdeck:v1:${mod}:${type}`);
  }
});

test('risk levels follow PROTOCOL.md: Destructive and process.kill ask for the PIN, Benign is tap', () => {
  const risk = Object.fromEntries([...PAL_METHODS, ...PAL_LISTED].map((m) => [m.method, m.risk]));
  for (const m of ['power.suspend', 'power.reboot', 'power.shutdown', 'process.end']) assert.equal(palConfirm(risk[m]), 'pin', m);
  for (const m of ['power.lock', 'power.cancel', 'media.play_pause', 'media.next', 'media.prev', 'apps.launch']) assert.equal(palConfirm(risk[m]), 'tap', m);
  assert.equal(palConfirm('read'), 'none');
  assert.equal(palConfirm(undefined), 'none');
});

test('the power and process bundles still say so in their titles', () => {
  assert.match(bundle('power').title, /the rest: power\.shutdown, Destructive/);
  assert.match(bundle('process').title, /end: process\.kill/);
});

test('palMatch: every word must match; whole words beat prefixes beat substrings', () => {
  assert.equal(palMatch('', 'anything'), 0);
  assert.equal(palMatch('shu', 'Shut down the PC'), 2);
  assert.equal(palMatch('down', 'Shut down the PC'), 3);
  assert.equal(palMatch('hut', 'Shut down the PC'), 1);
  assert.equal(palMatch('shut sleep', 'Shut down the PC'), -1);
  assert.equal(palMatch('CAFÉ', 'Open Cafe'), 3, 'case and accents are ignored');
});

test('palRank: best match first, labels beat keywords, pages before actions on ties', () => {
  const items = [
    { kind: 'action', label: 'Put the PC to sleep', words: 'suspend' },
    { kind: 'action', label: 'Restart the PC', words: 'reboot' },
    { kind: 'page', label: 'Power' },
    { kind: 'process', label: 'End firefox', words: 'kill' },
    { kind: 'app', label: 'Open Firefox' },
  ];
  assert.deepEqual(palRank(items, 'reboot').map((i) => i.label), ['Restart the PC']);
  assert.deepEqual(palRank(items, 'firefox').map((i) => i.kind), ['app', 'process']);
  assert.equal(palRank(items, 'p')[0].label, 'Power');
  assert.equal(palRank(items, '').length, items.length);
  assert.equal(palRank(items, '', 2).length, 2);
  assert.deepEqual(palRank(items, 'zzz'), []);
});

test("palRisk: the PC's session.hello decides; older PCs use the fallback", () => {
  const hello = { methods: [
    { method: 'power.shutdown', scope: 'power.shutdown', risk: 'destructive' },
    { method: 'process.end', scope: 'process.kill', risk: 'consequential' },
    { method: 'media.next', scope: 'media', risk: 'benign' },
    { method: 'system.info', scope: 'monitor.read', risk: 'read' },
    { method: 'odd.thing', scope: 'x', risk: 'something-new' },
  ] };
  assert.equal(palRisk('power.shutdown', hello, 'control'), 'power', 'the PC wins over the fallback');
  assert.equal(palRisk('process.end', hello, 'control'), 'power');
  assert.equal(palRisk('media.next', hello, 'power'), 'control');
  assert.equal(palRisk('system.info', hello, 'control'), 'read');
  assert.equal(palRisk('odd.thing', hello, undefined), 'power', 'an unknown risk is treated as the most careful');
  assert.equal(palRisk('media.prev', hello, 'control'), null, 'the PC lacks it: not offered');
  assert.equal(palRisk('media.prev', { capabilities: [] }, 'control'), 'control', 'an older PC: fallback');
  assert.equal(palRisk('media.prev', null, 'control'), 'control');
});
