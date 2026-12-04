/* Displays › Monitors: the PC's real monitors (display.monitors) and their
   arrangement. Changing it is a trial (display.arrange): the PC puts the
   old layout back after revert_after_s unless this deck says Keep
   (display.keep), like GNOME's own "Keep changes?". Arranging needs the
   display.configure scope, which the owner grants on the PC.

   MonLayout holds the geometry and no DOM, so dev/monitors.test.mjs can
   test it. */
'use strict';

const MON_ROTATIONS = [[0, 'Normal'], [1, '90°'], [2, '180°'], [3, '270°']];

const MonLayout = {
  /** Size of a screen in layout units: mode size, divided by scale in
      logical layout mode (1), swapped when turned 90° or 270°. */
  size(mode, scale, transform, layoutMode) {
    const div = layoutMode === 2 ? 1 : scale || 1;
    let w = Math.round(mode.width / div), h = Math.round(mode.height / div);
    if (transform % 2 === 1) [w, h] = [h, w];
    return { w, h };
  },

  overlaps(a, b) {
    return a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h;
  },

  /** Where `r` (dropped at r.x, r.y) should go: touching the nearest side of
      another screen, edges lined up when close, overlapping none. Returns
      {x, y}. With no others it stays put. */
  snap(r, others, align = 80) {
    if (!others.length) return { x: r.x, y: r.y };
    const near = (v, targets) => targets.reduce((best, t) => (Math.abs(t - v) < Math.abs(best - v) ? t : best), targets[0]);
    const cands = [];
    for (const o of others) {
      // beside: x touches, y slides along but keeps some overlap
      const ySide = Math.min(Math.max(r.y, o.y - r.h + 1), o.y + o.h - 1);
      const yAligned = Math.abs(near(ySide, [o.y, o.y + o.h - r.h]) - ySide) <= align ? near(ySide, [o.y, o.y + o.h - r.h]) : ySide;
      cands.push({ x: o.x + o.w, y: yAligned }, { x: o.x - r.w, y: yAligned });
      // above or below
      const xSide = Math.min(Math.max(r.x, o.x - r.w + 1), o.x + o.w - 1);
      const xAligned = Math.abs(near(xSide, [o.x, o.x + o.w - r.w]) - xSide) <= align ? near(xSide, [o.x, o.x + o.w - r.w]) : xSide;
      cands.push({ x: xAligned, y: o.y + o.h }, { x: xAligned, y: o.y - r.h });
    }
    const ok = cands.filter((c) => !others.some((o) => MonLayout.overlaps({ x: c.x, y: c.y, w: r.w, h: r.h }, o)));
    const dist = (c) => Math.hypot(c.x - r.x, c.y - r.y);
    const best = (ok.length ? ok : cands).sort((a, b) => dist(a) - dist(b))[0];
    return { x: Math.round(best.x), y: Math.round(best.y) };
  },

  /** Moves everything so the top-left screen is at 0,0 (GNOME wants that). */
  normalise(rects) {
    const mx = Math.min(...rects.map((r) => r.x)), my = Math.min(...rects.map((r) => r.y));
    return rects.map((r) => Object.assign({}, r, { x: r.x - mx, y: r.y - my }));
  },

  /** The display.arrange params for the editable screens. */
  params(screens) {
    return {
      logical: screens.map((s) => ({
        x: s.x, y: s.y, scale: s.scale, transform: s.transform, primary: !!s.primary,
        monitors: [{ connector: s.connector, mode: s.mode }],
      })),
    };
  },
};

/** The editable model from a display.monitors result: one screen per
    logical monitor that holds a real (non-virtual) monitor. */
function monScreens(data) {
  const byConn = new Map((data.monitors || []).map((m) => [m.connector, m]));
  const out = [];
  for (const l of data.logical || []) {
    const m0 = l.monitors && l.monitors[0];
    const mon = m0 && byConn.get(m0.connector);
    if (!mon) continue;
    const mode = mon.modes.find((x) => x.id === m0.mode) || mon.modes.find((x) => x.current) || mon.modes[0];
    if (!mode) continue;
    const s = { connector: mon.connector, name: mon.name, virtual: !!mon.virtual, mode: mode.id, scale: l.scale, transform: l.transform, primary: l.primary, x: l.x, y: l.y };
    Object.assign(s, MonLayout.size(mode, s.scale, s.transform, data.layout_mode));
    out.push(s);
  }
  return out;
}

function deckMonitorsPage(sec) {
  let data = null, screens = [], dirty = false, busy = false, err = '';
  let mode = 'place', open = null, apps = [], appsErr = '', pick = null, wins = [], winTimer = null;
  const scopes = () => ((DECK.hello && DECK.hello.device && DECK.hello.device.scopes) || []);
  const canArrange = () => data && data.can_change && scopes().includes('display.configure');
  const monOf = (s) => data.monitors.find((m) => m.connector === s.connector);
  const modeOf = (s) => monOf(s).modes.find((m) => m.id === s.mode);
  const resize = (s) => Object.assign(s, MonLayout.size(modeOf(s), s.scale, s.transform, data.layout_mode));
  const fmtHz = (hz) => `${Math.round(hz * 100) / 100} Hz`;

  async function load() {
    try {
      data = await deckCall('display.monitors');
      screens = monScreens(data);
      dirty = false;
      err = '';
    } catch (e) { err = e.message; }
    draw();
  }

  function draw() {
    if (!sec.isConnected) return;
    if (!data) {
      sec.innerHTML = `<div class="card deck-card deck-wide"><b class="c-title">Monitors</b><p class="deck-p">${esc(err || 'Reading the monitors…')}</p></div>`;
      return;
    }
    const why = !data.can_change ? 'GNOME lets GlassDeck read the monitors but not rearrange them.'
      : !scopes().includes('display.configure') ? `Rearranging needs permission. On the PC, run: glassdeck devices grant "${(DECK.hello.device || {}).name || 'this deck'}" display.configure` : '';
    const hint = mode === 'place'
      ? (apps.length ? `Drag an app onto a screen to open it there${wins.length ? ', or drag an open window to move it' : ''}.` : esc(appsErr || 'Reading your apps…'))
      : (canArrange() ? 'Drag a screen to move it. It snaps to the others.' : esc(why));
    sec.innerHTML = `
      <div class="card deck-card deck-wide mon-card-main">
        <div class="row mon-top">
          <div class="seg mon-mode" role="group" aria-label="Mode">
            <button class="btn${mode === 'place' ? ' on' : ''}" type="button" data-m="place">Place apps</button>
            <button class="btn${mode === 'arrange' ? ' on' : ''}" type="button" data-m="arrange">Arrange screens</button>
          </div>
        </div>
        <span class="c-sub">${hint}</span>
        ${mode === 'place' ? `<div class="mon-apps" data-noswipe>${apps.map((x, i) => `<button class="btn mon-app${pick === x.id ? ' on' : ''}" type="button" data-a="${i}">${esc(x.name)}${x.running ? ' <i class="mon-dot" title="running"></i>' : ''}</button>`).join('')}</div>` : ''}
        <div class="mon-stage" data-stage data-noswipe></div>
        ${err ? `<p class="deck-err">${esc(err)}</p>` : ''}
        ${mode === 'arrange' ? `<div class="row mon-actions">
          <button class="btn primary" type="button" data-apply ${canArrange() && dirty && !busy ? '' : 'disabled'}>Apply</button>
          <button class="btn" type="button" data-reset ${dirty && !busy ? '' : 'disabled'}>Reset</button>
          <span class="hint">You get ${data.revert_after_s || 15} s to keep a change, or it goes back by itself.</span>
        </div>` : ''}
      </div>`;
    drawStage();
    sec.querySelectorAll('[data-m]').forEach((b) => b.addEventListener('click', () => { mode = b.dataset.m; pick = null; draw(); }));
    sec.querySelectorAll('[data-a]').forEach((b) => wireApp(b, apps[+b.dataset.a]));
    const apply = sec.querySelector('[data-apply]');
    if (apply) apply.addEventListener('click', applyLayout);
    const reset = sec.querySelector('[data-reset]');
    if (reset) reset.addEventListener('click', load);
  }

  /** The floating info and settings window for the monitor named in `open`. */
  function popHtml() {
    const s = screens.find((x) => x.connector === open);
    if (!s) return '';
    const mon = monOf(s), mode = modeOf(s);
    const info = `${esc(s.connector)}${mon.builtin ? ' · built in' : ''}${s.virtual ? ' · Extra Display' : ''}${s.primary ? ' · main screen' : ''}`;
    const geo = `${mode.width}×${mode.height} · ${fmtHz(mode.refresh)} · ${Math.round(s.scale * 100)}%`;
    if (s.virtual) {
      return `<div class="mon-pop" role="dialog" aria-label="${esc(mon.name)}"><div class="row mon-pop-h"><b>${esc(mon.name)}</b><button class="btn mon-x" type="button" data-x aria-label="Close">✕</button></div>
        <span class="c-sub">${info}</span><p class="deck-p">${geo}</p><span class="hint">GNOME places Extra Display screens; they aren't arranged here.</span></div>`;
    }
    const modes = mon.modes.map((m) => `<option value="${esc(m.id)}" ${m.id === s.mode ? 'selected' : ''}>${m.width}×${m.height} · ${fmtHz(m.refresh)}${m.preferred ? ' (best)' : ''}</option>`).join('');
    const scales = mode.scales.map((v) => `<option value="${v}" ${Math.abs(v - s.scale) < 0.001 ? 'selected' : ''}>${Math.round(v * 100)}%</option>`).join('');
    const rot = MON_ROTATIONS.map(([v, l]) => `<option value="${v}" ${v === s.transform ? 'selected' : ''}>${l}</option>`).join('');
    const dis = canArrange() && !busy ? '' : 'disabled';
    return `<div class="mon-pop" role="dialog" aria-label="${esc(mon.name)}">
      <div class="row mon-pop-h"><b>${esc(mon.name)}</b><button class="btn mon-x" type="button" data-x aria-label="Close">✕</button></div>
      <span class="c-sub">${info}</span>
      <label class="mon-f"><span>Resolution</span><select data-k="mode" ${dis}>${modes}</select></label>
      <label class="mon-f"><span>Scale</span><select data-k="scale" ${dis}>${scales}</select></label>
      <label class="mon-f"><span>Rotation</span><select data-k="transform" ${dis}>${rot}</select></label>
      <label class="mon-f"><span>Main screen</span><input type="checkbox" data-k="primary" ${s.primary ? 'checked disabled' : ''} ${dis}></label>
      ${dis ? `<span class="hint">${esc(why0())}</span>` : '<span class="hint">Changes apply with Apply under Arrange screens.</span>'}
    </div>`;
  }
  const why0 = () => (!data.can_change ? 'GNOME doesn\'t let GlassDeck change monitors.' : 'Changing monitors needs the display.configure permission.');

  function wirePop(pop) {
    pop.querySelector('[data-x]').addEventListener('click', () => { open = null; draw(); });
    const s = screens.find((x) => x.connector === open);
    const edit = screens.filter((x) => !x.virtual);
    pop.querySelectorAll('[data-k]').forEach((el) => el.addEventListener('change', () => {
      const k = el.dataset.k;
      if (k === 'mode') { s.mode = el.value; const sc = modeOf(s).scales; if (!sc.some((v) => Math.abs(v - s.scale) < 0.001)) s.scale = sc[0]; }
      if (k === 'scale') s.scale = +el.value;
      if (k === 'transform') s.transform = +el.value;
      if (k === 'primary') edit.forEach((x) => { x.primary = x === s; });
      resize(s);
      Object.assign(s, MonLayout.snap(s, screens.filter((x) => x !== s)));
      dirty = true;
      mode = 'arrange';
      draw();
    }));
  }

  /** An app chip: drag it onto a screen, or tap it and then tap a screen. */
  function wireApp(b, app) {
    b.addEventListener('pointerdown', (e) => {
      const sx = e.clientX, sy = e.clientY;
      let ghost = null;
      b.setPointerCapture(e.pointerId);
      const over = (ev) => {
        const el = document.elementFromPoint(ev.clientX, ev.clientY);
        return el && el.closest('.mon-box:not(.virt)');
      };
      const move = (ev) => {
        if (!ghost && Math.hypot(ev.clientX - sx, ev.clientY - sy) < 8) return;
        if (!ghost) { ghost = document.createElement('div'); ghost.className = 'mon-ghost'; ghost.textContent = app.name; document.body.appendChild(ghost); }
        ghost.style.left = `${ev.clientX}px`; ghost.style.top = `${ev.clientY}px`;
        sec.querySelectorAll('.mon-box').forEach((x) => x.classList.toggle('drop', x === over(ev)));
      };
      const up = (ev) => {
        b.removeEventListener('pointermove', move);
        b.removeEventListener('pointerup', up);
        b.removeEventListener('pointercancel', up);
        if (!ghost) { pick = pick === app.id ? null : app.id; draw(); return; }
        ghost.remove();
        const box = ev.type === 'pointerup' ? over(ev) : null;
        sec.querySelectorAll('.mon-box').forEach((x) => x.classList.remove('drop'));
        if (box) launchOn(app, screens[+box.dataset.b]);
      };
      b.addEventListener('pointermove', move);
      b.addEventListener('pointerup', up);
      b.addEventListener('pointercancel', up);
    });
  }

  async function launchOn(app, s) {
    pick = null;
    try {
      await deckCall('apps.launch', { id: app.id, monitor: s.connector });
      toast(`Opening ${app.name} on ${s.name}`);
      setTimeout(loadApps, 2500);
    } catch (e) { toast(typeof deckErrText === 'function' ? deckErrText(e) : e.message, true); }
    draw();
  }

  /** Open windows as small boxes on their screens; drag one to move it. */
  function drawWindows(stage, g) {
    const px = (x, y) => [g.ox + (x - g.minX) * g.k, g.oy + (y - g.minY) * g.k];
    const shown = wins.filter((w) => !w.minimized && screens.some((s) => s.connector === w.connector));
    stage.insertAdjacentHTML('beforeend', shown.map((w) => {
      const [l, t] = px(w.x, w.y);
      return `<div class="mon-win${w.focused ? ' focus' : ''}" data-w="${w.id}" title="${esc(w.title)}"
        style="left:${l}px;top:${t}px;width:${Math.max(28, w.width * g.k)}px;height:${Math.max(18, w.height * g.k)}px"><span>${esc(w.app_name || w.title)}</span></div>`;
    }).join(''));
    stage.querySelectorAll('.mon-win').forEach((el) => {
      const w = wins.find((x) => String(x.id) === el.dataset.w);
      el.addEventListener('pointerdown', (e) => {
        e.preventDefault(); e.stopPropagation();
        el.setPointerCapture(e.pointerId);
        const sx = e.clientX, sy = e.clientY, l0 = el.offsetLeft, t0 = el.offsetTop;
        el.classList.add('drag');
        const move = (ev) => { el.style.left = `${l0 + ev.clientX - sx}px`; el.style.top = `${t0 + ev.clientY - sy}px`; };
        const up = async (ev) => {
          el.removeEventListener('pointermove', move); el.removeEventListener('pointerup', up); el.removeEventListener('pointercancel', up);
          el.classList.remove('drag');
          if (ev.type !== 'pointerup' || Math.hypot(ev.clientX - sx, ev.clientY - sy) < 6) { draw(); return; }
          // the screen under the window's centre, and where in it the window's corner landed
          const cx = el.offsetLeft + el.offsetWidth / 2, cy = el.offsetTop + el.offsetHeight / 2;
          const s = screens.find((m) => {
            const [l, t] = px(m.x, m.y);
            return !m.virtual && cx >= l && cx <= l + m.w * g.k && cy >= t && cy <= t + m.h * g.k;
          });
          if (!s) { draw(); return; }
          const [l, t] = px(s.x, s.y);
          const freeW = Math.max(1, (s.w - w.width) * g.k), freeH = Math.max(1, (s.h - w.height) * g.k);
          const fx = Math.max(0, Math.min(1, (el.offsetLeft - l) / freeW)), fy = Math.max(0, Math.min(1, (el.offsetTop - t) / freeH));
          try {
            await deckCall('apps.move_window', { id: w.id, monitor: s.connector, fx, fy });
            toast(`Moved ${w.app_name || 'the window'} to ${s.name}`);
          } catch (err) { toast(typeof deckErrText === 'function' ? deckErrText(err) : err.message, true); }
          loadWindows();
        };
        el.addEventListener('pointermove', move); el.addEventListener('pointerup', up); el.addEventListener('pointercancel', up);
      });
    });
  }

  async function loadWindows() {
    const cap = deckCap('apps.windows');
    if (!cap || cap.status === 'unsupported' || !scopes().includes('apps.windows')) { wins = []; return; }
    try { wins = (await deckCall('apps.windows')).windows || []; } catch (e) { wins = []; }
    if (mode === 'place' && !sec.querySelector('.mon-win.drag')) draw();
  }

  async function loadApps() {
    if (!deckCap('apps.launch')) { appsErr = 'This PC can\'t open apps from the deck.'; return; }
    try {
      const r = await deckCall('apps.list');
      apps = (r.apps || []).slice().sort((x, y) => (y.running ? 1 : 0) - (x.running ? 1 : 0) || x.name.localeCompare(y.name));
      appsErr = '';
    } catch (e) { appsErr = e.message; }
    if (mode === 'place') draw();
  }

  function drawStage() {
    const stage = sec.querySelector('[data-stage]');
    const W = stage.clientWidth || 800, H = 280, pad = 16, top = 34;
    const minX = Math.min(...screens.map((s) => s.x)), minY = Math.min(...screens.map((s) => s.y));
    const maxX = Math.max(...screens.map((s) => s.x + s.w)), maxY = Math.max(...screens.map((s) => s.y + s.h));
    const k = Math.min((W - 2 * pad) / Math.max(1, maxX - minX), (H - top - pad) / Math.max(1, maxY - minY));
    const ox = (W - (maxX - minX) * k) / 2, oy = top + (H - top - pad - (maxY - minY) * k) / 2;
    stage.style.height = `${H}px`;
    stage.classList.toggle('placing', mode === 'place');
    stage.innerHTML = screens.map((s, i) => `<div class="mon-box${s.primary ? ' main' : ''}${s.virtual ? ' virt' : ''}${open === s.connector ? ' sel' : ''}" data-b="${i}" aria-label="${esc(s.name)}"
      style="left:${ox + (s.x - minX) * k}px;top:${oy + (s.y - minY) * k}px;width:${s.w * k}px;height:${s.h * k}px">
      <small>${s.w}×${s.h}</small></div>
      <button class="btn mon-label${open === s.connector ? ' on' : ''}${s.virtual ? ' virt' : ''}" type="button" data-n="${i}" aria-expanded="${open === s.connector}"
        style="left:${ox + (s.x - minX) * k + s.w * k / 2}px;top:${oy + (s.y - minY) * k - 4}px">${esc(s.name)}${s.primary ? ' ★' : ''}</button>`).join('');
    stage.querySelectorAll('[data-n]').forEach((b) => b.addEventListener('click', () => {
      const c = screens[+b.dataset.n].connector;
      open = open === c ? null : c;
      draw();
    }));
    const lab = (el) => stage.querySelector(`[data-n="${el.dataset.b}"]`);
    const os = open && screens.find((x) => x.connector === open);
    if (os) {
      stage.insertAdjacentHTML('beforeend', popHtml());
      const pop = stage.querySelector('.mon-pop');
      const cx = ox + (os.x - minX) * k + os.w * k / 2;
      pop.style.left = `${Math.max(8, Math.min(W - pop.offsetWidth - 8, cx - pop.offsetWidth / 2))}px`;
      pop.style.top = `${Math.max(4, oy + (os.y - minY) * k + 4)}px`;
      wirePop(pop);
    }
    if (mode === 'place') {
      drawWindows(stage, { k, ox, oy, minX, minY });
      stage.querySelectorAll('.mon-box:not(.virt)').forEach((el) => el.addEventListener('click', () => {
        const app = apps.find((x) => x.id === pick);
        if (app) launchOn(app, screens[+el.dataset.b]);
      }));
      return;
    }
    if (!canArrange() || busy) return;
    stage.querySelectorAll('.mon-box:not(.virt)').forEach((el) => {
      const s = screens[+el.dataset.b];
      el.addEventListener('pointerdown', (e) => {
        e.preventDefault();
        el.setPointerCapture(e.pointerId);
        const start = { px: e.clientX, py: e.clientY, x: s.x, y: s.y };
        el.classList.add('drag');
        const move = (ev) => {
          s.x = Math.round(start.x + (ev.clientX - start.px) / k);
          s.y = Math.round(start.y + (ev.clientY - start.py) / k);
          el.style.left = `${ox + (s.x - minX) * k}px`;
          el.style.top = `${oy + (s.y - minY) * k}px`;
          const l = lab(el);
          if (l) { l.style.left = `${ox + (s.x - minX) * k + s.w * k / 2}px`; l.style.top = `${oy + (s.y - minY) * k - 4}px`; }
        };
        const up = () => {
          el.removeEventListener('pointermove', move);
          el.removeEventListener('pointerup', up);
          el.removeEventListener('pointercancel', up);
          Object.assign(s, MonLayout.snap(s, screens.filter((x) => x !== s)));
          if (s.x !== start.x || s.y !== start.y) dirty = true;
          draw();
        };
        el.addEventListener('pointermove', move);
        el.addEventListener('pointerup', up);
        el.addEventListener('pointercancel', up);
      });
    });
  }

  async function applyLayout() {
    const edit = MonLayout.normalise(screens.filter((s) => !s.virtual));
    busy = true; err = ''; draw();
    let r;
    try {
      r = await deckCall('display.arrange', MonLayout.params(edit), { title: 'Change the monitor layout?', text: 'The PC\'s screens will change. You\'ll get a few seconds to keep it, or it goes back.', ok: 'Try it' });
    } catch (e) { err = e.message; }
    busy = false;
    if (!r) { draw(); return; }
    await keepSheet(r.revert_after_s || 15);
    await load();
  }

  /** "Keep these settings?" with a countdown; the PC reverts on its own too. */
  function keepSheet(secs) {
    return new Promise((done) => {
      let left = secs, settled = false;
      const sh = openSheet(`<h3>Keep these settings?</h3><p class="deck-p">Going back in <b data-left>${left}</b> s.</p>
        <div class="row"><button class="btn primary" type="button" data-keep>Keep</button><button class="btn" type="button" data-undo>Undo</button></div>`, { dismiss: false });
      const finish = async (keep) => {
        if (settled) return;
        settled = true;
        clearInterval(t);
        closeSheet();
        if (keep !== null) {
          try { await deckCall(keep ? 'display.keep' : 'display.revert'); toast(keep ? 'Layout kept.' : 'Layout undone.'); } catch (e) { toast(e.message, true); }
        } else toast('Layout not kept: back to how it was.');
        done();
      };
      const t = setInterval(() => {
        left -= 1;
        const el = sh && sh.querySelector('[data-left]');
        if (el) el.textContent = String(Math.max(0, left));
        if (left <= 0) finish(null); // the PC reverts by itself
      }, 1000);
      if (!sh) { finish(false); return; }
      sh.querySelector('[data-keep]').addEventListener('click', () => finish(true));
      sh.querySelector('[data-undo]').addEventListener('click', () => finish(false));
    });
  }

  load();
  loadApps();
  loadWindows();
  winTimer = setInterval(() => { if (mode === 'place') loadWindows(); }, 4000);
  return () => { clearInterval(winTimer); sec.innerHTML = ''; };
}

if (typeof deckPage === 'function') {
  deckPage({ id: 'monitors', label: 'Monitors', parent: 'displays', cap: 'display.monitors', showUnsupported: true, order: 0,
    render(sec) {
      const cap = deckCap('display.monitors') || {};
      if (cap.status === 'unsupported') {
        sec.innerHTML = `<div class="card deck-card deck-wide"><b class="c-title">Monitors</b><p class="deck-err">${esc(cap.note || 'This PC can\'t show its monitors here.')}</p></div>`;
        return null;
      }
      return deckMonitorsPage(sec);
    } });
}

if (typeof module !== 'undefined') module.exports = { MonLayout, monScreens };
