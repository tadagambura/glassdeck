// Tests which actions the Services page offers (ui/deck-services.js): node --test dev/
import test from 'node:test';
import assert from 'node:assert/strict';
import { createRequire } from 'node:module';

const { deckSvcVerbs } = createRequire(import.meta.url)('../ui/deck-services.js');
const verbs = (u) => deckSvcVerbs({ active: 'inactive', enabled: 'disabled', protected: false, ...u }).map(([k]) => k);

test('a stopped service can be started; a running one restarted or stopped', () => {
  assert.deepEqual(verbs({}), ['start', 'enable']);
  assert.deepEqual(verbs({ active: 'active', enabled: 'enabled' }), ['restart', 'stop', 'disable']);
  assert.deepEqual(verbs({ active: 'failed', enabled: 'static' }), ['start'], 'static units have no boot switch');
});

test('protected services can only be started or enabled', () => {
  assert.deepEqual(verbs({ active: 'active', enabled: 'enabled', protected: true }), []);
  assert.deepEqual(verbs({ protected: true }), ['start', 'enable']);
});
