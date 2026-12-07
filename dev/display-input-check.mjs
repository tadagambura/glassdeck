// Sends input as the tablet does and checks what a real window on the PC gets.
//   node dev/display-input-check.mjs <pin> <log of dev/input-window.ps1>
import { readFileSync, existsSync } from 'node:fs';
import { Tablet, api, ok, sleep, until } from './display-tablet.mjs';

const [pin, file] = process.argv.slice(2);
const { http, start } = api(pin);
const all = () => (existsSync(file) ? readFileSync(file, 'utf8').split(/\r?\n/).filter(Boolean) : []);
let mark = 0;
const fresh = () => all().slice(mark);
const next = () => { mark = all().length; };
const wait = (f, what) => until(() => f(fresh()), 4000, what);
const near = (line, x, y) => { const [a, b] = line.split(' ').slice(-2).map(Number); return Math.abs(a - x) <= 1 && Math.abs(b - y) <= 1; };

try {
  await until(() => all().some(l => l.startsWith('ready')), 30000, 'the test window');
  const a = await start();
  ok(a.relative_pointer === true, 'start offers relative_pointer');
  const W = a.width, H = a.height;
  let t = new Tablet(a.port, a.token); t.beat();
  await t.until(() => t.frames().length > 0, 20000, 'a frame');
  const px = (x, y) => [Math.round(x * (W - 1)), Math.round(y * (H - 1))];

  for (const [x, y] of [[0.25, 0.25], [0.5, 0.75], [0, 0], [1, 1], [0.3, 0.4]]) {
    next(); t.send({ t: 'pointer', x, y, buttons: 0 });
    await wait(l => l.some(s => s.startsWith('cursor') && near(s, ...px(x, y))), `pointer at ${x}, ${y}`);
  }
  ok(true, 'pointer lands within a pixel, corners included');

  next(); t.send({ t: 'pointer', x: 0.3, y: 0.4, buttons: 1 }); t.send({ t: 'pointer', x: 0.3, y: 0.4, buttons: 0 });
  await wait(l => l.includes('left down') && l.includes('left up'), 'a left click');
  next(); t.send({ t: 'pointer', x: 0.3, y: 0.4, buttons: 2 }); t.send({ t: 'pointer', x: 0.3, y: 0.4, buttons: 0 });
  await wait(l => l.includes('right down') && l.includes('right up'), 'a right click');
  ok(true, 'left and right click');

  next(); for (let i = 0; i < 10; i++) t.send({ t: 'move', dx: 0.0101, dy: -0.0052, buttons: 0 });
  const [sx, sy] = px(0.3, 0.4);
  await wait(l => l.some(s => s.startsWith('cursor') && near(s, sx + 0.101 * W, sy - 0.052 * H)), 'relative moves');
  ok(true, 'ten small relative moves add up');

  next(); t.send({ t: 'wheel', dx: 0, dy: 100 }); t.send({ t: 'wheel', dx: 100, dy: 0 });
  await wait(l => l.includes('wheel -120') && l.includes('hwheel 120'), 'the wheel');
  ok(true, 'scrolling down and right');

  // evdev A, left arrow, right Ctrl -> scan codes; 256 marks an extended key
  for (const [code, scan] of [[30, 30], [105, 256 + 0x4b], [97, 256 + 0x1d]]) {
    next(); t.send({ t: 'key', code, down: true }); t.send({ t: 'key', code, down: false });
    await wait(l => l.includes(`key down ${scan}`) && l.includes(`key up ${scan}`), `key ${code}`);
  }
  ok(true, 'keys arrive with the right scan codes');

  // two fingers, one resting for 2 s while nothing else is sent
  next(); t.send({ t: 'touch', id: 0, phase: 'down', x: 0.5, y: 0.5 });
  t.send({ t: 'touch', id: 1, phase: 'down', x: 0.25, y: 0.5 });
  await wait(l => l.filter(s => s.startsWith('touch down')).length === 2, 'two fingers');
  ok(fresh().some(s => s.startsWith('touch down') && near(s, ...px(0.5, 0.5))), 'real touch, in the right place');
  await sleep(2000);
  ok(!fresh().some(s => /^touch (up|lost)/.test(s)), 'a resting finger stays down');
  t.send({ t: 'touch', id: 0, phase: 'move', x: 0.6, y: 0.5 });
  await wait(l => l.some(s => s.startsWith('touch move') && near(s, ...px(0.6, 0.5))), 'a moving finger');
  t.send({ t: 'touch', id: 0, phase: 'up', x: 0.6, y: 0.5 }); t.send({ t: 'touch', id: 1, phase: 'up', x: 0.25, y: 0.5 });
  await wait(l => l.filter(s => s.startsWith('touch up')).length === 2, 'both fingers up');
  ok(true, 'fingers move and lift');

  // the tablet vanishes in the middle of everything
  const hold = async () => {
    next(); t.send({ t: 'pointer', x: 0.4, y: 0.4, buttons: 1 }); t.send({ t: 'key', code: 42, down: true });
    await wait(l => l.includes('left down') && l.includes('key down 42'), 'holding a button and Shift');
  };
  await hold(); t.quiet(); t.s.destroy();
  await wait(l => l.includes('left up') && l.includes('key up 42'), 'letting go after the connection dropped');
  ok(true, 'a dropped connection lets go of the button and the key');

  const b = await start(); t = new Tablet(b.port, b.token);
  await t.until(() => t.frames().length > 0, 20000, 'a frame');
  await hold(); const s0 = Date.now();
  await until(() => fresh().includes('left up') && fresh().includes('key up 42'), 9000, 'letting go of a silent tablet\'s input');
  const took = (Date.now() - s0) / 1000;
  ok(took > 3.5 && took < 7.5 && !t.closed, `a silent tablet's input is let go after ${took.toFixed(1)} s`);

  await http('POST', { op: 'stop' });
  console.log('All Extra Display input checks passed');
  process.exit(0);
} catch (err) {
  console.error(err.message);
  process.exit(1);
}
