// The way into Extra Display on Tao's Displays page, at the MatePad's size,
// with a stand-in for the Android app. Run with dev/e2e/run.sh.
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

let browser;
test.before(async () => {
  if (skip) return;
  const { chromium } = await import(pathToFileURL(path.join(PW, 'index.mjs')).href);
  browser = await chromium.launch({ executablePath: process.env.CHROME || '/usr/bin/google-chrome', headless: true });
});
test.after(async () => { if (browser) await browser.close(); });

/** The Displays page of a tablet paired with a pretend PC. */
async function displays(t, env = {}, native = true) {
  const port = await freePort();
  const server = spawn(process.execPath, ['dev/mock-server.mjs'], { cwd: ROOT, env: { ...process.env, PORT: String(port), DISPLAY_PORT: '0', ...env }, stdio: 'ignore' });
  t.after(() => server.kill());
  for (let i = 0; i < 50; i++) { try { await fetch(`http://localhost:${port}/hello`); break; } catch (e) { await new Promise((r) => setTimeout(r, 100)); } }
  const ctx = await browser.newContext({ viewport: { width: 1024, height: 640 }, screen: { width: 1024, height: 640 }, deviceScaleFactor: 2.5, hasTouch: true });
  t.after(() => ctx.close());
  const p = await ctx.newPage();
  const errors = [];
  p.on('pageerror', (e) => errors.push(e.message));
  await p.addInitScript(([host, withApp]) => {
    const prefix = 'gd.';
    localStorage.setItem(prefix + 'host', JSON.stringify(host));
    localStorage.setItem(prefix + 'pin', JSON.stringify('123456'));
    window.started = [];
    window.Native = { version: () => 'android', vibrate() {}, isInstalled: () => false, localIp: () => '', setDim() {} };
    if (withApp) window.Native.extraDisplay = (...a) => window.started.push(a);
  }, [`localhost:${port}`, native]);
  await p.goto(`http://localhost:${port}/ui/index.html`);
  await p.waitForFunction(() => S.online && S.layout);
  await p.evaluate(() => goPage(pagesOf().findIndex((x) => x.kind === 'displays'), false));
  await p.waitForSelector('.displays-page .mon');
  return { p, errors, port };
}
const button = '.displays-page [data-extra]';

test('starts with the PC, the PIN and the chosen size', { skip }, async (t) => {
  const { p, errors, port } = await displays(t);
  await p.waitForSelector(button, { state: 'visible' });
  const a = await p.locator(button).boundingBox(), c = await p.locator('[data-closeall]').boundingBox();
  assert.ok(a.x + a.width < c.x && Math.abs(a.y - c.y) < 1 && a.height === c.height, 'level with Close all, not over it');
  if (process.env.SHOTS) await p.screenshot({ path: path.join(process.env.SHOTS, 'extra-page.png') });
  await p.tap(button);
  await p.waitForSelector('#sheet [data-go]');
  assert.match(await p.textContent('#sheet [data-k].on'), /Normal · 1920×1200/);
  await p.waitForTimeout(400);
  if (process.env.SHOTS) await p.screenshot({ path: path.join(process.env.SHOTS, 'extra-sheet.png') });
  await p.tap('#sheet [data-k="0.5"]');
  await p.tap('#sheet [data-go]');
  assert.deepEqual(await p.evaluate(() => window.started), [[`http://localhost:${port}`, '123456', 'GAMING-PC', 0.5]]);
  assert.equal(await p.isHidden('#sheet'), true);
  await p.tap(button);
  assert.match(await p.textContent('#sheet [data-k].on'), /Bigger text/, 'the size is remembered');
  assert.deepEqual(errors, []);
});

test('a PC that cannot do it yet says why, and nothing starts', { skip }, async (t) => {
  const { p, errors } = await displays(t, { DISPLAY_REASON: 'Run install.cmd on the PC again to add the display driver.' });
  await p.waitForSelector(button, { state: 'visible' });
  await p.tap(button);
  assert.match(await p.textContent('#sheet'), /install\.cmd/);
  assert.equal(await p.locator('#sheet [data-go]').count(), 0);
  assert.deepEqual(errors, []);
});

test('hidden with an older PC, and in an app or browser that cannot show it', { skip }, async (t) => {
  const old = await displays(t, { DISPLAY_OLD: '1' });
  await old.p.waitForTimeout(2500);
  assert.equal(await old.p.isHidden(button), true);
  assert.deepEqual(old.errors, []);
  const plain = await displays(t, {}, false);
  await plain.p.waitForTimeout(500);
  assert.equal(await plain.p.locator(button).count(), 0);
  assert.deepEqual(plain.errors, []);
});
