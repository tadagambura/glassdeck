// Tests ui/transport.js in both kinds, without a browser: node --test dev/
import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import vm from 'node:vm';

// values made inside the vm have its own prototypes; compare them as plain JSON
const plain = (x) => JSON.parse(JSON.stringify(x));
const same = (a, b, msg) => assert.deepEqual(plain(a), plain(b), msg);

const SRC = readFileSync(new URL('../ui/transport.js', import.meta.url), 'utf8');

function load(win) {
  const ctx = vm.createContext(Object.assign({ setTimeout, clearTimeout, AbortController, TypeError, Error, Promise, JSON, Map, Object, Uint8Array, TextDecoder, ArrayBuffer }, win));
  ctx.window = ctx;
  vm.runInContext(SRC, ctx);
  return ctx.GD;
}

// ---------------------------------------------------------------- legacy
function legacy(reply) {
  const calls = [];
  const fetch = async (url, opts) => {
    calls.push({ url, ...opts, body: opts.body && JSON.parse(opts.body) });
    return reply(url, opts);
  };
  const GD = load({ fetch });
  GD.legacy.configure({ host: () => '10.0.0.5', pin: () => '123456' });
  return { GD, calls };
}
const ok = (j) => ({ ok: true, status: 200, json: async () => j });

test('legacy: requests carry the PIN to the configured PC, as app.js always sent them', async () => {
  const { GD, calls } = legacy(() => ok({ hi: 1 }));
  assert.equal(GD.kind, 'legacy-http');
  same(await GD.legacy.request('/state'), { hi: 1 });
  assert.equal(calls[0].url, 'http://10.0.0.5:8787/state');
  assert.equal(calls[0].method, 'GET');
  same(calls[0].headers, { 'X-Deck-Pin': '123456' });
  await GD.legacy.request('/x', { method: 'POST', body: { a: 1 }, host: 'pc:9000', pin: '' });
  assert.equal(calls[1].url, 'http://pc:9000/x');
  same(calls[1].headers, { 'X-Deck-Pin': '', 'Content-Type': 'application/json' });
  same(calls[1].body, { a: 1 });
});

test('legacy: errors keep their old messages and gain protocol codes', async () => {
  let { GD } = legacy(() => ({ ok: false, status: 401, json: async () => ({ error: 'Wrong PIN' }) }));
  await assert.rejects(GD.legacy.request('/layout'), (e) => e.message === 'Wrong PIN' && e.status === 401 && e.code === -32001 && e instanceof Error);
  ({ GD } = legacy(() => ({ ok: false, status: 500, json: async () => { throw new SyntaxError('no json'); } })));
  await assert.rejects(GD.legacy.request('/layout'), (e) => e.message === 'The PC answered 500' && e.code === -32010);
  ({ GD } = legacy(() => { throw new TypeError('Failed to fetch'); }));
  await assert.rejects(GD.legacy.request('/state'), { message: "Can't reach the PC.", kind: 'connect' });
  ({ GD } = legacy((url, o) => new Promise((_, rej) => o.signal.addEventListener('abort', () => rej(Object.assign(new Error('aborted'), { name: 'AbortError' }))))));
  await assert.rejects(GD.legacy.request('/state', { timeout: 20 }), { message: "The PC didn't answer in time." });
});

test('legacy: v1 names it can honour, and an honest "unsupported" for the rest', async () => {
  const { GD, calls } = legacy(() => ok({ ok: true }));
  await GD.call('10.0.0.5', 'power.lock');
  await GD.call('10.0.0.5', 'media.play_pause');
  same(calls.map((c) => c.body), [{ type: 'power', value: 'lock' }, { type: 'media', value: 'playpause' }]);
  assert.ok(calls.every((c) => c.url.endsWith('/control') && c.method === 'POST'));
  await assert.rejects(GD.call('h', 'audio.mixer'), (e) => e.code === -32002 && /older GlassDeck server/.test(e.message));
  await assert.rejects(GD.subscribe('h', 'system.telemetry', {}, () => {}), { code: -32002 });
});

// ----------------------------------------------------------------- tauri
function tauri(handlers) {
  const listeners = new Map();
  const invoked = [];
  const emit = (event, payload) => (listeners.get(event) || []).forEach((f) => f({ event, payload }));
  const T = {
    core: {
      Channel: class { constructor() { this.onmessage = () => {}; } },
      invoke: async (cmd, args) => {
        invoked.push([cmd, args]);
        const h = handlers[cmd];
        if (!h) throw new Error('no handler for ' + cmd);
        return h(args, emit);
      },
    },
    event: {
      listen: async (event, f) => {
        if (!listeners.has(event)) listeners.set(event, []);
        listeners.get(event).push(f);
        return () => listeners.set(event, listeners.get(event).filter((g) => g !== f));
      },
    },
  };
  const GD = load({ __TAURI__: T, __TAURI_INTERNALS__: {}, fetch: () => { throw new Error('the deck must not fetch'); } });
  return { GD, invoked, emit, listeners };
}

test('tauri: commands, and errors from the deck as GdError', async () => {
  const { GD, invoked } = tauri({
    gd_hosts: () => [{ id: 'h1', name: 'i7', addr: 'a:8788', online: false }],
    gd_refresh: () => [{ id: 'h1', name: 'i7', addr: 'a:8788', online: true }],
    gd_call: () => { throw { kind: 'rpc', code: -32004, message: 'Confirm first', data: { confirm_token: 't' } }; },
  });
  assert.equal(GD.kind, 'tauri');
  assert.equal(GD.legacy, undefined, 'no PIN path in the deck app');
  assert.equal((await GD.hosts())[0].name, 'i7');
  assert.equal((await GD.refresh())[0].online, true);
  await assert.rejects(GD.call('h1', 'power.shutdown'), (e) => e.name === 'GdError' && e.code === -32004 && e.data.confirm_token === 't' && e.message === 'Confirm first');
  same(invoked[2], ['gd_call', { host: 'h1', method: 'power.shutdown', params: {} }]);
});

test('tauri: discover passes through; legacy finds nothing', async () => {
  const f = [{ name: 'i7', id: 'ab', addrs: ['10.0.0.2:8788'], paired: false }];
  const { GD, invoked } = tauri({ gd_discover: () => f });
  same(await GD.discover(), f);
  same(invoked[0], ['gd_discover', { ms: null }]);
  const { GD: L } = legacy(() => ok({}));
  same(await L.discover(), []);
});

test('tauri: wake goes to the deck; legacy says it cannot', async () => {
  const { GD, invoked } = tauri({ gd_wake: () => null });
  await GD.wake('h1');
  same(invoked[0], ['gd_wake', { host: 'h1' }]);
  const { GD: L } = legacy(() => ok({}));
  await assert.rejects(L.wake('h'), { code: -32002 });
});

test('tauri: blobs as raw bytes both ways', async () => {
  const { GD, invoked } = tauri({
    gd_get_blob: () => { const m = new TextEncoder().encode('image/png'); const b = new Uint8Array(1 + m.length + 3); b[0] = m.length; b.set(m, 1); b.set([1, 2, 3], 1 + m.length); return b.buffer; },
    gd_put_blob: (body) => { if (body[0] === 9) throw { kind: 'refused', message: "That isn't a sound file." }; return null; },
  });
  const got = await GD.getBlob('h1', '/v1/blob/abc');
  assert.equal(got.mime, 'image/png');
  same([...got.bytes], [1, 2, 3]);
  same(invoked[0], ['gd_get_blob', { host: 'h1', path: '/v1/blob/abc' }]);
  assert.equal(await GD.putBlob('h1', '/v1/blob/up', new Uint8Array([7, 8])), undefined);
  assert.deepEqual([...invoked[1][1]], [7, 8]);
  await assert.rejects(GD.putBlob('h1', '/v1/blob/up', [9]), { kind: 'refused', message: "That isn't a sound file." });
  const { GD: L } = legacy(() => ok({}));
  assert.equal(typeof L.getBlob, 'undefined', 'pages feature-detect blobs');
});

test('tauri: a stream delivers binary messages, takes JSON, ends once', async () => {
  let ch;
  const { GD, invoked } = tauri({ gd_stream_open: (a) => { ch = a.onEvent; return 's1'; }, gd_stream_send: () => null, gd_stream_close: () => null });
  const got = [];
  const ends = [];
  const s = await GD.openStream('h1', '/v1/stream/tok', (b) => got.push(b.byteLength), (e) => ends.push(e && e.message));
  ch.onmessage(new Uint8Array([1, 2, 3]).buffer);
  ch.onmessage(new Uint8Array([9, 9, 9, 9, 9]).subarray(1, 3)); // a view: only its own bytes
  await s.send({ t: 'keyframe' });
  ch.onmessage({ ended: true, error: { kind: 'closed', message: 'The PC closed the stream.' } });
  ch.onmessage({ ended: true });
  same(got, [3, 2]);
  same(ends, ['The PC closed the stream.']);
  same(invoked[0][0], 'gd_stream_open');
  same(invoked[1], ['gd_stream_send', { stream: 's1', text: '{"t":"keyframe"}' }]);
  s.close();
  same(invoked.at(-1), ['gd_stream_close', { stream: 's1' }]);
});

test('tauri: the deck window controls', async () => {
  const { GD, invoked } = tauri({ deck_fullscreen: (a) => a.on, deck_keep_awake: () => null });
  assert.equal(await GD.app.fullscreen(1), true);
  await GD.app.keepAwake(false);
  same(invoked, [['deck_fullscreen', { on: true }], ['deck_keep_awake', { on: false }]]);
});

test('tauri: subscription events, including ones that beat the subscribe reply', async () => {
  const { GD, invoked, emit } = tauri({
    gd_subscribe: (args, emit) => {
      emit('gd:event', { sub: 'd1', data: { n: 0 } }); // arrives before the id does
      return 'd1';
    },
    gd_unsubscribe: () => null,
  });
  const got = [];
  const status = [];
  const stop = await GD.subscribe('h1', 'system.telemetry', null, (d) => got.push(d.n), (s, err) => status.push([s, err && err.message]));
  emit('gd:event', { sub: 'd1', data: { n: 1 } });
  emit('gd:event', { sub: 'other', data: { n: 99 } });
  emit('gd:event', { sub: 'd1', status: 'reconnecting' });
  emit('gd:event', { sub: 'd1', status: 'live' });
  emit('gd:event', { sub: 'd1', data: { n: 2 } });
  same(got, [0, 1, 2]);
  same(invoked[0], ['gd_subscribe', { host: 'h1', topic: 'system.telemetry', params: {} }]);
  stop();
  stop();
  assert.equal(invoked.filter(([c]) => c === 'gd_unsubscribe').length, 1);
  emit('gd:event', { sub: 'd1', data: { n: 3 } });
  same(got, [0, 1, 2], 'nothing after stop');
  same(status, [['reconnecting', null], ['live', null]]);

  const s2 = await GD.subscribe('h1', 't', {}, () => {}, (s, err) => status.push([s, err && err.message]));
  emit('gd:event', { sub: 'd1', ended: true, error: { kind: 'rpc', code: -32001, message: 'Not allowed' } });
  same(status.at(-1), ['ended', 'Not allowed']);
  s2();
});

test('tauri: pairing shows the words, sends the answer, reports the wait on the PC', async () => {
  let resolvePair;
  const { GD, invoked, emit, listeners } = tauri({
    gd_pair: () => new Promise((r) => { resolvePair = r; emit('gd:pair-words', { words: ['a', 'b', 'c', 'd'] }); }),
    gd_pair_confirm: (args, emit) => { if (args.matches) { emit('gd:pair-status', { stage: 'approve_on_pc' }); resolvePair({ id: 'h1', name: 'i7' }); } return true; },
  });
  const seen = [];
  const host = await GD.pair('10.0.0.2', '123456', '', {
    onWords: async (w) => { seen.push(w.join(' ')); return true; },
    onStatus: (s) => seen.push(s),
  });
  assert.equal(host.name, 'i7');
  same(seen, ['a b c d', 'approve_on_pc']);
  same(invoked[0], ['gd_pair', { addr: '10.0.0.2', code: '123456', name: null }]);
  same(invoked[1], ['gd_pair_confirm', { matches: true }]);
  assert.equal(listeners.get('gd:pair-words').length, 0, 'listeners are removed afterwards');
});

test('tauri: a failing onWords still answers, with no', async () => {
  let resolvePair;
  const { GD, invoked } = tauri({
    gd_pair: (a, emit) => new Promise((r, rej) => { resolvePair = rej; emit('gd:pair-words', { words: ['a', 'b', 'c', 'd'] }); }),
    gd_pair_confirm: (args) => { resolvePair({ kind: 'pairing', message: "Stopped: the words didn't match." }); return true; },
  });
  await assert.rejects(GD.pair('x', '123456', 'n', { onWords: () => { throw new Error('ui broke'); } }), { kind: 'pairing' });
  same(invoked[1], ['gd_pair_confirm', { matches: false }]);
});
