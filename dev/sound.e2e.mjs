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

const playing = async (get, file) => (await get('/state')).playing.find((p) => p.file === file);

test('the check says what works and what does not', { skip }, async (t) => {
  process.env.CHECK = 'bad';
  const { page, shot } = await sound(t, 'on');
  delete process.env.CHECK;
  await page.waitForSelector('.mix[data-key="mix:pc"]');
  await page.tap('[data-friends]');
  await page.locator('#sheet [data-run]').tap();
  await page.waitForFunction(() => document.querySelectorAll('#sheet .check.ok').length === 2 && document.querySelectorAll('#sheet .check.bad').length === 1);
  assert.match(await page.textContent('#sheet .check.bad'), /Mic.*silent.*mute button/);
  assert.match(await page.textContent('#sheet'), /came out of CABLE Output/);
  await page.locator('#sheet [data-check]').scrollIntoViewIfNeeded();
  await page.waitForTimeout(200);
  await shot('sound-check');
});

test('pause, resume and replay on a playing pad', { skip }, async (t) => {
  const { page, get, shot } = await sound(t);
  const pad = page.locator('.pad[data-file="Sad trombone.mp3"]');
  await pad.tap({ position: { x: 20, y: 20 } });
  await page.waitForTimeout(700);
  await pad.locator('.pp').tap();
  await page.waitForTimeout(300);
  const a = await playing(get, 'Sad trombone.mp3');
  assert.equal(a.paused, true);
  await page.waitForTimeout(2200);
  assert.equal((await playing(get, 'Sad trombone.mp3')).pos, a.pos, 'it stands still');
  assert.equal(await pad.evaluate((el) => el.classList.contains('paused')), true);
  await shot('pads-paused');
  // both buttons are whole and inside the pad, and the name isn't pushed out
  const fits = await pad.evaluate((el) => {
    const r = el.getBoundingClientRect();
    return { scroll: el.scrollTop + el.scrollLeft, name: el.querySelector('b').getBoundingClientRect().top > r.top,
      buttons: [...el.querySelectorAll('button')].map((b) => b.getBoundingClientRect()).map((b) => b.width >= 34 && b.height >= 34 && b.left > r.left && b.right < r.right && b.bottom <= r.bottom) };
  });
  assert.deepEqual(fits, { scroll: 0, name: true, buttons: [true, true] });
  await pad.locator('.pp').tap();
  await page.waitForTimeout(300);
  const b = await playing(get, 'Sad trombone.mp3');
  assert.ok(!b.paused && b.pos > a.pos, 'goes on from there');
  await pad.locator('[aria-label^="Replay"]').tap();
  await page.waitForTimeout(250);
  assert.ok((await playing(get, 'Sad trombone.mp3')).pos < 500, 'from the beginning');
  await pad.tap({ position: { x: 20, y: 20 } });
  await page.waitForTimeout(250);
  assert.equal(await playing(get, 'Sad trombone.mp3'), undefined, 'a tap still stops it');
});

test('a hold pad plays only while it is held', { skip }, async (t) => {
  const { page, get } = await sound(t);
  const box = await page.locator('.pad[data-file="Applause.wav"]').boundingBox();
  await page.mouse.move(box.x + 30, box.y + 20);
  await page.mouse.down();
  await page.waitForTimeout(900);
  assert.ok(await playing(get, 'Applause.wav'), 'plays while held');
  await page.mouse.move(box.x + 45, box.y + 60);      // a finger wanders
  await page.waitForTimeout(200);
  assert.ok(await playing(get, 'Applause.wav'), 'still plays');
  await page.mouse.up();
  await page.waitForTimeout(300);
  assert.equal(await playing(get, 'Applause.wav'), undefined, 'stops when let go');
  await page.mouse.down(); await page.mouse.up();     // quicker than the network
  await page.waitForTimeout(500);
  assert.equal(await playing(get, 'Applause.wav'), undefined, 'a quick tap does not stick');
  await page.locator('.pad[data-file="Applause.wav"] .pad-more').tap();
  await page.waitForSelector('#menu .item');
});

test('categories: filter, add, rename, assign', { skip }, async (t) => {
  const { page, get, shot } = await sound(t);
  const names = () => page.locator('.pad[data-file] > b').allTextContents();
  await page.locator('.cats button', { hasText: 'Reactions' }).tap();
  assert.deepEqual(await names(), ['Sad trombone', 'Applause']);
  await page.locator('.cats button', { hasText: 'All' }).tap();
  assert.equal((await names()).length, 7);
  await shot('pads-all');
  await page.locator('.cats button', { hasText: 'Edit' }).tap();
  await page.fill('#sheet [data-new]', 'Horns');
  await page.tap('#sheet [data-add]');
  await page.waitForFunction(() => SND.list.categories.includes('Horns'));
  await page.fill('#sheet [data-i="0"]', 'Dank');
  await page.locator('#sheet [data-i="0"]').blur();
  await page.waitForFunction(() => SND.list.categories[0] === 'Dank');
  await page.waitForTimeout(300);
  await shot('pads-categories');
  const [field, plus] = [await page.locator('#sheet [data-new]').boundingBox(), await page.locator('#sheet [data-add]').boundingBox()];
  assert.ok(plus.x > field.x + field.width - 1 && plus.y + plus.height < 640, 'Add sits next to its field');
  await page.tap('#sheet [data-close]');
  assert.equal((await get('/sounds')).items.filter((i) => i.cat === 'Dank').length, 4);
  const pad = await page.locator('.pad[data-file="Airhorn.mp3"]').boundingBox();
  await page.mouse.move(pad.x + 20, pad.y + 20);
  await page.mouse.down(); await page.waitForTimeout(600); await page.mouse.up();
  await page.locator('#menu .item', { hasText: 'Edit' }).click();
  await page.tap('#sheet [data-cat="Horns"]');
  await page.waitForTimeout(300);
  await shot('pads-edit');
  await page.tap('#sheet [data-save]');
  await page.waitForFunction(() => SND.list.items.find((i) => i.file === 'Airhorn.mp3').cat === 'Horns');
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
  assert.equal(await page.locator('.cats').isVisible(), false);
  assert.equal(await page.locator('.pad .pad-ctl').count(), 0);
});
