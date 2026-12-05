// Displays › Monitors in a real browser: presses that straddle a redraw.
// Each case was a bug found on 2026-12-05 (after #131):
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
const calls = (p) => p.evaluate(() => GD_MOCK.calls.filter((c) => c[0] === 'gd_call' && /^apps\.(arrange_window|move_window|window_action|launch)$/.test(c[1].method)).map((c) => [c[1].method, c[1].params]));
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
