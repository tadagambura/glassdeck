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
  await p.waitForFunction(() => document.querySelector('[data-headers]').hidden, null, { timeout: 15000 });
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
  assert.equal(await card(p).isVisible(), false);
  await shot(p, 'card-unchecked');
  await p.click('[data-effects]');
  await p.click('.lx-parts button:has-text("D_LED1")');
  await p.click('[data-count]');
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

test('effects: one for everything, then one for a single device', { skip }, async (t) => {
  const { p, errors, sent } = await tablet(t, 'unchecked');
  const on = () => p.$$eval('#sheet .chips .on', (b) => b.map((x) => x.textContent));
  const settled = () => p.waitForTimeout(900);
  await p.click('[data-effects]');
  await p.waitForSelector('[data-e]');
  assert.deepEqual(await p.$$eval('.lx-parts button', (b) => b.map((x) => x.textContent)), ['All', 'Logitech G915', 'D_LED1', 'D_LED2', 'Board', 'GeForce RTX 4070']);
  await p.click('[data-e="breathing"]'); await settled();
  assert.deepEqual(sent.at(-1), { op: 'look', all: true, effect: 'breathing', color: '64D2FF', brightness: 100, speed: 50 });
  await shot(p, 'effects-all');

  // the wheel, bottom right, then the brightness slider
  const w = await p.locator('#sheet .wheel').boundingBox();
  await p.mouse.click(w.x + w.width * 0.8, w.y + w.height * 0.7); await settled();
  assert.notEqual(sent.at(-1).color, '64D2FF');
  await p.locator('[data-k="brightness"]').focus(); await p.keyboard.press('ArrowLeft'); await settled();
  assert.equal(sent.at(-1).brightness, 95);

  await p.click('.lx-parts button:has-text("G915")');
  assert.deepEqual(await on(), ['Breathing']);
  await p.click('[data-e="rainbow"]'); await settled();
  assert.equal(sent.at(-1).device, 'Logitech G915'); assert.equal(sent.at(-1).effect, 'rainbow');
  assert.equal(await p.isDisabled('#sheet .hexin'), true, 'rainbow takes no colour');
  await p.click('.lx-parts button:has-text("Board")');
  assert.equal(await p.locator('[data-e="rainbow"]').count(), 0);
  assert.deepEqual(await on(), ['Breathing']);
  await p.click('.lx-parts button:has-text("All")');
  assert.deepEqual(await on(), [], 'different effects: none is chosen for all');

  // a moving effect on a header whose count is a guess: asks first, sends nothing
  await p.click('.lx-parts button:has-text("D_LED1")');
  const n = sent.length;
  await p.click('[data-e="wave"]');
  assert.match(await p.textContent('[data-ask]'), /Wave moves along the LEDs.*D_LED1 is set to 2/);
  await shot(p, 'effects-ask');
  assert.equal(sent.length, n);
  await p.click('[data-ask] button');
  await p.waitForSelector('[data-save]');
  await p.fill('#lhN', '60'); await p.fill('#lhName', 'Case fans');
  await p.click('[data-save]');
  // and back to the effects of that header
  await p.waitForSelector('[data-e="wave"]');
  assert.equal(await p.textContent('.lx-parts .on'), 'Case fans');
  await p.click('[data-e="wave"]'); await settled();
  assert.equal(sent.at(-1).effect, 'wave'); assert.equal(sent.at(-1).zone, 'D_LED1');
  await shot(p, 'effects-header');
  await p.click('#sheet [data-close]');
  await p.waitForFunction(() => /not checked/.test(document.querySelector('[data-effects]').closest('.c-row').textContent), null, { timeout: 15000 });
  assert.deepEqual(errors, []);
  await p.close();
});

test('profiles: save, switch, delete', { skip }, async (t) => {
  const { p, errors, sent } = await tablet(t, 'unchecked');
  const chips = () => p.$$eval('.lx-prof [data-p]', (b) => b.map((x) => x.textContent + (x.classList.contains('on') ? '*' : '')));
  const save = async (name) => { await p.click('[data-new]'); await p.fill('.lx-prof input', name); await p.click('.lx-prof .btn >> nth=0'); await p.waitForSelector(`.lx-prof [data-p].on:has-text("${name}")`); };
  await p.click('[data-effects]');
  await p.click('[data-new]'); await p.fill('.lx-prof input', 'Too soon'); await p.keyboard.press('Enter');
  await p.waitForSelector('[data-why]:not([hidden])');
  assert.match(await p.textContent('[data-why]'), /Pick an effect first/);
  await p.click('.lx-prof .btn.ghost');
  await p.click('[data-e="breathing"]'); await p.waitForTimeout(900);
  await save('Gaming');
  await p.click('[data-e="cycle"]'); await p.waitForTimeout(900);
  assert.deepEqual(await chips(), ['Gaming'], 'after a change no profile is showing');
  await save('Movie night');
  await shot(p, 'profiles');
  await p.click('.lx-prof [data-p="0"]');
  await p.waitForSelector('[data-e="breathing"].on');
  assert.deepEqual(sent.at(-1), { op: 'profile', do: 'use', name: 'Gaming' });
  assert.deepEqual(await chips(), ['Gaming*', 'Movie night']);

  // hold for more, and deleting leaves the lights alone
  const b = await p.locator('.lx-prof [data-p="1"]').boundingBox();
  await p.mouse.move(b.x + 20, b.y + 15); await p.mouse.down(); await p.waitForTimeout(800); await p.mouse.up();
  await p.waitForSelector('.lx-prof .danger');
  await shot(p, 'profiles-hold');
  await p.click('.lx-prof .danger');
  await p.waitForFunction(() => document.querySelectorAll('.lx-prof [data-p]').length === 1);
  assert.deepEqual(await chips(), ['Gaming*']);
  assert.deepEqual(errors, []);
  await p.close();
});

test('an older PC server: the Lighting card looks as it did', { skip }, async (t) => {
  const { p, errors } = await tablet(t, 'old');
  assert.equal(await card(p).isVisible(), false);
  assert.equal(await p.isVisible('[data-effects]'), false);
  await shot(p, 'card-old');
  assert.deepEqual(errors, []);
  await p.close();
});
