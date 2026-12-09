// Tests ui/deck-display.js's stream handling with a stub decoder: node --test dev/
import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import vm from 'node:vm';

const SRC = readFileSync(new URL('../ui/deck-display.js', import.meta.url), 'utf8');

function load({ hw = true } = {}) {
  const decoders = [];
  class VideoDecoder {
    constructor({ output, error }) { Object.assign(this, { output, error, state: 'unconfigured', decodeQueueSize: 0, chunks: [] }); decoders.push(this); }
    static async isConfigSupported(c) { return { supported: hw || c.hardwareAcceleration !== 'prefer-hardware' }; }
    configure(c) { this.config = c; this.state = 'configured'; }
    decode(chunk) { this.chunks.push(chunk); }
    close() { this.state = 'closed'; }
  }
  class EncodedVideoChunk { constructor(o) { Object.assign(this, o); } }
  const ctx = vm.createContext({ VideoDecoder, EncodedVideoChunk, TextDecoder, TextEncoder, DataView, Uint8Array, Number, JSON, Object, Math, atob, setInterval: () => 0, clearInterval() {}, Promise });
  vm.runInContext(SRC + '\nthis.DeckDisplay = DeckDisplay;', ctx);
  const sent = [], states = [];
  const canvas = { width: 0, height: 0, getContext: () => ({ drawImage() {} }), getBoundingClientRect: () => ({ left: 0, top: 0, width: 1000, height: 500 }) };
  const d = new ctx.DeckDisplay({ canvas, cursor: null, send: (m) => sent.push(m), onState: (s, why) => states.push([s, why]) });
  return { d, decoders, sent, states, canvas };
}

const enc = new TextEncoder();
const json = (type, o) => { const b = enc.encode(JSON.stringify(o)); const u = new Uint8Array(1 + b.length); u[0] = type; u.set(b, 1); return u.buffer; };
const frame = (key, ts, bytes = [0, 0, 0, 1, 0x65]) => {
  const u = new Uint8Array(9 + bytes.length); u[0] = key ? 2 : 3;
  new DataView(u.buffer).setBigUint64(1, BigInt(ts)); u.set(bytes, 9); return u.buffer;
};
const settle = () => new Promise((r) => setImmediate(r));

test('config, then frames: deltas wait for a key frame, timestamps pass through', async () => {
  const { d, decoders, canvas, states } = load();
  d.feed(json(1, { codec: 'avc1.640028', width: 1920, height: 1080 }));
  await settle();
  assert.equal(decoders.length, 1);
  assert.equal(decoders[0].config.hardwareAcceleration, 'prefer-hardware');
  assert.equal(decoders[0].config.optimizeForLatency, true);
  assert.equal(decoders[0].config.description, undefined, 'Annex-B: no description');
  assert.deepEqual([canvas.width, canvas.height], [1920, 1080]);
  d.feed(frame(false, 1));
  assert.equal(decoders[0].chunks.length, 0, 'a delta before any key frame is dropped');
  d.feed(frame(true, 2_000_000_123));
  d.feed(frame(false, 2_000_033_456));
  assert.deepEqual(decoders[0].chunks.map((c) => [c.type, c.timestamp, c.data.length]), [['key', 2_000_000_123, 5], ['delta', 2_000_033_456, 5]]);
  decoders[0].output({ close() {} });
  assert.deepEqual(states.map((s) => s[0]), ['live'], 'it starts out waiting');
  assert.deepEqual([d.stats.decoded, d.stats.dropped], [1, 1]);
});

test('no hardware decoder: falls back; a key frame missed meanwhile is asked for again', async () => {
  const { d, decoders, sent } = load({ hw: false });
  d.feed(json(1, { codec: 'avc1.42E01F', width: 640, height: 360 }));
  d.feed(frame(true, 1)); // arrives while the decoder is still being chosen
  await settle();
  assert.equal(decoders[0].config.hardwareAcceleration, undefined);
  assert.deepEqual(sent.filter((m) => m.t === 'keyframe').length, 1);
});

test('falling behind skips deltas and asks for one key frame', async () => {
  const { d, decoders, sent } = load();
  d.feed(json(1, { codec: 'avc1.640028', width: 1280, height: 720 }));
  await settle();
  d.feed(frame(true, 1));
  decoders[0].decodeQueueSize = 5;
  d.feed(frame(false, 2));
  d.feed(frame(false, 3));
  assert.equal(decoders[0].chunks.length, 1);
  assert.equal(sent.filter((m) => m.t === 'keyframe').length, 1);
  decoders[0].decodeQueueSize = 0;
  d.feed(frame(false, 4));
  assert.equal(decoders[0].chunks.length, 1, 'still waiting for the key frame');
  d.feed(frame(true, 5));
  assert.equal(decoders[0].chunks.length, 2);
});

test('decoder errors: reset and ask for a key frame, give up after three', async () => {
  const { d, decoders, sent, states } = load();
  d.feed(json(1, { codec: 'avc1.640028', width: 1280, height: 720 }));
  await settle();
  decoders[0].error(new Error('bad'));
  await settle();
  assert.equal(decoders.length, 2);
  assert.equal(decoders[0].state, 'closed');
  assert.equal(sent.filter((m) => m.t === 'keyframe').length, 1);
  decoders[1].error(new Error('bad'));
  decoders[2].error(new Error('still bad'));
  assert.equal(states.at(-1)[0], 'failed');
  assert.match(states.at(-1)[1], /still bad/);
  d.feed(frame(true, 9));
  assert.equal(decoders.length, 3, 'nothing after giving up');
});

test("the PC's goodbye ends it with its reason; unknown types are ignored", async () => {
  const { d, states } = load();
  d.feed(new Uint8Array([0x7f, 1, 2]).buffer);
  d.feed(json(5, { reason: 'The display was stopped on the PC.' }));
  assert.deepEqual(states.at(-1), ['ended', 'The display was stopped on the PC.']);
});

test('touch points map into the letterboxed picture', async () => {
  const { d } = load();
  d.feed(json(1, { codec: 'avc1.640028', width: 1600, height: 1000 }));
  // the element is 1000×500, so the 16:10 picture is 800×500, centred
  assert.deepEqual({ ...d.toDisplay(100, 250) }, { x: 0, y: 0.5 });
  assert.deepEqual({ ...d.toDisplay(900, 0) }, { x: 1, y: 0 });
  assert.equal(d.toDisplay(50, 250), null, 'the black bars are outside');
});

// The page shows on PCs without Extra Display, to say why (KDE, Sway, X11...)
function renderPage(cap) {
  const pages = [];
  const ctx = vm.createContext({
    deckPage: (p) => pages.push(p), deckCap: () => cap, window: { devicePixelRatio: 1.5 }, screen: { width: 1280, height: 720 },
    DECK: { host: { name: 'i7' } }, SVG: {}, store: { get: (k, d) => d, set() {} }, esc: (s) => String(s), toast() {}, VideoDecoder: function () {}, TextDecoder, Object, JSON, Math,
  });
  vm.runInContext(SRC, ctx);
  const sec = { innerHTML: '', querySelector: () => ({ addEventListener() {} }) };
  pages[0].render(sec);
  return { page: pages[0], html: sec.innerHTML };
}

test('an unsupported PC gets the reason and no Start', () => {
  const note = "Extra Display doesn't work on KDE Plasma yet.";
  const { page, html } = renderPage({ status: 'unsupported', note });
  assert.equal(page.showUnsupported, true);
  assert.match(html, /KDE Plasma/);
  assert.match(html, /data-start disabled/);
});

test('an available PC can start', () => {
  const { html } = renderPage({ status: 'available' });
  assert.doesNotMatch(html, /deck-err/);
  assert.doesNotMatch(html, /data-start disabled/);
});

test('the page says to close it here, not in the display settings', () => {
  // GNOME crashes if the screen is switched off in Settings while it's captured
  const { html } = renderPage({ status: 'available' });
  assert.match(html, /not in the PC's display settings/);
});

test('stats carry decode backlog and how unevenly frames travelled', () => {
  const { d } = load();
  const uneven = (...f) => d.constructor.unevenTravel(f.map(([sent, took]) => ({ sent, at: 5e6 + sent + took })));
  assert.equal(uneven([0, 3], [16, 3], [33, 3]), 0, 'even frames');
  assert.equal(uneven([0, 3], [5, 3], [400, 3], [410, 3], [1900, 3]), 0, 'a screen that changes now and then is not a bad link');
  assert.equal(uneven([0, 3], [16, 43], [33, 3], [50, 43]), 40, 'frames held up on the way');
  assert.equal(uneven([0, 3], [16, 20], [33, 37], [50, 54]), 17, 'each one later than the last: a queue is growing');
  assert.equal(uneven([0, 3], [16, 90]), 0, 'too few to say');
  d.arrivals = [100, 116, 190, 3000].map((at) => ({ at, sent: 0 }));
  const r = d.report(3100);
  assert.equal(r.t, 'stats');
  assert.equal(r.backlog, 0);
  assert.equal(r.travel_ms, 0, 'only the last 2 s counts');
  assert.equal(d.arrivals.length, 1);
});

test('a frame is noted with the time the PC sent it', () => {
  const { d } = load();
  d.feed(frame(true, 2_500_000));
  assert.equal(d.arrivals[0].sent, 2500);
});
