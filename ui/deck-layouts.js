/* Displays › Layouts: monitor arrangements saved on the PC by name. Saving
   keeps the layout as it is now; applying one is a trial that goes back by
   itself unless kept, like a hand-made arrangement. */
'use strict';

function deckLayoutsPage(sec) {
  let dead = false, busy = false, list = [], err = '';
  const canSet = () => ((DECK.hello && DECK.hello.device && DECK.hello.device.scopes) || []).includes('display.configure');

  function draw() {
    if (dead) return;
    sec.innerHTML = `<div class="card deck-card deck-wide">
      <b class="c-title">Saved layouts</b>
      <span class="c-sub">${canSet() ? 'Save how the monitors are arranged now, then switch back to it with one tap.'
        : `Saving and switching need permission. On the PC, run: glassdeck devices grant "${esc((DECK.hello.device || {}).name || 'this deck')}" display.configure`}</span>
      <div class="lay-list">${list.map((p, i) => `<div class="row lay-row">
          <span class="lay-name"><b>${esc(p.name)}</b><small>${esc(p.connectors.join(' · '))}${p.fits ? '' : ' · a monitor in it isn\'t plugged in'}</small></span>
          <button class="btn primary" type="button" data-apply="${i}" ${canSet() && p.fits && !busy ? '' : 'disabled'}>Switch to it</button>
          <button class="btn" type="button" data-del="${i}" ${canSet() && !busy ? '' : 'disabled'}>Delete</button>
        </div>`).join('') || '<p class="deck-p">No saved layouts yet.</p>'}</div>
      ${err ? `<p class="deck-err">${esc(err)}</p>` : ''}
      <div class="row lay-save"><input type="text" maxlength="40" placeholder="Name, e.g. Desk or Gaming" data-name ${canSet() ? '' : 'disabled'}>
        <button class="btn" type="button" data-save ${canSet() && !busy ? '' : 'disabled'}>Save the layout as it is now</button></div>
    </div>`;
    sec.querySelectorAll('[data-apply]').forEach((b) => b.addEventListener('click', () => apply(list[+b.dataset.apply])));
    sec.querySelectorAll('[data-del]').forEach((b) => b.addEventListener('click', () => run('display.delete_profile', { name: list[+b.dataset.del].name }, 'Deleted.')));
    sec.querySelector('[data-save]').addEventListener('click', () => {
      const name = sec.querySelector('[data-name]').value.trim();
      if (!name) { err = 'Give the layout a name first.'; draw(); return; }
      run('display.save_profile', { name }, `Saved “${name}”.`);
    });
  }

  async function run(method, params, done) {
    busy = true; err = ''; draw();
    try { const r = await deckCall(method, params); if (r && r.profiles) list = r.profiles; toast(done); } catch (e) { err = deckErrText(e); }
    busy = false; draw();
  }

  async function apply(p) {
    busy = true; err = ''; draw();
    try {
      const r = await deckCall('display.apply_profile', { name: p.name }, { title: `Switch to “${p.name}”?`, text: 'The monitors change now. If you don\'t keep it within 15 s, they go back by themselves.', ok: 'Switch' });
      if (r) await deckKeepSheet(r.revert_after_s || 15);
    } catch (e) { err = deckErrText(e); }
    busy = false; draw();
  }

  (async () => {
    try { list = (await deckCall('display.profiles')).profiles || []; } catch (e) { err = deckErrText(e); }
    draw();
  })();
  return () => { dead = true; sec.innerHTML = ''; };
}

if (typeof deckPage === 'function') {
  deckPage({ id: 'layouts', label: 'Layouts', parent: 'displays', cap: 'display.monitors', showUnsupported: false, order: 2, render: deckLayoutsPage });
}
