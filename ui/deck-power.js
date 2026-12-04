/* Power: lock, sleep, restart and shut down, now or after a delay, and
   cancelling a planned restart or shutdown. The PC asks before the
   destructive ones (deckCall shows the question). */
'use strict';

deckPage({ id: 'power', label: 'Power', parent: 'home', icon: SVG.power, cap: 'power.lock', order: 60, render: deckRenderPower });

const PW_DELAYS = [[0, 'Now'], [60, '1 min'], [300, '5 min'], [900, '15 min'], [1800, '30 min'], [3600, '1 hour']];

function deckRenderPower(sec) {
  const can = (id) => (deckCap(id) || {}).status === 'available';
  const key = () => `deckPowerPlan:${DECK.host.id}`;
  let delay = store.get('deckPowerDelay', 0);
  let plan = store.get(key(), null); // { at, action } from the last planned restart/shutdown
  if (plan && Date.parse(plan.at) < Date.now()) plan = null;

  const ACTIONS = [
    { id: 'lock', cap: 'power.lock', icon: SVG.lock, label: 'Lock', sub: 'Locks the screen right away.' },
    { id: 'suspend', cap: 'power.suspend', icon: SVG.sleep, label: 'Sleep', sub: 'Saves power; wake it to carry on.',
      ask: { title: 'Put the PC to sleep?', text: 'Open apps stay as they are. The deck loses the PC until it wakes.', ok: 'Sleep' } },
    { id: 'reboot', cap: 'power.reboot', icon: SVG.restart, label: 'Restart', delayed: true,
      ask: { title: 'Restart the PC?', text: 'Apps are closed; anything unsaved in them is lost.', ok: 'Restart' } },
    { id: 'shutdown', cap: 'power.shutdown', icon: SVG.power, label: 'Shut down', delayed: true, danger: true,
      ask: { title: 'Shut down the PC?', text: 'Apps are closed; anything unsaved in them is lost.', ok: 'Shut down' } },
  ];

  sec.innerHTML = `
    <div class="card deck-card deck-wide pw-plan" data-plan hidden></div>
    <div class="pw-grid">${ACTIONS.map((a) => `
      <button type="button" class="card pw-btn${a.danger ? ' danger' : ''}" data-act="${a.id}" ${can(a.cap) ? '' : 'disabled'}>
        <span class="pw-icon">${a.icon}</span><b>${esc(a.label)}</b>
        <span class="hint">${can(a.cap) ? esc(a.sub || '') : esc((deckCap(a.cap) || {}).note || 'Not on this PC')}</span></button>`).join('')}</div>
    <div class="card deck-card deck-wide"><b class="c-title">Restart and shut down</b>
      <div class="seg pw-delay" data-delay>${PW_DELAYS.map(([s, l]) => `<button type="button" data-s="${s}">${l}</button>`).join('')}</div>
      <span class="hint">A delay gives you time to save; you can cancel it here until then.</span></div>`;

  const planEl = sec.querySelector('[data-plan]');
  const markDelay = () => sec.querySelectorAll('[data-delay] button').forEach((b) => b.classList.toggle('on', Number(b.dataset.s) === delay));
  const subFor = (a) => (a.delayed ? (delay ? `In ${PW_DELAYS.find(([s]) => s === delay)[1]}` : 'Right away') : a.sub);
  const paintSubs = () => ACTIONS.forEach((a) => {
    if (!can(a.cap)) return;
    sec.querySelector(`[data-act="${a.id}"] .hint`).textContent = subFor(a);
  });

  // the banner is built when the plan changes; the countdown ticks in place
  function drawPlan() {
    planEl.hidden = !plan;
    if (!plan) { planEl.innerHTML = ''; return; }
    const what = plan.action === 'reboot' ? 'restart' : 'shut down';
    planEl.innerHTML = `<div class="pw-plan-row"><div><b class="c-title" data-left></b>
      <span class="c-sub">at ${esc(new Date(plan.at).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' }))}</span></div>
      <button class="btn ghost" type="button" data-cancel>Cancel it</button></div>`;
    planEl.querySelector('[data-cancel]').addEventListener('click', async () => {
      try {
        const r = await deckCall('power.cancel');
        toast(r && r.cancelled === false ? 'Nothing was planned on the PC any more' : `The ${what} is cancelled`);
        plan = null; store.set(key(), null); drawPlan();
      } catch (e) { toast(deckErrText(e), true); }
    });
    tickPlan();
  }
  function tickPlan() {
    if (!plan) return;
    const left = Math.round((Date.parse(plan.at) - Date.now()) / 1000);
    if (left < 0) { plan = null; store.set(key(), null); drawPlan(); return; }
    const el = planEl.querySelector('[data-left]');
    if (el) el.textContent = `The PC will ${plan.action === 'reboot' ? 'restart' : 'shut down'} in ${fmtDur(left * 1000)}`;
  }

  sec.querySelector('[data-delay]').addEventListener('click', (e) => {
    const b = e.target.closest('button[data-s]');
    if (!b) return;
    delay = Number(b.dataset.s);
    store.set('deckPowerDelay', delay);
    markDelay(); paintSubs();
  });

  sec.querySelectorAll('[data-act]').forEach((btn) => btn.addEventListener('click', async () => {
    const a = ACTIONS.find((x) => x.id === btn.dataset.act);
    const params = a.delayed && delay ? { delay_s: delay } : {};
    const ask = a.ask && Object.assign({}, a.ask, a.delayed && delay ? { text: `In ${PW_DELAYS.find(([s]) => s === delay)[1]}. ${a.ask.text}` } : {});
    try {
      const r = await deckCall(`power.${a.id}`, params, ask);
      if (r === null) return; // they said no
      if (a.id === 'lock') toast('Locked');
      else if (a.delayed && r && r.at) { plan = { at: r.at, action: r.action || a.id }; store.set(key(), plan); drawPlan(); }
      else toast(`${a.label}…`);
    } catch (e) { toast(deckErrText(e), true); }
  }));

  markDelay(); paintSubs(); drawPlan();
  const tick = setInterval(tickPlan, 1000);
  return () => clearInterval(tick);
}
