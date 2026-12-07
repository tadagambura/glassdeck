// Tao's Sound page at the MatePad's size, against the mock PC: levels, the
// Friends sheet, and PCs without a cable or with an older GlassDeck.
// Run with dev/e2e/run.sh. SHOTS=folder also saves screenshots.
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

async function sound(t, MIX = '') {
  const port = await freePort();
  const server = spawn(process.execPath, ['dev/mock-server.mjs'], { cwd: ROOT, env: { ...process.env, PORT: String(port), DISPLAY_PORT: '0', MIX }, stdio: 'ignore' });
  t.after(() => server.kill());
  const url = `http://localhost:${port}`;
  for (let i = 0; i < 50; i++) { try { await fetch(`${url}/hello`); break; } catch (e) { await new Promise((r) => setTimeout(r, 100)); } }
  const ctx = await browser.newContext({ viewport: { width: 1024, height: 640 }, screen: { width: 1024, height: 640 }, deviceScaleFactor: 2, hasTouch: true });
  t.after(() => ctx.close());
  const page = await ctx.newPage();
  const errors = [];
  page.on('pageerror', (e) => errors.push(e.message));
  t.after(() => assert.deepEqual(errors, []));
  await page.addInitScript((host) => {
    localStorage.setItem('gd.host', JSON.stringify(host));
    localStorage.setItem('gd.pin', JSON.stringify('123456'));
  }, `localhost:${port}`);
  await page.goto(`${url}/ui/index.html`);
  await page.waitForFunction(() => S.online && S.layout);
  await page.evaluate(() => goPage(pagesOf().findIndex((x) => x.kind === 'sound'), false));
  await page.waitForSelector('.mix[data-key="out"]');
  await page.waitForSelector('.pad[data-file]');
  const get = (p) => fetch(url + p, { headers: { 'X-Deck-Pin': '123456' } }).then((r) => r.json());
  const shot = (name) => process.env.SHOTS && page.screenshot({ path: path.join(process.env.SHOTS, `${name}.png`) });
  return { page, get, shot };
}

const slide = (page, key, v) => page.locator(`.mix[data-key="${key}"] input`).evaluate((el, val) => {
  el.value = val; el.dispatchEvent(new Event('input')); el.dispatchEvent(new Event('change'));
}, v);
const nothingSticksOut = (page) => page.evaluate(() => [...document.querySelectorAll('.page[data-kind="sound"] .snd-head *')]
  .filter((el) => el.offsetParent && el.getBoundingClientRect().right > el.closest('.snd').getBoundingClientRect().right - 8).length);

test('turn it on, set the levels, pick a mic', { skip }, async (t) => {
  const { page, get, shot } = await sound(t);
  await page.waitForSelector('[data-friends]', { state: 'visible' });
  assert.equal(await page.locator('.mix[data-key="mix:mic"]').count(), 0, 'no friends levels while it is off');
  assert.equal(await nothingSticksOut(page), 0);
  await shot('sound-off');

  await page.tap('[data-friends]');
  await page.waitForSelector('#sheet [data-side="mic"]');
  assert.match(await page.textContent('#sheet'), /VB-CABLE by VB-Audio \(www\.vb-cable\.com\).*donationware/);
  await page.tap('#sheet [data-on]');
  await page.waitForFunction(() => SND.mix.on);
  await page.tap('#sheet [data-side="mic"] [data-id="i2"]');
  await page.waitForFunction(() => document.querySelector('#sheet [data-side="mic"] [data-id="i2"]').classList.contains('on'));
  await page.waitForTimeout(700);
  await shot('sound-friends');
  assert.equal((await get('/mix')).mic.chosen, 'i2');
  await page.tap('#sheet [data-close]');

  await page.waitForSelector('.mix[data-key="mix:friends"]');
  await slide(page, 'mix:mic', 70);
  await slide(page, 'mix:friends', 35);
  await slide(page, 'mix:pc', 50);
  await slide(page, 'mix:headset', 65);
  await page.waitForTimeout(400);
  const { levels } = await get('/mix');
  assert.deepEqual([levels.mic, levels.friends, levels.pc, levels.headset], [70, 35, 50, 65]);
  assert.equal(await page.textContent('.mix[data-key="mix:friends"] .pct'), '35');
  assert.equal(await nothingSticksOut(page), 0);
  await shot('sound-on');
});

test('without the cable it explains what to do', { skip }, async (t) => {
  const { page, shot } = await sound(t, 'none');
  await page.waitForSelector('[data-friends]', { state: 'visible' });
  await page.tap('[data-friends]');
  assert.match(await page.textContent('#sheet'), /install\.cmd.*VB-CABLE.*Restart/);
  await page.waitForTimeout(300);
  await shot('sound-nocable');
});

test('an older GlassDeck on the PC looks as it did', { skip }, async (t) => {
  const { page } = await sound(t, 'old');
  await page.waitForTimeout(800);
  assert.equal(await page.locator('[data-friends]').isVisible(), false);
  assert.equal(await page.locator('[data-bvol]').isVisible(), true, 'the soundboard slider stays in its header');
  assert.equal(await page.locator('.mix[data-key^="mix:"]').count(), 0);
  await page.tap('.pad[data-file="Airhorn.mp3"]');
  await page.waitForSelector('.pad.playing');
});
