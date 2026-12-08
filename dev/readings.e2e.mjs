// Live readings come back by themselves after a failed start (Tada's deck,
// 2026-12-08: the Wi-Fi dropped while it was asking, and Sys Health stayed
// empty behind a green dot). Run with dev/e2e/run.sh.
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

let browser, server, port;
test.before(async () => {
  if (skip) return;
  port = await freePort();
  server = spawn(process.execPath, ['dev/mock-server.mjs'], { cwd: ROOT, env: { ...process.env, PORT: String(port) }, stdio: 'ignore' });
  const { chromium } = await import(pathToFileURL(path.join(PW, 'index.mjs')).href);
  browser = await chromium.launch({ executablePath: process.env.CHROME || '/usr/bin/google-chrome', headless: true });
  for (let i = 0; i < 50; i++) { try { await fetch(`http://localhost:${port}/ui/`); break; } catch (e) { await new Promise((r) => setTimeout(r, 100)); } }
});
test.after(async () => { if (browser) await browser.close(); if (server) server.kill(); });

/** A connected deck whose next `times` requests for readings fail with `err`. */
async function failing(t, err, times) {
  const p = await browser.newPage({ viewport: { width: 1280, height: 720 } });
  t.after(() => p.close());
  const errors = [];
  p.on('pageerror', (e) => errors.push(e.message));
  await p.goto(`http://localhost:${port}/ui/?mock=deck`);
  await p.waitForFunction(() => typeof deckGo === 'function' && DECK.tele && DECK.tele.cpu);
  await p.evaluate(([err, times]) => {
    const real = GD.subscribe;
    window.asked = 0;
    GD.subscribe = (host, topic, ...a) => {
      if (topic !== 'system.telemetry') return real(host, topic, ...a);
      window.asked++;
      return times-- > 0 ? Promise.reject(Object.assign(new Error(err.message), err)) : real(host, topic, ...a);
    };
    deckUse(DECK.host);
    return deckConnect(false);
  }, [err, times]);
  await p.evaluate(() => deckGo('health'));
  return { p, errors };
}
const live = (p) => p.waitForFunction(() => DECK.tele && DECK.tele.cpu && document.querySelector('.deck-health .sh-ring'), null, { timeout: 12000 });

for (const [what, err] of [
  ['the connection drops', { kind: 'closed', message: 'The connection to the PC closed.' }],
  ['an older deck app reports the drop as a refusal', { kind: 'rpc', code: -32010, message: 'The connection to the PC closed.' }],
]) {
  test(`Sys Health fills in by itself when ${what} while asking`, { skip }, async (t) => {
    const { p, errors } = await failing(t, err, 2);
    await p.waitForFunction(() => DECK.tele && DECK.tele.error);
    await live(p);
    assert.equal(await p.evaluate(() => window.asked), 3);
    await p.waitForTimeout(2500);
    assert.equal(await p.evaluate(() => window.asked), 3, 'one subscription, not more');
    assert.deepEqual(errors, []);
  });
}

test('a PC that refuses is not asked again', { skip }, async (t) => {
  const { p, errors } = await failing(t, { kind: 'rpc', code: -32001, message: "This deck may not do that." }, 1e9);
  await p.waitForTimeout(3000);
  assert.equal(await p.evaluate(() => window.asked), 1);
  assert.deepEqual(errors, []);
});

test('switching PC stops the retries', { skip }, async (t) => {
  const { p, errors } = await failing(t, { kind: 'closed', message: 'The connection to the PC closed.' }, 1e9);
  await p.evaluate(() => deckUse(DECK.host));
  const n = await p.evaluate(() => window.asked);
  await p.waitForTimeout(3000);
  assert.equal(await p.evaluate(() => window.asked), n);
  assert.deepEqual(errors, []);
});
