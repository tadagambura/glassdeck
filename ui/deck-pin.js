/* A 4-digit PIN instead of "Are you sure?" for risky actions on a PC
   (Tada, 2026-12-05). The deck keeps only an HMAC of the PIN with a random
   salt. Wrong PINs are rate-limited: a few free tries, then a lock that
   doubles each time, kept across reloads. The PC's own confirm_token flow is
   unchanged: callers ask here, then call again with the token as before.
   Works by touch alone (an on-screen keypad, no text box, so no system
   keyboard), and with a keyboard: digits, Backspace, Esc. */

const PIN_LEN = 4;
const PIN_FREE_TRIES = 5; // wrong PINs before the first lock
const PIN_LOCK_BASE_MS = 30 * 1000;
const PIN_LOCK_MAX_MS = 15 * 60 * 1000;
const PIN_RESET_WAIT_S = 60; // "Forgot PIN?" waits this long before a new one

function pinHash(salt, pin) {
  return gdHmac(salt, 'glassdeck-confirm-pin:' + pin);
}

/** How long to lock after `fails` wrong PINs in a row (0 = not locked). */
function pinLockMs(fails) {
  if (fails < PIN_FREE_TRIES) return 0;
  return Math.min(PIN_LOCK_MAX_MS, PIN_LOCK_BASE_MS * 2 ** (fails - PIN_FREE_TRIES));
}

/** The PIN's checker over a key-value store ({ get(k, d), set(k, v) }), so the
    rules can be tested without a page. `now` is injectable for the same reason. */
function pinVault(kv, now = () => Date.now()) {
  const fails = () => kv.get('pinFails', { n: 0, until: 0 });
  return {
    isSet: () => !!(kv.get('confirmPin', null) || {}).hash,
    set(pin, salt) {
      if (!new RegExp(`^\\d{${PIN_LEN}}$`).test(pin)) throw new Error(`The PIN must be ${PIN_LEN} digits.`);
      kv.set('confirmPin', { salt, hash: pinHash(salt, pin) });
      kv.set('pinFails', { n: 0, until: 0 });
    },
    /** Milliseconds until another try is allowed (0 = now). */
    lockedFor: () => Math.max(0, fails().until - now()),
    /** { ok, left (tries before a lock), lockMs } */
    check(pin) {
      const wait = Math.max(0, fails().until - now());
      if (wait) return { ok: false, left: 0, lockMs: wait };
      const p = kv.get('confirmPin', null);
      if (p && p.hash && pinHash(p.salt, pin) === p.hash) {
        kv.set('pinFails', { n: 0, until: 0 });
        return { ok: true, left: PIN_FREE_TRIES, lockMs: 0 };
      }
      const n = fails().n + 1;
      const lockMs = pinLockMs(n);
      kv.set('pinFails', { n, until: lockMs ? now() + lockMs : 0 });
      return { ok: false, left: Math.max(0, PIN_FREE_TRIES - n), lockMs };
    },
  };
}

function pinSalt() {
  const b = new Uint8Array(16);
  crypto.getRandomValues(b);
  return Array.from(b, (x) => x.toString(16).padStart(2, '0')).join('');
}

function pinWait(ms) {
  const s = Math.ceil(ms / 1000);
  return s < 60 ? `${s} s` : `${Math.floor(s / 60)} min ${String(s % 60).padStart(2, '0')} s`;
}

/** Asks for the PIN before a risky action. The first time, it asks Tada to
    choose one, and choosing counts as yes. Resolves true to go ahead. */
function pinConfirm(title, text, okLabel = 'Confirm') {
  const vault = pinVault(store);
  return new Promise((resolve) => {
    let done = false, typed = '', mode = vault.isSet() ? 'ask' : 'new', first = '', tick = null, wasReset = false;
    const finish = (v) => {
      if (done) return;
      done = true;
      clearInterval(tick);
      document.removeEventListener('keydown', onKey, true);
      resolve(v);
    };
    const s = openSheet('<div class="pin" data-pin-body></div>', { onClose: () => finish(false) });
    const body = s.querySelector('[data-pin-body]');

    const heads = {
      ask: [title, text, ''],
      new: ['Choose a PIN', `Risky actions like this one ask for it. ${PIN_LEN} digits.`, title],
      again: ['Enter it again', 'To be sure it was typed right.', title],
      reset: ['Reset the PIN', `For safety, a new PIN can be chosen after ${PIN_RESET_WAIT_S} seconds.`, ''],
    };

    const keypad = () => `<div class="pin-pad">${[1, 2, 3, 4, 5, 6, 7, 8, 9].map((d) => `<button type="button" class="pin-key" data-d="${d}">${d}</button>`).join('')}
      ${mode === 'ask' ? '<button type="button" class="pin-key pin-aux" data-forgot>Forgot?</button>' : '<span></span>'}
      <button type="button" class="pin-key" data-d="0">0</button>
      <button type="button" class="pin-key pin-aux" data-back aria-label="Delete a digit">⌫</button></div>`;

    const draw = (note = '', bad = false) => {
      const [h, sub, what] = heads[mode];
      const wait = mode === 'ask' ? vault.lockedFor() : 0;
      body.innerHTML = `<h2>${esc(h)}</h2>${sub ? `<p class="sub">${esc(sub)}</p>` : ''}${what ? `<p class="deck-p pin-what">${esc(what)}</p>` : ''}
        ${mode === 'reset' ? `<p class="pin-count" data-count></p>` : `<div class="pin-dots${bad ? ' bad' : ''}" aria-label="${typed.length} of ${PIN_LEN} digits">${Array.from({ length: PIN_LEN }, (_, i) => `<i${i < typed.length ? ' class="on"' : ''}></i>`).join('')}</div>
        <p class="pin-note${bad ? ' bad' : ''}" data-note>${esc(wait ? `Too many wrong PINs. Try again in ${pinWait(wait)}.` : note)}</p>
        ${wait ? '' : keypad()}`}
        <div class="row"><button class="btn ghost" type="button" data-no>Cancel</button></div>`;
      body.querySelector('[data-no]').addEventListener('click', () => closeSheet());
      body.querySelectorAll('[data-d]').forEach((b) => b.addEventListener('click', () => digit(b.dataset.d)));
      const back = body.querySelector('[data-back]');
      if (back) back.addEventListener('click', () => { typed = typed.slice(0, -1); draw(); });
      const forgot = body.querySelector('[data-forgot]');
      if (forgot) forgot.addEventListener('click', startReset);
      clearInterval(tick);
      if (wait) tick = setInterval(() => (vault.lockedFor() ? (body.querySelector('[data-note]').textContent = `Too many wrong PINs. Try again in ${pinWait(vault.lockedFor())}.`) : draw()), 1000);
    };

    const digit = (d) => {
      if (mode === 'reset' || typed.length >= PIN_LEN || (mode === 'ask' && vault.lockedFor())) return;
      typed += d;
      if (typed.length < PIN_LEN) { draw(); return; }
      const pin = typed;
      typed = '';
      if (mode === 'new') { first = pin; mode = 'again'; draw(); return; }
      if (mode === 'again') {
        if (pin !== first) { mode = 'new'; first = ''; draw("Those didn't match. Choose it again.", true); return; }
        vault.set(pin, pinSalt());
        // a forgotten PIN was replaced: that alone doesn't approve the action
        finish(!wasReset); closeSheet();
        if (wasReset) toast('New PIN saved. Try the action again.');
        return;
      }
      const r = vault.check(pin);
      if (r.ok) { finish(true); closeSheet(); return; }
      draw(r.lockMs ? '' : `Wrong PIN. ${r.left} ${r.left === 1 ? 'try' : 'tries'} left before a ${pinWait(pinLockMs(PIN_FREE_TRIES))} wait.`, true);
    };

    function startReset() {
      mode = 'reset';
      typed = '';
      draw();
      let left = PIN_RESET_WAIT_S;
      const count = () => { const c = body.querySelector('[data-count]'); if (c) c.textContent = `${left} s`; };
      count();
      clearInterval(tick);
      tick = setInterval(() => {
        left -= 1;
        if (left > 0) { count(); return; }
        clearInterval(tick);
        mode = 'new';
        wasReset = true;
        heads.new[1] = `Choose a new PIN. ${PIN_LEN} digits.`;
        heads.new[2] = '';
        draw();
      }, 1000);
    }

    function onKey(e) {
      if (done) return;
      if (/^\d$/.test(e.key)) { e.preventDefault(); e.stopPropagation(); digit(e.key); }
      else if (e.key === 'Backspace') { e.preventDefault(); e.stopPropagation(); typed = typed.slice(0, -1); draw(); }
      else if (e.key === 'Escape') { e.preventDefault(); e.stopPropagation(); closeSheet(); }
    }
    document.addEventListener('keydown', onKey, true);
    draw();
  });
}

if (typeof module !== 'undefined') module.exports = { PIN_LEN, PIN_FREE_TRIES, PIN_LOCK_BASE_MS, PIN_LOCK_MAX_MS, pinHash, pinLockMs, pinVault };
