// The deck's main navigation (ui/deck.js): exactly five main pages, every
// page a tab of one of them, swipe detection. node --test dev/
import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import vm from 'node:vm';

const read = (f) => readFileSync(new URL('../ui/' + f, import.meta.url), 'utf8');

function load() {
  const mem = new Map();
  const ctx = vm.createContext({
    SVG: new Proxy({}, { get: () => '<svg/>' }), DECK_ICONS: new Proxy({}, { get: () => '<svg/>' }),
    store: { get: (k, d) => (mem.has(k) ? mem.get(k) : d), set: (k, v) => mem.set(k, v) },
    esc: (s) => String(s), console, Object, JSON, Math, Promise, Error, Array, String, Number, Map, Set,
  });
  vm.runInContext(read('deck.js') + '\nthis.X = { DECK, DECK_MAIN, DECK_PAGES, deckPage, deckMainOf, deckIsSwipe, deckTabs };', ctx);
  return ctx.X;
}

test('the main navigation is exactly the five pages of the brief', () => {
  const { DECK_MAIN } = load();
  assert.deepEqual([...DECK_MAIN.map((m) => m.label)], ['Home', 'Media', 'My Apps', 'Displays', 'Cyber Networking']);
});

test('every page shipped in ui/ is a tab of a main page', () => {
  for (const f of ['deck-apps.js', 'deck-health.js', 'deck-media.js', 'deck-processes.js', 'deck-sound.js', 'deck-power.js', 'deck-services.js', 'deck-widgets.js', 'deck-display.js', 'deck-monitors.js']) {
    const m = read(f).match(/deckPage\(\{[\s\S]*?parent:\s*'(\w+)'/);
    assert.ok(m, `${f} has no parent`);
    assert.ok(['home', 'media', 'apps', 'displays', 'cyber'].includes(m[1]), `${f}: ${m[1]}`);
  }
});

test('pages map to their main page; one without a parent goes under More', () => {
  const X = load();
  X.deckPage({ id: 'extra', label: 'Extra', render() {} });
  assert.equal(X.DECK_PAGES.find((p) => p.id === 'extra').more, true);
  assert.equal(X.deckMainOf('overview'), 'home');
  assert.equal(X.deckMainOf('network'), 'cyber');
  assert.equal(X.deckMainOf('nope'), 'home');
  assert.throws(() => X.deckPage({ id: 'bad', parent: 'health', render() {} }));
});

test('a swipe is long, sideways and quick', () => {
  const { deckIsSwipe } = load();
  assert.equal(deckIsSwipe(-120, 10, 200), true);
  assert.equal(deckIsSwipe(120, -30, 500), true);
  assert.equal(deckIsSwipe(60, 0, 100), false);    // too short
  assert.equal(deckIsSwipe(120, 90, 200), false);  // too diagonal (scrolling)
  assert.equal(deckIsSwipe(150, 0, 1500), false);  // too slow (a drag)
});

test("Cyber Networking opens on Archie's Network; Network Map is separate; Services isn't a tab", () => {
  const X = load();
  const ctx = { deckPage: X.deckPage, SVG: new Proxy({}, { get: () => '<svg/>' }) };
  vm.runInContext(read('deck-services.js'), vm.createContext(Object.assign(ctx, { console, Object, JSON, Math, Promise, Error, Array, String, Number, Map, Set })));
  const all = X.DECK_PAGES.filter((p) => p.parent === 'cyber' && !p.more).map((p) => p.label);
  assert.equal(all[0], "Archie's Network");
  assert.ok(all.includes('Network Map'));
  assert.ok(!all.includes('Services'));
  assert.equal(X.DECK_PAGES.find((p) => p.id === 'services').more, true, 'still reachable from Hosts');
});
