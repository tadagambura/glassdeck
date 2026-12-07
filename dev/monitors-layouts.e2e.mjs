// Displays › Monitors › Layouts in a real browser: switch to a saved layout
// (it goes back by itself unless kept), save, replace and delete.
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

async function page(viewport = { width: 1024, height: 640 }, query = '') {
  const p = await browser.newPage({ viewport });
  const errors = [];
  p.on('pageerror', (e) => errors.push(e.message));
  await p.goto(`http://localhost:${port}/ui/?mock=deck${query}`);
  await p.waitForFunction(() => typeof deckGo === 'function' && window.GD_MOCK);
  await p.waitForTimeout(800);
  await p.evaluate(() => deckGo('monitors'));
  await p.waitForSelector('.mon-win[data-w="12"]');
  await p.waitForTimeout(300);
  return { p, errors };
}
const item = (p, text) => p.locator('#menu .item', { hasText: text });
const menu = async (p) => { await p.click('[data-layouts]'); await p.waitForSelector('#menu:not([hidden])'); };
const closeMenu = (p) => p.mouse.click(5, 5);
const ticked = async (p) => { await menu(p); const t = await p.locator('#menu .item:has(svg)').allInnerTexts(); await closeMenu(p); return t.filter((x) => x !== 'Delete a layout'); };
/** The second screen stands upright on the map. */
const upright = (p) => p.waitForFunction(() => { const r = document.querySelector('.mon-box[data-b="1"]').getBoundingClientRect(); return r.height > r.width; });
const flat = (p) => p.waitForFunction(() => { const r = document.querySelector('.mon-box[data-b="1"]').getBoundingClientRect(); return r.height < r.width; });
const spare = (p) => p.evaluate(() => { const e = document.querySelector('.deck-monitors'); return e.scrollHeight - e.clientHeight; });
const called = (p, m) => p.evaluate((m) => GD_MOCK.calls.filter((c) => c[0] === 'gd_call' && c[1].method === m).map((c) => c[1].params), m);

for (const [width, height] of [[1024, 640], [1280, 720]]) {
  test(`switching: kept stays, and the page never scrolls (${width}x${height})`, { skip }, async () => {
    const { p, errors } = await page({ width, height });
    const b = await p.locator('[data-layouts]').boundingBox(), apps = await p.locator('.mon-apps').boundingBox();
    assert.ok(b.x + b.width <= width && b.height >= 44 && b.x >= apps.x + apps.width, 'in view, beside the apps, big enough for a finger');
    assert.equal(await spare(p), 0);
    assert.deepEqual(await ticked(p), ['Desk']);
    await menu(p);
    assert.equal(await item(p, 'Samsung TV not connected').isDisabled(), true);
    await item(p, 'Portrait').click();
    await p.waitForSelector('[data-keep]');
    await upright(p); // shown while it's on trial
    await p.click('[data-keep]');
    await p.waitForSelector('[data-layouts]:not([disabled])');
    await upright(p);
    assert.equal(await spare(p), 0);
    assert.deepEqual(await ticked(p), ['Portrait']);
    assert.deepEqual(errors, []);
    await p.close();
  });
}

test('not kept: it goes back by itself; Undo goes back at once', { skip }, async () => {
  const { p, errors } = await page();
  await menu(p); await item(p, 'Portrait').click();
  await p.waitForSelector('[data-undo]'); await upright(p);
  await p.click('[data-undo]'); await flat(p);
  await p.waitForSelector('[data-layouts]:not([disabled])');
  await menu(p); await item(p, 'Portrait').click();
  await p.waitForSelector('[data-keep]'); await upright(p);
  await p.waitForSelector('[data-keep]', { state: 'detached', timeout: 20000 });
  await flat(p);
  assert.deepEqual(await ticked(p), ['Desk']);
  assert.equal((await called(p, 'display.keep')).length, 0);
  assert.deepEqual(errors, []);
  await p.close();
});

test('save, replace and delete', { skip }, async () => {
  const { p, errors } = await page();
  const save = async (name, label) => {
    await menu(p); await item(p, 'Save this layout').click();
    assert.equal(await p.locator('[data-save]').isDisabled(), true, 'it needs a name');
    await p.fill('[data-name]', name);
    assert.equal(await p.locator('[data-save]').innerText(), label);
    await p.click('[data-save]');
    await p.waitForSelector('#sheet', { state: 'hidden' });
  };
  await save(' Games <b> ', 'Save');
  await save('games <B>', 'Replace');
  assert.deepEqual(await called(p, 'display.save_profile'), [{ name: 'Games <b>' }, { name: 'games <B>' }]);
  await menu(p);
  assert.equal(await item(p, 'games <B>').count(), 1, 'the name is text, once');
  await item(p, 'Delete a layout').click();
  await item(p, 'games <B>').click();
  assert.equal((await called(p, 'display.delete_profile')).length, 0, 'it asks first');
  await p.click('[data-ok]');
  await p.waitForFunction(() => GD_MOCK.calls.some((c) => c[0] === 'gd_call' && c[1].method === 'display.delete_profile'));
  await menu(p);
  assert.equal(await item(p, 'games').count(), 0);
  assert.deepEqual(errors, []);
  await p.close();
});

test('a change that isn\'t applied yet can\'t be saved as if it were', { skip }, async () => {
  const { p, errors } = await page();
  const l = await p.locator('.mon-label').nth(1).boundingBox();
  await p.mouse.move(l.x + l.width - 20, l.y + 15); await p.mouse.down();
  await p.mouse.move(l.x + l.width - 20, l.y + 75, { steps: 8 }); await p.mouse.up();
  await p.waitForSelector('[data-apply]');
  await menu(p); await item(p, 'Save this layout').click();
  assert.equal(await p.locator('#sheet').isVisible(), false);
  assert.equal(await p.locator('[data-apply]').count(), 1, 'the change is still there');
  assert.deepEqual(errors, []);
  await p.close();
});

test('a refused switch says why and leaves the page usable', { skip }, async () => {
  const { p, errors } = await page();
  await p.evaluate(() => GD_MOCK.on('display.apply_profile', () => { throw Object.assign(new Error('Close Extra Display first.'), { kind: 'rpc', code: -32010 }); }));
  await menu(p); await item(p, 'Portrait').click();
  await p.getByText('Close Extra Display first.').waitFor();
  await p.waitForSelector('[data-layouts]:not([disabled])');
  assert.equal(await p.locator('[data-keep]').count(), 0);
  assert.equal(await spare(p), 0);
  assert.deepEqual(errors, []);
  await p.close();
});

test('a PC without saved layouts has no button', { skip }, async () => {
  const { p, errors } = await page(undefined, '&oldpc=1');
  assert.equal(await p.locator('[data-layouts]').count(), 0);
  assert.deepEqual(errors, []);
  await p.close();
});
