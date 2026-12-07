// The Lighting card's header setup on the tablet, in a real browser at the
// MatePad's size. Run with dev/e2e/run.sh, or like dev/monitors-pointer.e2e.mjs.
// SHOTS=folder also saves screenshots.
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

/** The tablet's Home page against a mock PC whose headers are `lights`. */
async function tablet(t, lights) {
  const port = await freePort();
  const server = spawn(process.execPath, ['dev/mock-server.mjs'], { cwd: ROOT, env: { ...process.env, PORT: String(port), LIGHTS: lights }, stdio: 'ignore' });
  t.after(() => server.kill());
  for (let i = 0; i < 50; i++) { try { await fetch(`http://localhost:${port}/ui/`); break; } catch (e) { await new Promise((r) => setTimeout(r, 100)); } }
  const p = await browser.newPage({ viewport: { width: 1024, height: 640 } });
  const errors = [], sent = [];
  p.on('pageerror', (e) => errors.push(e.message));
  p.on('request', (r) => { if (r.method() === 'POST' && r.url().endsWith('/lights')) sent.push(r.postDataJSON()); });
  await p.addInitScript((port) => {
    localStorage.setItem('gd.host', JSON.stringify(`localhost:${port}`));
    localStorage.setItem('gd.pin', JSON.stringify('123456'));
  }, port);
  await p.goto(`http://localhost:${port}/ui/`);
  await p.waitForSelector('.wheel');
  await p.waitForTimeout(1500);
  return { p, errors, sent };
}
const shot = async (p, name) => { if (name.startsWith('card')) await p.locator('.wheel').scrollIntoViewIfNeeded(); if (process.env.SHOTS) await p.screenshot({ path: path.join(process.env.SHOTS, `${name}.png`) }); };
const card = (p) => p.locator('[data-headers]');

test('dark headers: the card says so, and both can be set up', { skip }, async (t) => {
  const { p, errors, sent } = await tablet(t, 'dark');
  assert.match(await card(p).textContent(), /Set up/);
  await shot(p, 'card-dark');
  await card(p).click();
  await p.waitForSelector('[data-save]');
  assert.match(await p.textContent('.lh-state'), /0 LEDs.*stays dark/);
  await shot(p, 'sheet-dark');

  await p.click('[data-find]');
  await p.click('[data-d="10"]'); await p.click('[data-d="10"]'); await p.click('[data-d="1"]');
  await p.waitForTimeout(400);
  await shot(p, 'sheet-finding');
  const finds = sent.filter((b) => b.op === 'find');
  assert.equal(finds[0].at, 1); assert.equal(finds.at(-1).at, 22);
  await p.fill('#lhName', 'Case fans');
  await p.click('[data-save]');
  await p.waitForFunction(() => /D_LED2/.test(document.querySelector('.ctabs .on').textContent));
  assert.deepEqual(sent.at(-1), { op: 'set', device: 'B550M GAMING X WIFI6', zone: 'D_LED1', name: 'Case fans', leds: 22 });

  await p.click('[data-empty]');
  await p.waitForFunction(() => !document.querySelector('[data-empty]'));
  await p.click('#sheet [data-close]');
  await p.waitForFunction(() => /Headers/.test(document.querySelector('[data-headers]').textContent), null, { timeout: 15000 });
  assert.equal(sent.filter((b) => b.op === 'cancel').length, 0, 'saving ends the marker by itself');
  assert.deepEqual(errors, []);
  await p.close();
});

test('closing the sheet while counting puts the header back', { skip }, async (t) => {
  const { p, errors, sent } = await tablet(t, 'dark');
  await card(p).click();
  await p.click('[data-find]');
  await p.waitForTimeout(200);
  await p.click('#sheet [data-close]');
  await p.waitForTimeout(300);
  assert.equal(sent.at(-1).op, 'cancel');
  assert.deepEqual(errors, []);
  await p.close();
});

test('sizes typed into OpenRGB are kept and questioned, not replaced', { skip }, async (t) => {
  const { p, errors, sent } = await tablet(t, 'unchecked');
  assert.match(await card(p).textContent(), /Headers/);
  await shot(p, 'card-unchecked');
  await card(p).click();
  await p.waitForSelector('[data-save]');
  assert.match(await p.textContent('.lh-state'), /Set to 2 .*number of fans/);
  assert.equal(await p.inputValue('[data-n]'), '2');
  await shot(p, 'sheet-unchecked');
  assert.equal(await p.locator('[data-empty]').count(), 0);
  await p.click('#sheet [data-close]');
  assert.deepEqual(sent, []);
  assert.deepEqual(errors, []);
  await p.close();
});

test('an older PC server: the Lighting card looks as it did', { skip }, async (t) => {
  const { p, errors } = await tablet(t, 'old');
  assert.equal(await card(p).isVisible(), false);
  await shot(p, 'card-old');
  assert.deepEqual(errors, []);
  await p.close();
});
