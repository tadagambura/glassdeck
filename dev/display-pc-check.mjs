// Checks the PC side of Extra Display against a running pc/GlassDeck.ps1
// (GLASSDECK_DISPLAY_TEST=1). Acts as the tablet: real HTTP, real TCP.
//   node dev/display-pc-check.mjs <pin> <ffmpeg.exe>
import net from 'node:net';
import { writeFileSync, mkdtempSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { spawnSync } from 'node:child_process';
import { Tablet, api, ok, sleep } from './display-tablet.mjs';

const [pin, ffmpeg] = process.argv.slice(2);
const { http, start } = api(pin);

const nalTypes = b => {
  const t = [];
  for (let i = 0; i + 4 < b.length; i++) if (!b[i] && !b[i + 1] && !b[i + 2] && b[i + 3] === 1) t.push(b[i + 4] & 31);
  return t;
};

try {
  let st = await http('GET');
  ok(st.supported === true && st.running === false, `GET /display: ${JSON.stringify(st)}`);
  ok((await start({ width: 99999 })).status === 400, 'a silly size is refused');

  // the stream itself
  const a = await start();
  ok(a.status === 200 && a.port === 8789 && /^[0-9a-f]{64}$/.test(a.token), `start: ${a.width}x${a.height} on ${a.port}`);
  const t1 = new Tablet(a.port, a.token); t1.beat();
  await t1.until(() => t1.frames().length >= 60, 30000, '60 frames');
  const cfg = JSON.parse(t1.messages[0].body);
  ok(t1.messages[0].type === 1 && /^avc1\.[0-9A-F]{6}$/.test(cfg.codec) && cfg.width === a.width && cfg.height === a.height, `config comes first: ${JSON.stringify(cfg)}`);
  const f = t1.frames();
  ok(f[0].type === 2, 'the first frame is a key frame');
  for (const k of f.filter(x => x.type === 2)) {
    const n = nalTypes(k.body.subarray(8));
    if (n[0] !== 7 || n[1] !== 8 || !n.includes(5)) throw new Error(`FAILED: key frame NALs ${n}`);
  }
  ok(f.every((x, i) => !i || x.body.readBigUInt64BE(0) > f[i - 1].body.readBigUInt64BE(0)), 'timestamps only go up');
  const span = (f.at(-1).at - f[0].at) / 1000;
  console.log(`   ${f.length} frames in ${span.toFixed(2)} s (${(f.length / span).toFixed(1)} a second)`);
  const file = join(mkdtempSync(join(tmpdir(), 'gd-')), 'out.h264');
  writeFileSync(file, Buffer.concat(f.map(x => x.body.subarray(8))));
  const d = spawnSync(ffmpeg, ['-hide_banner', '-v', 'error', '-stats', '-i', file, '-f', 'null', '-'], { encoding: 'utf8' });
  const decoded = Number([...d.stderr.matchAll(/frame=\s*(\d+)/g)].at(-1)?.[1]);
  ok(d.status === 0 && decoded === f.length && !/error|invalid/i.test(d.stderr), `ffmpeg decodes all ${decoded} frames without an error`);

  // tokens
  const bad = new Tablet(a.port, 'f'.repeat(64)), again = new Tablet(a.port, a.token);
  await bad.until(() => bad.closed && again.closed, 4000, 'refusing bad tokens');
  ok(bad.raw === 0 && again.raw === 0, 'a wrong token and a used token are closed without a byte');
  ok(!t1.closed, 'the real tablet stays connected meanwhile');

  // reconnect
  const b = await start();
  ok(b.token !== a.token, 'start again with the same size gives a new token');
  const t2 = new Tablet(b.port, b.token); t2.beat();
  await t2.until(() => t2.frames().length >= 5, 20000, 'frames after reconnecting');
  await t1.until(() => t1.closed, 4000, 'closing the old connection'); t1.quiet();
  ok(t2.messages[0].type === 1 && t2.frames()[0].type === 2, 'the new connection starts with config and a key frame');
  ok(!!t1.bye(), `the old one is told: "${t1.bye()}"`);

  // asking for a key frame
  await sleep(2500);
  const before = t2.messages.length; t2.send({ t: 'keyframe' });
  await t2.until(() => t2.messages.slice(before).some(m => m.type === 2), 6000, 'a key frame on request');
  ok(true, 'a key frame comes when asked for');

  // rubbish doesn't hurt
  t2.send({ t: 'nonsense', x: 'y' }); t2.send([1, 2]); t2.send('x');
  const n0 = t2.frames().length; await t2.until(() => t2.frames().length > n0 + 5, 5000, 'frames after rubbish');
  ok(!t2.closed, 'unknown messages are ignored');

  // a short gap keeps the display
  t2.quiet(); t2.s.destroy(); await sleep(4000);
  ok((await http('GET')).running === true, 'still there 4 s after the connection dropped');
  const c = await start();
  const t3 = new Tablet(c.port, c.token); t3.beat();
  await t3.until(() => t3.frames().length >= 5, 20000, 'frames after a gap');

  // silence: connected, but no messages
  t3.quiet(); const s0 = Date.now();
  await t3.until(() => t3.closed, 16000, 'ending a silent connection');
  const took = (Date.now() - s0) / 1000;
  ok(took > 7 && took < 14, `a silent tablet is dropped after ${took.toFixed(1)} s: "${t3.bye()}"`);
  ok((await http('GET')).running === false, 'and the display is gone');

  // back with a new token just before the old connection counts as silent
  const g = await start(); const t5 = new Tablet(g.port, g.token); t5.beat();
  await t5.until(() => t5.frames().length >= 1, 20000, 'a frame before going quiet');
  t5.quiet(); await sleep(7000);
  const h = await start();
  await t5.until(() => t5.closed, 8000, 'closing the silent connection');
  ok((await http('GET')).running === true, 'a silent connection closes, and the display waits for the tablet that asked again');
  const t6 = new Tablet(h.port, h.token); t6.beat();
  await t6.until(() => t6.frames().length >= 5, 20000, 'frames for the tablet that came back');

  // another size while connected starts over, on the same port
  const i = await start({ width: 1280, height: 800 });
  ok(i.status === 200 && i.port === 8789, `another size starts over: ${JSON.stringify({ ...i, token: undefined })}`);
  await t6.until(() => t6.closed, 4000, 'closing the old size'); t6.quiet();
  const t7 = new Tablet(i.port, i.token); t7.beat();
  await t7.until(() => t7.frames().length >= 5, 20000, 'frames after another size');
  await http('POST', { op: 'stop' }); await t7.until(() => t7.closed, 4000, 'closing that too'); t7.quiet();

  // a tablet that stops reading and never hangs up, as without Wi-Fi: the port comes free anyway
  const j = await start(); const t8 = new Tablet(j.port, j.token); t8.beat();
  await t8.until(() => t8.frames().length >= 1, 20000, 'a frame before it hangs');
  t8.s.pause(); t8.quiet();
  const k0 = Date.now(), k = await start({ width: 1280, height: 800 });
  ok(k.status === 200, `another size while the tablet hangs, after ${Date.now() - k0} ms: ${k.error || 'started'}`);
  t8.s.destroy();
  // several changes in a row, each with a tablet connected
  for (let n = 0, last = null; n < 12; n++) {
    const m = await start({ width: 1024 + 16 * n });
    if (m.status !== 200) throw new Error(`FAILED: size change ${n + 1}: ${m.error}`);
    if (last) last.quiet();
    last = new Tablet(m.port, m.token); last.beat();
    await last.until(() => last.raw > 0, 20000, `an answer after size change ${n + 1}`);
    if (n === 11) { last.quiet(); ok(true, '12 size changes in a row'); }
  }
  await http('POST', { op: 'stop' }); await sleep(2000);

  // the port is taken by something else, first for a moment and then for good
  const hold = () => new Promise((yes, no) => { const s = net.createServer(); s.on('error', no); s.listen(8789, '0.0.0.0', () => yes(s)); });
  let other = await hold(); setTimeout(() => other.close(), 1000);
  const l = await start();
  ok(l.status === 200, `it waits for a port that is busy for a moment: ${l.error || 'started'}`);
  await http('POST', { op: 'stop' }); await sleep(500);
  other = await hold();
  const q0 = Date.now(), q = await start(), waited = Date.now() - q0;
  ok(q.status === 400 && /^Another program on the PC is using port 8789/.test(q.error) && waited < 3000, `a port that stays busy is explained after ${waited} ms: "${q.error}"`);
  ok((await http('GET')).running === false, 'and no display is running');
  await new Promise(r => other.close(r));

  // stop
  const e = await start(); const t4 = new Tablet(e.port, e.token); t4.beat();
  await t4.until(() => t4.frames().length >= 1, 20000, 'a frame before stopping');
  await http('POST', { op: 'stop' });
  await t4.until(() => t4.closed, 4000, 'stop'); t4.quiet();
  ok(!!t4.bye() && (await http('GET')).running === false, `stop ends it: "${t4.bye()}"`);
  console.log('All Extra Display checks passed');
  process.exit(0);
} catch (err) {
  console.error(err.message);
  process.exit(1);
}
