// The whole PC side of Extra Display with the real driver, on a throwaway PC:
// the monitor comes and goes, and the real one is left alone.
//   node dev/display-driver-check.mjs <pin> <server's process id>
import { spawnSync } from 'node:child_process';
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
