// Tests the pretend PC's side of Extra Display, which the Android app is
// developed against: node --test dev/fake-display.test.mjs (no ffmpeg needed)
import test from 'node:test';
import assert from 'node:assert/strict';
import net from 'node:net';
import { once } from 'node:events';
import { fakeDisplay, pack, unpacker, unitSplitter, hasIdr, MSG } from './fake-display.mjs';

const AUD = [0, 0, 0, 1, 9, 0xf0];
const KEY = Buffer.from([...AUD, 0, 0, 0, 1, 0x67, 1, 0, 0, 0, 1, 0x68, 2, 0, 0, 1, 0x65, 3]);
const DELTA = Buffer.from([...AUD, 0, 0, 1, 0x41, 4]);
const SIZE = { op: 'start', width: 1920, height: 1200, fps: 60 };

// deltas before the first key frame must not reach the tablet
function canned(_size, onUnit) {
  const t = setInterval(() => { onUnit(DELTA, false); onUnit(KEY, true); onUnit(DELTA, false); }, 10);
  return { stop: () => clearInterval(t) };
}

async function pc(t, opts = {}) {
  const d = fakeDisplay({ port: 0, source: canned, log() {}, ...opts });
  await d.listen();
  t.after(() => d.close());
  return d;
}

/** Connects like the tablet. */
async function tablet(t, r, token = r.token) {
  const sock = net.connect(r.port, '127.0.0.1');
  t.after(() => sock.destroy());
  sock.on('error', () => {});
  const got = [];
  sock.on('data', unpacker((b) => got.push({ type: b[0], body: Buffer.from(b.subarray(1)) }), 1 << 20));
  const closed = new Promise((res) => sock.on('close', res));
  await once(sock, 'connect');
  sock.write(JSON.stringify({ token }) + '\n');
  const send = (m) => { const b = Buffer.from(JSON.stringify(m)); const h = Buffer.alloc(4); h.writeUInt32BE(b.length); sock.write(Buffer.concat([h, b])); };
  const until = async (ok) => { for (let i = 0; i < 300; i++) { if (ok()) return; await new Promise((res) => setTimeout(res, 10)); } throw new Error('timed out'); };
  return { got, sock, send, until, closed };
}

test('access units are split and key frames recognised, however the bytes arrive', () => {
  const out = [];
  const feed = unitSplitter((u, k) => out.push([u.length, k]));
  for (const b of Buffer.concat([KEY, DELTA, DELTA, KEY])) feed(Buffer.from([b]));
  assert.deepEqual(out, [[KEY.length, true], [DELTA.length, false], [DELTA.length, false]]);
  assert.equal(hasIdr(DELTA), false);
});

test('config first, then a key frame with SPS and PPS, then the rest', async (t) => {
  const d = await pc(t);
  const r = d.post(SIZE);
  assert.equal(r.relative_pointer, true);
  const tab = await tablet(t, r);
  await tab.until(() => tab.got.length > 4);
  assert.equal(tab.got[0].type, MSG.config);
  const cfg = JSON.parse(tab.got[0].body);
  assert.deepEqual([cfg.width, cfg.height], [1920, 1200]);
  assert.equal(tab.got[1].type, MSG.key);
  assert.deepEqual(tab.got[1].body.subarray(8), KEY);
  assert.equal(tab.got[2].type, MSG.delta);
});

test('a token works once, and a wrong one gets silence', async (t) => {
  const d = await pc(t);
  const r = d.post(SIZE);
  const bad = await tablet(t, r, 'nope');
  await bad.closed;
  assert.equal(bad.got.length, 0);
  const good = await tablet(t, r);
  await good.until(() => good.got.length);
  const again = await tablet(t, r);
  await again.closed;
  assert.equal(again.got.length, 0);
});

test('starting again keeps the monitor, and the new connection replaces the old one', async (t) => {
  const d = await pc(t);
  const one = await tablet(t, d.post(SIZE));
  await one.until(() => one.got.length > 1);
  const two = await tablet(t, d.post(SIZE));
  await one.closed;
  await two.until(() => two.got.length > 1);
  assert.equal(d.status().running, true);
  assert.ok(!one.got.some((m) => m.type === MSG.bye));
});

test('stop says bye and removes the monitor', async (t) => {
  const d = await pc(t);
  const tab = await tablet(t, d.post(SIZE));
  await tab.until(() => tab.got.length > 1);
  d.post({ op: 'stop' });
  await tab.closed;
  assert.equal(tab.got.at(-1).type, MSG.bye);
  assert.ok(JSON.parse(tab.got.at(-1).body).reason);
  assert.equal(d.status().running, false);
});

test('a dropped tablet keeps its monitor for a while, then loses it; so does a silent one', async (t) => {
  const d = await pc(t, { silentMs: 150 });
  const tab = await tablet(t, d.post(SIZE));
  await tab.until(() => tab.got.length > 1);
  tab.sock.destroy();
  await new Promise((r) => setTimeout(r, 50));
  assert.equal(d.status().running, true);
  await tab.until(() => !d.status().running);
  const mute = await tablet(t, d.post(SIZE));
  await mute.closed;
  assert.equal(d.status().running, false);
});

test('input arrives, split or joined; an oversized message ends the connection', async (t) => {
  const seen = [];
  const d = await pc(t, { onInput: (m) => seen.push(m) });
  const tab = await tablet(t, d.post(SIZE));
  tab.send({ t: 'touch', id: 0, phase: 'down', x: 0.5, y: 0.5 });
  tab.send({ t: 'key', code: 30, down: true });
  await tab.until(() => seen.length === 2);
  assert.equal(seen[1].code, 30);
  tab.sock.write(Buffer.from([0, 1, 0, 0]));
  await tab.closed;
});

test('a PC that cannot do it says why', async (t) => {
  const d = await pc(t, { reason: 'Needs the display driver.' });
  assert.equal(d.status().supported, false);
  assert.throws(() => d.post(SIZE), /driver/);
  assert.equal(pack(MSG.bye, { reason: 'x' }).readUInt32BE(0), 15);
});
