// The whole PC side of Extra Display with the real driver, on a throwaway PC:
// the monitor comes and goes, and the real one is left alone.
//   node dev/display-driver-check.mjs <pin> <server's process id>
import { spawnSync } from 'node:child_process';
import { writeFileSync, readFileSync, mkdtempSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { Tablet, api, ok, sleep } from './display-tablet.mjs';

const [pin, serverPid] = process.argv.slice(2);
const { http, start } = api(pin);
const ps = (...a) => spawnSync('powershell', ['-NoProfile', '-ExecutionPolicy', 'Bypass', ...a], { encoding: 'utf8' });
const screens = () => {
  const r = ps('-File', 'dev/screens.ps1');
  if (r.status) throw new Error(`FAILED: reading the monitors: ${r.stderr}`);
  const all = r.stdout.split(/\r?\n/).filter(Boolean);
  return { all, real: all.filter(l => !l.endsWith('virtual')).join('\n'), ours: all.filter(l => l.endsWith('virtual')) };
};
const gone = async (what, real) => {
  const t0 = Date.now();
  while (screens().ours.length) { if (Date.now() - t0 > 20000) throw new Error(`FAILED: the monitor is still there after ${what}`); await sleep(250); }
  console.log(`   gone within ${((Date.now() - t0) / 1000).toFixed(1)} s`);
  await sleep(2500);
  ok(screens().real === real, `${what} removes the monitor, and the real one is as it was`);
};
const dir = mkdtempSync(join(tmpdir(), 'gd-'));
// what the tablet shows now, in grey, 1280x800
const picture = t => {
  const f = t.frames(), from = f.findLastIndex(m => m.type === 2);
  const a = join(dir, 'a.h264'), b = join(dir, 'a.gray');
  writeFileSync(a, Buffer.concat(f.slice(from).map(m => m.body.subarray(8))));
  const r = spawnSync('tools\\ffmpeg\\ffmpeg.exe', ['-v', 'error', '-y', '-i', a, '-fps_mode', 'passthrough', '-f', 'rawvideo', '-pix_fmt', 'gray', b], { encoding: 'utf8' });
  if (r.status) throw new Error(`FAILED: decoding: ${r.stderr}`);
  return readFileSync(b).subarray(-1280 * 800);
};
// how many pixels differ clearly in the 32x32 right and below of x, y (where an arrow is)
const changed = (p, q, x, y) => {
  let n = 0;
  for (let j = y; j < y + 32; j++) for (let i = x; i < x + 32; i++) if (Math.abs(p[j * 1280 + i] - q[j * 1280 + i]) > 40) n++;
  return n;
};
const size = { width: 1280, height: 800, fps: 30 };
const open = async () => {
  const t0 = Date.now(), a = await start(size);
  if (a.status !== 200) throw new Error(`FAILED: start: ${JSON.stringify(a)}`);
  console.log(`   start answered in ${Date.now() - t0} ms`);
  const t = new Tablet(a.port, a.token); t.beat();
  await t.until(() => t.closed || t.frames().length >= 10, 60000, 'frames from the virtual monitor');
  if (t.closed) throw new Error(`FAILED: the PC said: ${t.bye()}`);
  console.log(`   10 frames ${((Date.now() - t0) / 1000).toFixed(1)} s after asking`);
  return t;
};

try {
  const before = screens();
  console.log(`before:\n   ${before.all.join('\n   ')}`);
  ok(before.ours.length === 0, 'no virtual monitor to begin with');
  const st = await http('GET');
  ok(st.supported && st.driver, `GET /display: ${JSON.stringify(st)}`);

  let t = await open();
  ok(t.busy > 0, `the tablet hears from the PC while Windows adds the monitor (${t.busy} times)`);
  const now = screens();
  console.log(`while it runs:\n   ${now.all.join('\n   ')}`);
  ok(now.ours.length === 1 && now.ours[0].includes(' 1280x800@'), 'the monitor is there, with the tablet\'s size');
  ok(now.real === before.real, 'the real monitor is unchanged');
  const cfg = JSON.parse(t.messages.find(m => m.type === 1).body);
  ok(cfg.width === 1280 && cfg.height === 800, 'the stream has that size too');

  // the pointer can go there and back
  const [, vx, vy] = now.ours[0].match(/ at (-?\d+),(-?\d+) /).map(Number);
  const cursor = () => ps('-Command', 'Add-Type -AssemblyName System.Windows.Forms; $p=[Windows.Forms.Cursor]::Position; "$($p.X) $($p.Y)"').stdout.trim().split(' ').map(Number);
  t.send({ t: 'pointer', x: 0.5, y: 0.5, buttons: 0 }); await sleep(300);
  let c = cursor();
  ok(Math.abs(c[0] - vx - 640) <= 1 && Math.abs(c[1] - vy - 400) <= 1, `the pointer is in its middle (${c})`);
  // Which capture this is matters: Desktop Duplication, as on a real graphics
  // card, reports the pointer apart from the picture. GDI capture doesn't.
  const how = ps('-Command', `(Get-CimInstance Win32_Process -Filter "Name='ffmpeg.exe'").CommandLine`).stdout;
  console.log(`   captured with ${how.includes('ddagrab') ? 'Desktop Duplication' : how.includes('gdigrab') ? 'GDI' : `? ${how}`}, ${how.includes('nvenc') ? 'NVENC' : 'x264'}`);
  await sleep(700);
  const n0 = t.frames().length; await sleep(4000);
  const fps = (t.frames().length - n0) / 4;
  ok(fps > 15, `a still screen keeps sending pictures, so their gaps say something about the network (${fps} a second)`);
  const here = picture(t);
  t.send({ t: 'pointer', x: 0.25, y: 0.25, buttons: 0 }); await sleep(1000);
  const away = picture(t);
  const there = changed(here, away, 640, 400), still = changed(here, away, 900, 600);
  ok(there > 30 && still === 0, `the pointer is in the picture (${there} pixels change where it was, ${still} elsewhere)`);
  t.send({ t: 'pointer', x: 0.5, y: 0.5, buttons: 0 }); await sleep(300);
  for (let i = 0; i < 40; i++) { t.send({ t: 'move', dx: -0.02, dy: -0.002, buttons: 0 }); await sleep(10); }
  await sleep(300); c = cursor();
  ok(c[0] < vx, `relative moves cross onto the real monitor (${c})`);

  t.quiet(); await http('POST', { op: 'stop' });
  await gone('stop', before.real);
  ok(t.bye() === 'The display was closed.', `the tablet was told: "${t.bye()}"`);

  t = await open();
  ps('-Command', 'Stop-Process -Name GlassDeckDisplay -Force');
  await gone('killing the helper', before.real);
  await t.until(() => t.closed, 5000, 'telling the tablet'); t.quiet();
  ok(!!t.bye() && !(await http('GET')).running, `the tablet was told: "${t.bye()}"`);

  t = await open();
  t.quiet(); t.s.destroy();
  await sleep(5000);
  ok(screens().ours.length === 1, 'a dropped connection keeps the monitor for a while');
  await gone('the tablet staying away', before.real);

  t = await open();
  ps('-Command', `Stop-Process -Id ${serverPid} -Force`);
  await gone('killing the server', before.real); t.quiet();
  ok(ps('-Command', '@(Get-Process GlassDeckDisplay -ErrorAction SilentlyContinue).Count').stdout.trim() === '0', 'the helper went with it');
  console.log('All virtual monitor checks passed');
  process.exit(0);
} catch (err) {
  console.error(err.message);
  try { console.error(screens().all.join('\n')); } catch { /* already reported */ }
  process.exit(1);
}
