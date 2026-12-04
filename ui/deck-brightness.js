/* Displays › Brightness: each PC monitor's backlight over its video cable
   (DDC/CI). Monitors that don't take it aren't listed; the reason shows when
   none do. */
'use strict';

function deckBrightnessPage(sec) {
  let dead = false;
  const canSet = () => ((DECK.hello && DECK.hello.device && DECK.hello.device.scopes) || []).includes('display.configure');
  sec.innerHTML = '<div class="card deck-card deck-wide"><b class="c-title">Brightness</b><p class="deck-p">Asking the monitors…</p></div>';

  async function names() {
    try {
      const r = await deckCall('display.monitors');
      return new Map((r.monitors || []).map((m) => [m.connector, m.name]));
    } catch (e) { return new Map(); }
  }

  function draw(list, names) {
    if (dead) return;
    const who = (c) => names.get(c) || c;
    sec.innerHTML = `<div class="card deck-card deck-wide">
      <b class="c-title">Brightness</b>
      <span class="c-sub">${canSet() ? 'Set over the monitor\'s cable, like its own buttons. Each change takes a moment to reach it.'
        : `Changing it needs permission. On the PC, run: glassdeck devices grant "${esc((DECK.hello.device || {}).name || 'this deck')}" display.configure`}</span>
      <div class="bri-list">${list.map((m) => `
        <div class="row bri-row"><span class="bri-name"><b>${esc(who(m.connector))}</b><small>${esc(m.connector)}</small></span>
          ${m.problem ? `<span class="deck-err">${esc(m.problem)}</span>`
            : `<input type="range" min="0" max="100" step="5" value="${m.percent}" style="--v:${m.percent}%" data-conn="${esc(m.connector)}" ${canSet() ? '' : 'disabled'} aria-label="${esc(who(m.connector))} brightness">
               <span class="bri-val" data-val="${esc(m.connector)}">${m.percent}%</span>`}
        </div>`).join('') || '<p class="deck-p">No monitor reported its brightness.</p>'}</div></div>`;
    sec.querySelectorAll('[data-conn]').forEach((inp) => {
      const val = sec.querySelector(`[data-val="${CSS.escape(inp.dataset.conn)}"]`);
      inp.addEventListener('input', () => { inp.style.setProperty('--v', `${inp.value}%`); val.textContent = `${inp.value}%`; });
      // only on release: each write is slow on the monitor's side
      inp.addEventListener('change', async () => {
        inp.disabled = true;
        try {
          const r = await deckCall('display.set_brightness', { connector: inp.dataset.conn, percent: +inp.value });
          const now = (r.monitors || []).find((m) => m.connector === inp.dataset.conn);
          if (now && now.percent != null) { inp.value = now.percent; val.textContent = `${now.percent}%`; inp.style.setProperty('--v', `${now.percent}%`); }
        } catch (e) { toast(deckErrText(e), true); } finally { inp.disabled = !canSet(); }
      });
    });
  }

  (async () => {
    try {
      const [r, n] = await Promise.all([deckCall('display.brightness'), names()]);
      draw(r.monitors || [], n);
    } catch (e) {
      if (!dead) sec.innerHTML = `<div class="card deck-card deck-wide"><b class="c-title">Brightness</b><p class="deck-err">${esc(deckErrText(e))}</p></div>`;
    }
  })();
  return () => { dead = true; sec.innerHTML = ''; };
}

if (typeof deckPage === 'function') {
  deckPage({ id: 'brightness', label: 'Brightness', parent: 'displays', cap: 'display.brightness', showUnsupported: true, order: 1,
    render(sec) {
      const cap = deckCap('display.brightness') || {};
      if (cap.status === 'unsupported') {
        sec.innerHTML = `<div class="card deck-card deck-wide"><b class="c-title">Brightness</b><p class="deck-err">${esc(cap.note || 'This PC can\'t change its monitors\' brightness.')}</p></div>`;
        return null;
      }
      return deckBrightnessPage(sec);
    } });
}
