// Displays › Monitors › Apply in a real browser: the deck only says a layout
// is kept or back once the PC says so.
// Run with dev/e2e/run.sh, or like dev/monitors-pointer.e2e.mjs.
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

/** The Monitors page with the second screen dragged down, ready to Apply.
    `trial`: seconds until the mock PC goes back. */
async function changed(trial) {
  const p = await browser.newPage({ viewport: { width: 1280, height: 720 } });
  const errors = [];
  p.on('pageerror', (e) => errors.push(e.message));
  await p.goto(`http://localhost:${port}/ui/?mock=deck&trial=${trial}`);
  await p.waitForFunction(() => typeof deckGo === 'function' && window.GD_MOCK);
  await p.waitForTimeout(800);
  await p.evaluate(() => deckGo('monitors'));
  await p.waitForSelector('.mon-win[data-w="12"]');
  await p.waitForTimeout(300);
  const y = await second(p);
  const l = await p.locator('.mon-label').nth(1).boundingBox();
  await p.mouse.move(l.x + l.width - 20, l.y + 15); await p.mouse.down();
  await p.mouse.move(l.x + l.width - 20, l.y + 75, { steps: 8 }); await p.mouse.up();
  await p.waitForSelector('[data-apply]');
  return { p, errors, y };
}
/** Where the PC has the second screen. */
const second = (p) => p.evaluate(async () => (await deckCall('display.monitors')).logical.find((l) => l.monitors[0].connector === 'HDMI-1').y);
const apply = async (p) => { await p.click('[data-apply]'); await p.waitForSelector('[data-keep]'); };
/** Makes the mock's `method` fail `times` times, as the PC (rpc) or the network. */
const fail = (p, method, message, { kind = 'rpc', code = -32010, times = 1e9, after = false } = {}) => p.evaluate(([method, message, kind, code, times, after]) => {
  const real = GD_MOCK.method(method);
  GD_MOCK.on(method, (a) => {
    if (times-- <= 0) return real(a);
    if (after) real(a);
    throw Object.assign(new Error(message), { kind, code });
  });
}, [method, message, kind, code, times, after]);
const ended = async ({ p, errors }) => { assert.deepEqual(errors, []); await p.close(); };

test('Keep, Undo, and going back by itself', { skip }, async () => {
  const keep = await changed(15);
  await apply(keep.p); await keep.p.click('[data-keep]');
  await keep.p.getByText('Layout kept.').waitFor();
  assert.notEqual(await second(keep.p), keep.y);
  await ended(keep);

  const undo = await changed(15);
  await apply(undo.p); await undo.p.click('[data-undo]');
  await undo.p.getByText('Layout undone.').waitFor();
  assert.equal(await second(undo.p), undo.y);
  await ended(undo);

  const alone = await changed(2);
  await apply(alone.p);
  await alone.p.getByText('back to how it was').waitFor();
  assert.equal(await second(alone.p), alone.y);
  assert.equal(await alone.p.locator('[data-apply]').count(), 0, 'the map shows the old layout again');
  await ended(alone);
});

test('GNOME refuses the way back: the deck says it didn\'t change back', { skip }, async () => {
  const c = await changed(2);
  await c.p.evaluate(() => { GD_MOCK.stuck = true; });
  await apply(c.p);
  await c.p.getByText('The layout didn\'t change back').waitFor();
  await c.p.waitForTimeout(300);
  assert.equal(await c.p.getByText('back to how it was').count(), 0);
  await c.p.click('[data-ok]');
  assert.equal(await c.p.locator('#sheet').isVisible(), false);
  await ended(c);
});

test('a refused Undo or Keep says why, and the countdown goes on', { skip }, async () => {
  const c = await changed(5);
  await apply(c.p);
  await fail(c.p, 'display.revert', 'The layout didn\'t change back. GNOME refused it.', { times: 1 });
  await fail(c.p, 'display.keep', 'GNOME refused that layout.', { times: 1 });
  await c.p.click('[data-undo]');
  await c.p.locator('[data-why]', { hasText: 'didn\'t change back' }).waitFor();
  await c.p.click('[data-keep]');
  await c.p.locator('[data-why]', { hasText: 'GNOME refused that layout' }).waitFor();
  assert.equal(await c.p.getByText('Layout kept.').count(), 0);
  await c.p.getByText('back to how it was').waitFor();
  assert.equal(await second(c.p), c.y);
  await ended(c);
});

test('Keep reached the PC but its answer got lost', { skip }, async () => {
  const c = await changed(3);
  await apply(c.p);
  await fail(c.p, 'display.keep', 'The connection broke.', { kind: 'closed', code: null, times: 1, after: true });
  await c.p.click('[data-keep]');
  await c.p.locator('[data-why]', { hasText: 'The connection broke' }).waitFor();
  await c.p.getByText('Layout kept.').waitFor();
  assert.notEqual(await second(c.p), c.y);
  await ended(c);
});

test('a PC that stops answering: the deck doesn\'t guess', { skip }, async () => {
  const c = await changed(2);
  await apply(c.p);
  await fail(c.p, 'display.monitors', 'Can\'t reach the PC.', { kind: 'connect', code: null });
  await c.p.getByText('Can\'t tell if the layout went back').waitFor({ timeout: 20000 });
  assert.equal(await c.p.getByText('back to how it was').count(), 0);
  await ended(c);
});

test('a refused Apply says why and keeps the change on the page', { skip }, async () => {
  const c = await changed(15);
  await fail(c.p, 'display.arrange', 'Close Extra Display first.');
  await c.p.click('[data-apply]');
  await c.p.getByText('Close Extra Display first.').waitFor();
  await c.p.waitForSelector('[data-apply]:not([disabled])');
  assert.equal(await c.p.locator('[data-keep]').count(), 0);
  await ended(c);
});

test('the answer to Apply gets lost: the page shows the PC going back', { skip }, async () => {
  const c = await changed(3);
  await fail(c.p, 'display.arrange', 'The connection broke.', { kind: 'closed', code: null, after: true });
  const top = () => c.p.evaluate(() => document.querySelector('.mon-box[data-b="1"]').offsetTop - document.querySelector('.mon-box[data-b="0"]').offsetTop);
  await c.p.click('[data-apply]');
  await c.p.getByText('The connection broke.').waitFor();
  await c.p.waitForTimeout(300);
  const trial = await top();
  await c.p.waitForTimeout(5000);
  assert.ok(await top() < trial, 'back up where it was');
  assert.equal(await second(c.p), c.y);
  await ended(c);
});

test('a PC that vanished doesn\'t hold the deck up', { skip }, async () => {
  const c = await changed(2);
  await apply(c.p);
  await c.p.evaluate(() => GD_MOCK.on('display.monitors', () => new Promise(() => {}))); // never answers
  const t = Date.now();
  await c.p.getByText('Can\'t tell if the layout went back').waitFor({ timeout: 20000 });
  assert.ok(Date.now() - t < 17000);
  await c.p.click('[data-ok]');
  assert.equal(await c.p.locator('#sheet').isVisible(), false);
  await ended(c);
});

test('GNOME froze during the switch: the page follows the trial, also past a failed read', { skip }, async () => {
  const c = await changed(6);
  await fail(c.p, 'display.arrange', 'The layout didn\'t change back. GNOME didn\'t answer.', { after: true });
  await c.p.evaluate(() => { const real = GD_MOCK.method('display.monitors'); let n = 0; GD_MOCK.on('display.monitors', (a) => { n += 1; if (n === 3) throw Object.assign(new Error('Busy'), { kind: 'rpc', code: -32010 }); return real(a); }); });
  await c.p.click('[data-apply]');
  await c.p.getByText('GNOME didn\'t answer.').waitFor();
  const shown = () => c.p.evaluate(() => document.querySelector('.mon-box[data-b="1"]').offsetTop - document.querySelector('.mon-box[data-b="0"]').offsetTop);
  await c.p.waitForTimeout(3500);
  const trial = await shown();
  await c.p.waitForTimeout(6000);
  assert.ok(await shown() < trial, 'back up where it was');
  await ended(c);
});
