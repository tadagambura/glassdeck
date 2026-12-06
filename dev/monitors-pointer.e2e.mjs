// Displays › Monitors in a real browser: presses that straddle a redraw, and
// windows dropped on Minimise and Close (bottom left).
// Each redraw case was a bug found on 2026-12-05 (after #131):
//   1. a redraw that waited for a window press ran inside release() and took
//      the window away, so the tap or drop was lost
//   2. dragging an app chip across the 4 s window poll lost the launch and
//      left its ghost on the screen
//   3. a press just after the window menu closed through the scrim was
//      ignored (a 300 ms poll still held the page)
// Needs playwright-core and Chrome:
//   PLAYWRIGHT_CORE=/path/to/node_modules/playwright-core CHROME=/usr/bin/google-chrome \
//     node --test dev/monitors-pointer.e2e.mjs
// Runs its own mock agent (dev/mock-server.mjs) on a free port.
import test from 'node:test';
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { createServer } from 'node:net';
import { fileURLToPath, pathToFileURL } from 'node:url';
import path from 'node:path';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const PW = process.env.PLAYWRIGHT_CORE;
const skip = PW ? false : 'set PLAYWRIGHT_CORE to a playwright-core folder';

const freePort = () => new Promise((ok) => { const s = createServer().listen(0, () => { const p = s.address().port; s.close(() => ok(p)); }); });

let server, browser, port;
test.before(async () => {
  if (skip) return;
  port = await freePort();
  server = spawn(process.execPath, ['dev/mock-server.mjs'], { cwd: ROOT, env: { ...process.env, PORT: String(port) }, stdio: 'ignore' });
  const { chromium } = await import(pathToFileURL(path.join(PW, 'index.mjs')).href);
  browser = await chromium.launch({ executablePath: process.env.CHROME || '/usr/bin/google-chrome', headless: true });
  for (let i = 0; i < 50; i++) { try { await fetch(`http://localhost:${port}/ui/`); break; } catch (e) { await new Promise((r) => setTimeout(r, 100)); } }
});
test.after(async () => { if (browser) await browser.close(); if (server) server.kill(); });

/** The Monitors page on the MatePad's viewport, with the mock's windows. */
async function page() {
  const p = await browser.newPage({ viewport: { width: 1024, height: 640 } });
  const errors = [];
  p.on('pageerror', (e) => errors.push(e.message));
  await p.goto(`http://localhost:${port}/ui/?mock=deck`);
  await p.waitForFunction(() => typeof deckGo === 'function' && window.GD_MOCK);
  await p.waitForTimeout(800);
  await p.evaluate(() => deckGo('monitors'));
  await p.waitForSelector('.mon-win[data-w="12"]');
  await p.waitForTimeout(500);
  return { p, errors };
}
const calls = (p) => p.evaluate(() => GD_MOCK.calls.filter((c) => c[0] === 'gd_call' && /^apps\.(arrange_window|move_window|window_action|close_window|launch)$/.test(c[1].method)).map((c) => [c[1].method, c[1].params]));
const clear = (p) => p.evaluate(() => { GD_MOCK.calls.length = 0; });
const bar = (p, id) => p.locator(`.mon-win[data-w="${id}"] .mon-win-bar`).first().boundingBox();
const boxMid = (p, i) => p.evaluate((i) => { const r = document.querySelector(`.mon-box[data-b="${i}"]`).getBoundingClientRect(); return [r.x + r.width / 2, r.y + r.height / 2]; }, i);
const slowFocus = (p) => p.evaluate(() => GD_MOCK.on('apps.window_action', () => new Promise((r) => setTimeout(() => r({}), 900))));
const POLL = 4300; // past the page's 4 s window poll

async function tapAt(p, b, holdMs = 80) {
  await p.mouse.move(b.x + 20, b.y + 10); await p.mouse.down(); await p.waitForTimeout(holdMs); await p.mouse.up();
}
async function dragTo(p, from, i, holdMs) {
  const [x, y] = await boxMid(p, i);
  await p.mouse.move(from.x + 20, from.y + 10); await p.mouse.down();
  await p.mouse.move(x, y, { steps: 12 });
  await p.waitForTimeout(holdMs);
  await p.mouse.up();
}

test('a window tap that straddles another window\'s slow reply still focuses', { skip }, async () => {
  const { p, errors } = await page();
  await slowFocus(p);
  await clear(p);
  await tapAt(p, await bar(p, 11));
  await p.waitForTimeout(650);
  await tapAt(p, await bar(p, 12), 400); // the 900 ms reply lands during this press
  await p.waitForTimeout(1500);
  assert.deepEqual((await calls(p)).map((c) => c[1].id), [11, 12]);
  assert.deepEqual(errors, []);
  await p.close();
});

test('a window drop across the 4 s poll still moves the window', { skip }, async () => {
  const { p, errors } = await page();
  await clear(p);
  await dragTo(p, await bar(p, 12), 1, POLL);
  await p.waitForTimeout(800);
  const c = await calls(p);
  assert.equal(c.length, 1, JSON.stringify(c));
  assert.equal(c[0][1].id, 12);
  assert.equal(await p.locator('.mon-ghostwin, .mon-win.pressed, .mon-win.drag').count(), 0);
  assert.deepEqual(errors, []);
  await p.close();
});

test('an app dragged onto a screen across the 4 s poll opens there and leaves no ghost', { skip }, async () => {
  const { p, errors } = await page();
  const chip = p.locator('.mon-app', { hasText: 'Calculator' }).first();
  await chip.scrollIntoViewIfNeeded();
  await clear(p);
  await dragTo(p, await chip.boundingBox(), 1, POLL);
  await p.waitForTimeout(800);
  const c = await calls(p);
  assert.deepEqual(c.map((x) => x[0]), ['apps.launch'], JSON.stringify(c));
  assert.equal(await p.locator('.mon-ghost').count(), 0, 'the ghost is gone');
  assert.deepEqual(errors, []);
  await p.close();
});

test('losing pointer capture mid-drag cancels cleanly and the next tap works', { skip }, async () => {
  const { p, errors } = await page();
  for (const sel of ['.mon-win[data-w="12"] .mon-win-bar', '.mon-app']) {
    const el = p.locator(sel).first();
    await el.scrollIntoViewIfNeeded();
    const b = await el.boundingBox();
    const [x, y] = await boxMid(p, 1);
    await clear(p);
    await p.mouse.move(b.x + 20, b.y + 10); await p.mouse.down();
    await p.mouse.move(x, y, { steps: 6 });
    await p.evaluate(() => { const t = document.querySelector('.mon-win.drag') || document.querySelector('.mon-app'); t.dispatchEvent(new PointerEvent('lostpointercapture', { pointerId: 1 })); });
    await p.mouse.up();
    await p.waitForTimeout(400);
    assert.deepEqual(await calls(p), [], `${sel}: nothing happens`);
    assert.equal(await p.locator('.mon-ghost, .mon-ghostwin, .mon-win.pressed, .mon-win.drag').count(), 0, `${sel}: nothing left over`);
  }
  await tapAt(p, await bar(p, 12));
  await p.waitForTimeout(600);
  assert.deepEqual((await calls(p)).map((c) => c[1].id), [12]);
  assert.deepEqual(errors, []);
  await p.close();
});

test('a tap right after the window menu closes through the scrim works', { skip }, async () => {
  const { p, errors } = await page();
  const b = await bar(p, 12);
  await p.mouse.move(b.x + 20, b.y + 10); await p.mouse.down(); await p.waitForTimeout(700); await p.mouse.up();
  assert.equal(await p.evaluate(() => !document.getElementById('scrim').hidden), true, 'the menu opened');
  await p.mouse.click(5, 630); // the scrim, outside the menu
  await p.waitForTimeout(30);
  await clear(p);
  await tapAt(p, await bar(p, 12));
  await p.waitForTimeout(800);
  assert.deepEqual((await calls(p)).map((c) => c[1].id), [12]);
  assert.deepEqual(errors, []);
  await p.close();
});

test('a screen label dragged across the 4 s poll still moves the screen', { skip }, async () => {
  const { p, errors } = await page();
  const boxes = () => p.evaluate(() => [...document.querySelectorAll('.mon-box')].map((b) => `${b.style.left},${b.style.top}`).join(' '));
  const before = await boxes();
  const l = await p.locator('.mon-label').nth(1).boundingBox();
  await p.mouse.move(l.x + l.width / 2, l.y + l.height / 2); await p.mouse.down();
  await p.mouse.move(l.x + l.width / 2, l.y + l.height / 2 + 60, { steps: 8 });
  await p.waitForTimeout(POLL);
  await p.mouse.up();
  await p.waitForTimeout(400);
  assert.notEqual(await boxes(), before, 'the layout changed');
  assert.equal(await p.locator('.mon-box.drag').count(), 0);
  assert.equal(await p.locator('button', { hasText: 'Apply' }).count() > 0, true, 'Apply is offered');
  assert.deepEqual(errors, []);
  await p.close();
});

const OVER = '.mon-drop.over, .mon-drop.ready, .mon-ghostwin';
async function dragToDrop(p, from, op, holdMs = 50) {
  const d = await p.locator(`[data-drop="${op}"]`).boundingBox();
  await p.mouse.move(from.x + 20, from.y + 10); await p.mouse.down();
  await p.mouse.move(d.x + d.width / 2, d.y + d.height / 2, { steps: 12 });
  await p.waitForTimeout(holdMs);
  const lit = await p.locator('.mon-drop.over').evaluateAll((els) => els.map((e) => e.dataset.drop));
  await p.mouse.up();
  return lit;
}

test('Minimise and Close sit bottom left, on screen, outside the monitors', { skip }, async () => {
  for (const viewport of [{ width: 1024, height: 640 }, { width: 1280, height: 720 }]) {
    const { p } = await page();
    await p.setViewportSize(viewport);
    await p.evaluate(() => { deckGo('home'); deckGo('monitors'); });
    await p.waitForSelector('[data-drop="close"]');
    await p.waitForTimeout(500);
    const [m, c, t] = await Promise.all(['[data-drop="minimize"]', '[data-drop="close"]', '[data-tray]'].map((s) => p.locator(s).boundingBox()));
    const stage = await p.locator('[data-stage]').boundingBox();
    assert.ok(m.x < c.x && c.x + c.width <= t.x, 'Minimise, Close, then the tray');
    assert.ok(Math.abs(m.x - stage.x) <= 2, 'at the left edge');
    for (const b of [m, c]) {
      assert.ok(b.height >= 48 && b.width >= 48, 'big enough for a finger');
      assert.ok(b.y >= stage.y + stage.height, 'below the monitors');
      assert.ok(b.y + b.height <= viewport.height, `on screen at ${viewport.width}x${viewport.height}`);
    }
    await p.close();
  }
});

for (const [op, want] of [['minimize', ['apps.window_action', { id: 12, action: 'minimize' }]], ['close', ['apps.close_window', { id: 12 }]]]) {
  for (const holdMs of [50, POLL]) {
    test(`a window dropped on ${op}${holdMs === POLL ? ' across the 4 s poll' : ''} does just that`, { skip }, async () => {
      const { p, errors } = await page();
      await clear(p);
      assert.deepEqual(await dragToDrop(p, await bar(p, 12), op, holdMs), [op]);
      await p.waitForTimeout(800);
      assert.deepEqual(await calls(p), [want]);
      assert.equal(await p.locator('.mon-win[data-w="12"]').count(), 0, 'off its monitor');
      assert.equal(await p.locator('.mon-chip[data-w="12"]').count(), op === 'minimize' ? 1 : 0);
      assert.equal(await p.locator(OVER).count(), 0, 'nothing left over');
      assert.deepEqual(errors, []);
      await p.close();
    });
  }
}

test('a minimised window can be dropped on Close, and Minimise ignores it', { skip }, async () => {
  const { p, errors } = await page();
  await dragToDrop(p, await bar(p, 12), 'minimize');
  await p.waitForSelector('.mon-chip[data-w="12"]');
  await p.waitForTimeout(1800); // past the reloads after an action
  await clear(p);
  const chip = p.locator('.mon-chip[data-w="12"]');
  assert.deepEqual(await dragToDrop(p, await chip.boundingBox(), 'minimize'), []);
  await p.waitForTimeout(400);
  assert.deepEqual(await calls(p), []);
  assert.deepEqual(await dragToDrop(p, await chip.boundingBox(), 'close'), ['close']);
  await p.waitForTimeout(800);
  assert.deepEqual(await calls(p), [['apps.close_window', { id: 12 }]]);
  assert.equal(await chip.count(), 0);
  assert.deepEqual(errors, []);
  await p.close();
});

test('passing over Close on the way to a monitor, or losing the pointer on it, closes nothing', { skip }, async () => {
  const { p, errors } = await page();
  const d = await p.locator('[data-drop="close"]').boundingBox();
  const start = async () => {
    const b = await bar(p, 12);
    await clear(p);
    await p.mouse.move(b.x + 20, b.y + 10); await p.mouse.down();
    await p.mouse.move(d.x + d.width / 2, d.y + d.height / 2, { steps: 8 });
    assert.equal(await p.locator('.mon-drop.over').count(), 1);
  };
  await start();
  await p.evaluate(() => document.querySelector('.mon-win.drag').dispatchEvent(new PointerEvent('lostpointercapture', { pointerId: 1 })));
  await p.mouse.up();
  await p.waitForTimeout(400);
  assert.deepEqual(await calls(p), []);
  assert.equal(await p.locator(OVER).count(), 0);
  await start();
  const [x, y] = await boxMid(p, 1);
  await p.mouse.move(x, y, { steps: 8 });
  assert.equal(await p.locator('.mon-drop.over').count(), 0);
  await p.mouse.up();
  await p.waitForTimeout(800);
  assert.deepEqual((await calls(p)).map((c) => c[0]), ['apps.arrange_window']);
  assert.deepEqual(errors, []);
  await p.close();
});

test('a PC that can\'t minimise or close windows gets no targets', { skip }, async () => {
  const p = await browser.newPage({ viewport: { width: 1024, height: 640 } });
  await p.goto(`http://localhost:${port}/ui/?mock=deck&oldpc=1`);
  await p.waitForFunction(() => typeof deckGo === 'function' && window.GD_MOCK);
  await p.waitForTimeout(800);
  await p.evaluate(() => deckGo('monitors'));
  await p.waitForSelector('[data-tray]');
  assert.equal(await p.locator('[data-drop]').count(), 0);
  await p.close();
});
