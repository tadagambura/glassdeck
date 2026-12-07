/* Displays › Monitors: the PC's real monitors (display.monitors) and their
   arrangement. Changing it is a trial (display.arrange): the PC puts the
   old layout back after revert_after_s unless this deck says Keep
   (display.keep), like GNOME's own "Keep changes?". Arranging needs the
   display.configure scope, which the owner grants on the PC.
   Layouts (beside the apps) saves the arrangement by name on the PC and
   switches to a saved one, with the same trial.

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

  /** The arrangement as big as it goes in W×H px, centred, with a little gap
      between screens so each reads as its own: {k, rects}, k in px per
      layout unit. */
  fit(screens, W, H, pad = 8, gap = 10) {
    const minX = Math.min(...screens.map((s) => s.x)), minY = Math.min(...screens.map((s) => s.y));
    const maxX = Math.max(...screens.map((s) => s.x + s.w)), maxY = Math.max(...screens.map((s) => s.y + s.h));
    const gx = (s) => screens.filter((o) => o !== s && o.x + o.w <= s.x).length;
    const gy = (s) => screens.filter((o) => o !== s && o.y + o.h <= s.y).length;
    const nx = Math.max(0, ...screens.map(gx)), ny = Math.max(0, ...screens.map(gy));
    const k = Math.min((W - 2 * pad - nx * gap) / Math.max(1, maxX - minX), (H - 2 * pad - ny * gap) / Math.max(1, maxY - minY));
    const ox = (W - (maxX - minX) * k - nx * gap) / 2, oy = (H - (maxY - minY) * k - ny * gap) / 2;
    return { k, rects: screens.map((s, i) => ({ s, i, k, l: ox + (s.x - minX) * k + gx(s) * gap, t: oy + (s.y - minY) * k + gy(s) * gap, w: s.w * k, h: s.h * k })) };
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

  /** Whether two display.monitors results have the same layout, in any order. */
  same(a, b) {
    const key = (d) => JSON.stringify((d.logical || []).map((l) => JSON.stringify([l.monitors.map((m) => [m.connector, m.mode]), l.x, l.y, l.scale, l.transform, l.primary])).sort());
    return key(a) === key(b);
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

/** Where a dragged window lands on a screen, as in the first GlassDeck's
    Displays page: top edge = full screen, sides = halves, corners =
    quarters, anywhere else = moved there with its own size. A portrait
    screen splits top and bottom instead. fx, fy: the pointer, 0..1 of the
    screen. */
const WinZones = {
  BOX: {
    full: [0, 0, 1, 1, 'Full screen'], left: [0, 0, 0.5, 1, 'Left half'], right: [0.5, 0, 0.5, 1, 'Right half'],
    top: [0, 0, 1, 0.5, 'Top half'], bottom: [0, 0.5, 1, 0.5, 'Bottom half'],
    tl: [0, 0, 0.5, 0.5, 'Top-left quarter'], tr: [0.5, 0, 0.5, 0.5, 'Top-right quarter'],
    bl: [0, 0.5, 0.5, 0.5, 'Bottom-left quarter'], br: [0.5, 0.5, 0.5, 0.5, 'Bottom-right quarter'],
  },
  at(fx, fy, portrait) {
    if (portrait) {
      if (fy < 0.1) return 'full';
      if (fy < 0.38) return 'top';
      if (fy > 0.62) return 'bottom';
      return 'move';
    }
    const L = fx < 0.18, R = fx > 0.82;
    if (L && fy < 0.25) return 'tl';
    if (R && fy < 0.25) return 'tr';
    if (L && fy > 0.75) return 'bl';
    if (R && fy > 0.75) return 'br';
    if (L) return 'left';
    if (R) return 'right';
    if (fy < 0.14) return 'full';
    return 'move';
  },
  /** [x, y, w, h, label] in 0..1 of the screen, for the drop preview. For
      move: the window's own size (70% if it was maximized), centred on the
      pointer and kept on the screen. */
  box(zone, fx, fy, win, screen) {
    if (WinZones.BOX[zone]) return WinZones.BOX[zone];
    const bw = Math.min(1, win.maximized ? 0.7 : win.width / screen.w), bh = Math.min(1, win.maximized ? 0.7 : win.height / screen.h);
    return [Math.max(0, Math.min(1 - bw, fx - bw / 2)), Math.max(0, Math.min(1 - bh, fy - bh / 2)), bw, bh, 'Move here'];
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
  let open = null, apps = [], appsErr = '', pick = null, wins = [], winTimer = null, trialTimer = null, follow = 0;
  // A window or label is pressed, or a window's menu is open: redrawing then
  // would pull the DOM out from under the finger, so it waits (redraw).
  let held = false, pendingDraw = false, noSnap = false;
  const redraw = () => { if (held) { pendingDraw = true; return; } pendingDraw = false; draw(); };
  const release = () => { held = false; if (pendingDraw) redraw(); };
  const icons = new Map(); // app id -> object URL, null (none), or 'loading'
  const winOps = () => ((deckCap('apps.windows') || {}).operations || []);
  // noSnap: the PC lists arrange_window but its window extension is older
  const canSnap = () => winOps().includes('arrange_window') && !noSnap;
  const scopes = () => ((DECK.hello && DECK.hello.device && DECK.hello.device.scopes) || []);
  const canArrange = () => data && data.can_change && scopes().includes('display.configure');
  const canSaveLayouts = () => canArrange() && ((deckCap('display.monitors') || {}).operations || []).includes('apply_profile');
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
      follow = data.pending ? 15 : 0;
    } catch (e) { err = e.message; }
    // a trial this page isn't asking about (another deck's, or the answer got
    // lost): show how it ends, also if a read fails on the way
    clearTimeout(trialTimer);
    if (follow > 0 && !busy) { follow -= 1; trialTimer = setTimeout(() => { if (!busy && !dirty) load(); }, 2000); }
    redraw();
  }

  function draw() {
    if (!sec.isConnected) return;
    if (!data) {
      sec.innerHTML = `<div class="card deck-card deck-wide"><b class="c-title">Monitors</b><p class="deck-p">${esc(err || 'Reading the monitors…')}</p></div>`;
      return;
    }
    sec.innerHTML = `
      <div class="card deck-card deck-wide mon-card-main">
        <div class="mon-bar"><div class="mon-apps" data-noswipe>${apps.length ? apps.map((x, i) => `<button class="btn mon-app${pick === x.id ? ' on' : ''}" type="button" data-a="${i}">${appIcon(x.id, x.name)}${esc(x.name)}${x.running ? ' <i class="mon-dot" title="running"></i>' : ''}</button>`).join('') : `<span class="c-sub">${esc(appsErr || 'Reading your apps…')}</span>`}</div>
        ${canSaveLayouts() ? `<button class="btn mon-layouts" type="button" data-layouts ${busy ? 'disabled' : ''}>${SVG.monitor}Layouts</button>` : ''}</div>
        <div class="mon-main" data-main><div class="mon-stage" data-stage data-noswipe></div>
        ${wins.length ? `<div class="mon-foot">${dropsHtml()}<div class="mon-tray" data-tray data-noswipe><span class="mon-tray-l">Minimised</span></div></div>` : ''}</div>
        ${err ? `<p class="deck-err">${esc(err)}</p>` : ''}
        ${dirty ? `<div class="row mon-actions">
          <button class="btn primary" type="button" data-apply ${canArrange() && !busy ? '' : 'disabled'}>Apply</button>
          <button class="btn" type="button" data-reset ${busy ? 'disabled' : ''}>Reset</button>
          <span class="hint">You get ${data.revert_after_s || 15} s to keep it, or it goes back by itself.</span>
        </div>` : ''}
      </div>`;
    drawStage();
    sec.querySelectorAll('[data-a]').forEach((b) => wireApp(b, apps[+b.dataset.a]));
    const layouts = sec.querySelector('[data-layouts]');
    if (layouts) layouts.addEventListener('click', layoutsMenu);
    const apply = sec.querySelector('[data-apply]');
    if (apply) apply.addEventListener('click', applyLayout);
    const reset = sec.querySelector('[data-reset]');
    if (reset) reset.addEventListener('click', load);
  }

  /** Bottom left, outside the screens: drop a window on one to minimise or
      close it. Only what this PC can do. */
  function dropsHtml() {
    const ops = winOps();
    return (ops.includes('window_action') ? `<div class="mon-drop" data-drop="minimize">${SVG.remove}<span>Minimise</span></div>` : '')
      + (ops.includes('close_window') ? `<div class="mon-drop" data-drop="close">${SVG.close}<span>Close</span></div>` : '');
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
      ${dis ? `<span class="hint">${esc(why0())}</span>` : ''}
    </div>`;
  }
  const why0 = () => (!data.can_change ? 'GNOME doesn\'t let GlassDeck change monitors.'
    : `Changing monitors needs permission. On the PC: glassdeck devices grant "${(DECK.hello.device || {}).name || 'this deck'}" display.configure`);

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
      draw();
    }));
  }

  /** An app chip: drag it onto a screen, or tap it and then tap a screen. */
  function wireApp(b, app) {
    b.addEventListener('pointerdown', (e) => {
      if (e.button > 0 || held) return;
      const sx = e.clientX, sy = e.clientY;
      let ghost = null, done = false;
      try { b.setPointerCapture(e.pointerId); } catch (err) { /* a pointer the browser no longer tracks */ }
      // held: the 4 s window poll would otherwise redraw the chip away
      // mid-drag, and its pointerup (and the launch) would never come
      held = true;
      const over = (ev) => {
        const el = document.elementFromPoint(ev.clientX, ev.clientY);
        // a screen's name lies on top of it
        const label = el && el.closest('.mon-label:not(.virt)');
        return label ? sec.querySelector(`.mon-box[data-b="${label.dataset.n}"]`) : el && el.closest('.mon-box:not(.virt)');
      };
      const move = (ev) => {
        if (!ghost && Math.hypot(ev.clientX - sx, ev.clientY - sy) < 8) return;
        if (!ghost) { ghost = document.createElement('div'); ghost.className = 'mon-ghost'; ghost.textContent = app.name; document.body.appendChild(ghost); }
        ghost.style.left = `${ev.clientX}px`; ghost.style.top = `${ev.clientY}px`;
        sec.querySelectorAll('.mon-box').forEach((x) => x.classList.toggle('drop', x === over(ev)));
      };
      // pointerup, pointercancel or lostpointercapture, whichever comes first
      const up = (ev) => {
        if (done) return;
        done = true;
        b.removeEventListener('pointermove', move); b.removeEventListener('pointerup', up);
        b.removeEventListener('pointercancel', up); b.removeEventListener('lostpointercapture', up);
        if (ghost) ghost.remove();
        sec.querySelectorAll('.mon-box').forEach((x) => x.classList.remove('drop'));
        // decided before release(): a waiting redraw replaces the boxes
        const ok = ev.type === 'pointerup';
        const box = ok && ghost ? over(ev) : null;
        const s = box ? screens[+box.dataset.b] : null;
        release();
        if (!ok) { redraw(); return; }
        if (!ghost) { pick = pick === app.id ? null : app.id; draw(); return; }
        if (s) launchOn(app, s);
      };
      b.addEventListener('pointermove', move); b.addEventListener('pointerup', up);
      b.addEventListener('pointercancel', up); b.addEventListener('lostpointercapture', up);
    });
  }

  async function launchOn(app, s) {
    pick = null;
    try {
      await deckCall('apps.launch', { id: app.id, monitor: s.connector });
      toast(`Opening ${app.name} on ${s.name}`);
      setTimeout(loadApps, 2500);
    } catch (e) { toast(typeof deckErrText === 'function' ? deckErrText(e) : e.message, true); }
    redraw();
  }

  /** An app's icon from the PC (apps.icon_token), cached; a letter until it
      arrives or if it has none. */
  function appIcon(id, name, cls = 'mon-ic') {
    const url = id ? icons.get(id) : null;
    if (url && url !== 'loading') return `<img class="${cls}" src="${url}" alt="" draggable="false">`;
    if (id && !icons.has(id) && deckCap('apps.icons')) {
      icons.set(id, 'loading');
      deckCall('apps.icon_token', { id, size: 96 }).then(deckBlobUrl, () => null).then((u) => {
        icons.set(id, u || null);
        if (u) redraw();
      });
    }
    return deckLetter(name, `${cls} dk-letter`);
  }

  const winName = (w) => w.app_name || w.title || 'Window';

  /** Open windows inside their own screens, at their real place and size,
      bottom to top (the PC lists them in stacking order). */
  function drawWindows(stage, rects) {
    for (const r of rects) {
      if (r.s.virtual) continue;
      const box = stage.querySelector(`.mon-box[data-b="${r.i}"]`);
      const layer = document.createElement('div');
      layer.className = 'mon-wins';
      box.appendChild(layer);
      const name = stage.querySelector(`.mon-label[data-n="${r.i}"]`);
      const nameL = r.w - name.offsetWidth, nameH = name.offsetHeight;
      const mine = wins.filter((w) => !w.minimized && w.connector === r.s.connector);
      for (const w of mine) {
        const k = r.k;
        let l = (w.x - r.s.x) * k, t = (w.y - r.s.y) * k;
        let ww = w.width * k, wh = w.height * k;
        if (w.maximized) { l = 0; t = 0; ww = r.w; wh = r.h; }
        l = Math.max(0, Math.min(l, r.w - 28)); t = Math.max(0, Math.min(t, r.h - 22));
        ww = Math.max(28, Math.min(ww, r.w - l)); wh = Math.max(22, Math.min(wh, r.h - t));
        const el = document.createElement('div');
        el.className = `mon-win${w.focused ? ' focus' : ''}${w.maximized ? ' max' : ''}${ww < 120 || wh < 60 ? ' tiny' : ''}`;
        el.dataset.w = w.id;
        el.title = w.title;
        Object.assign(el.style, { left: `${l}px`, top: `${t}px`, width: `${ww}px`, height: `${wh}px` });
        el.innerHTML = `<div class="mon-win-bar">${appIcon(w.app_id, winName(w))}<span>${esc(w.title || winName(w))}</span></div>`;
        layer.appendChild(el);
        // its title stops short of the screen's name in the corner
        if (t < nameH - 8 && l + ww > nameL) el.firstElementChild.style.paddingRight = `${Math.max(8, Math.min(ww - 40, l + ww - nameL))}px`;
        wireWindow(el, w, stage, rects);
      }
    }
    const tray = sec.querySelector('[data-tray]');
    if (!tray) return;
    const mins = wins.filter((w) => w.minimized);
    tray.insertAdjacentHTML('beforeend', mins.length ? '' : '<span class="mon-tray-none">Nothing minimised</span>');
    for (const w of mins) {
      const c = document.createElement('div');
      c.className = 'mon-chip';
      c.dataset.w = w.id;
      c.title = w.title;
      c.innerHTML = `${appIcon(w.app_id, winName(w))}<span>${esc(w.title || winName(w))}</span>`;
      tray.appendChild(c);
      wireWindow(c, w, stage, rects);
    }
  }

  /** Tap: bring to the front. Hold: the window's menu. Drag: onto any
      screen, with the zone it'll fill shown under the finger, or onto
      Minimise or Close. */
  function wireWindow(el, w, stage, rects) {
    el.addEventListener('contextmenu', (e) => e.preventDefault());
    el.addEventListener('pointerdown', (e) => {
      if (e.button > 0 || held) return;
      e.preventDefault(); e.stopPropagation();
      try { el.setPointerCapture(e.pointerId); } catch (err) { /* */ }
      held = true;
      const st = { sx: e.clientX, sy: e.clientY, started: false, long: false, ghost: null, target: null, done: false };
      el.classList.add('pressed');
      st.timer = setTimeout(() => {
        if (st.started || st.done || !el.isConnected) return;
        st.long = true;
        if (typeof haptic === 'function') haptic(22);
        el.classList.remove('pressed');
        windowMenu(el, w);
      }, 520);
      const clear = () => stage.querySelectorAll('.mon-box').forEach((b) => { b.classList.remove('drop'); const z = b.querySelector('.mon-zone'); if (z) z.remove(); });
      const within = (ev, b) => ev.clientX >= b.left && ev.clientX <= b.right && ev.clientY >= b.top && ev.clientY <= b.bottom;
      // a window that's already minimised can only be closed
      const drops = [...sec.querySelectorAll('[data-drop]')].filter((d) => !(w.minimized && d.dataset.drop === 'minimize'));
      const move = (ev) => {
        if (st.long) return;
        if (!st.started) {
          if (Math.hypot(ev.clientX - st.sx, ev.clientY - st.sy) < 8) return;
          st.started = true; clearTimeout(st.timer);
          if (typeof haptic === 'function') haptic(10);
          const r = el.getBoundingClientRect();
          st.gw = Math.min(Math.max(r.width, 110), 220); st.gh = Math.min(Math.max(r.height, 70), 140);
          st.ghost = document.createElement('div');
          st.ghost.className = 'mon-win mon-ghostwin';
          st.ghost.innerHTML = `<div class="mon-win-bar">${appIcon(w.app_id, winName(w))}<span>${esc(w.title || winName(w))}</span></div>`;
          Object.assign(st.ghost.style, { width: `${st.gw}px`, height: `${st.gh}px` });
          document.body.appendChild(st.ghost);
          el.classList.add('drag');
          drops.forEach((d) => d.classList.add('ready'));
        }
        const drop = drops.find((d) => within(ev, d.getBoundingClientRect()));
        let gx = ev.clientX - st.gw / 2, gy = ev.clientY - st.gh / 2;
        if (drop) { // the window sits beside or above Minimise and Close, not on top
          const d = drop.getBoundingClientRect();
          if (drop.closest('.mon-side')) { gx = d.right + 10; gy = Math.min(gy, window.innerHeight - st.gh - 10); } else gy = d.top - st.gh - 10;
        }
        st.ghost.style.transform = `translate(${gx}px, ${gy}px)`;
        clear();
        drops.forEach((d) => d.classList.toggle('over', d === drop));
        const was = st.target;
        st.target = null;
        if (drop) {
          st.target = { op: drop.dataset.drop };
          st.zone = null;
          if ((!was || was.op !== st.target.op) && typeof haptic === 'function') haptic(10);
          return;
        }
        const hit = rects.find((r) => {
          if (r.s.virtual) return false;
          return within(ev, stage.querySelector(`.mon-box[data-b="${r.i}"]`).getBoundingClientRect());
        });
        if (!hit) return;
        const boxEl = stage.querySelector(`.mon-box[data-b="${hit.i}"]`);
        const b = boxEl.getBoundingClientRect();
        const fx = (ev.clientX - b.left) / b.width, fy = (ev.clientY - b.top) / b.height;
        const zone = canSnap() ? WinZones.at(fx, fy, hit.s.h > hit.s.w) : 'move';
        if (st.zone !== zone && typeof haptic === 'function') haptic(5);
        st.zone = zone;
        st.target = { s: hit.s, zone, fx, fy };
        boxEl.classList.add('drop');
        const z = WinZones.box(zone, fx, fy, w, hit.s);
        boxEl.insertAdjacentHTML('beforeend', `<div class="mon-zone" style="left:${z[0] * 100}%;top:${z[1] * 100}%;width:${z[2] * 100}%;height:${z[3] * 100}%"><span>${esc(z[4])}</span></div>`);
      };
      // pointerup, pointercancel, or lostpointercapture when a redraw took
      // the element away mid-press; whichever comes first
      const up = (ev) => {
        if (st.done) return;
        st.done = true;
        el.removeEventListener('pointermove', move); el.removeEventListener('pointerup', up);
        el.removeEventListener('pointercancel', up); el.removeEventListener('lostpointercapture', up);
        clearTimeout(st.timer);
        el.classList.remove('pressed', 'drag');
        if (st.ghost) st.ghost.remove();
        clear();
        drops.forEach((d) => d.classList.remove('ready', 'over'));
        if (st.long) return; // the menu owns `held` now
        // decided before release(): a redraw that waited for this press runs
        // inside it and takes `el` away, which used to lose the tap or drop
        const ok = ev.type === 'pointerup' && el.isConnected;
        release();
        if (!ok) { redraw(); return; }
        if (!st.started) { winOp(w, 'focus'); return; }
        if (!st.target) { redraw(); return; }
        if (st.target.op) winOp(w, st.target.op);
        else placeWindow(w, st.target);
      };
      el.addEventListener('pointermove', move); el.addEventListener('pointerup', up);
      el.addEventListener('pointercancel', up); el.addEventListener('lostpointercapture', up);
    });
  }

  async function placeWindow(w, t) {
    try {
      let snapped = false;
      if (canSnap()) {
        try {
          await deckCall('apps.arrange_window', { id: w.id, monitor: t.s.connector, zone: t.zone, fx: +t.fx.toFixed(4), fy: +t.fy.toFixed(4) });
          snapped = true;
        } catch (e) {
          // the agent knows arrange_window but the PC's window extension is
          // older (not reloaded yet): move it the old way from now on
          if (e.code !== GD.CODES.unsupported) throw e;
          noSnap = true;
        }
      }
      if (!snapped) {
        // an older PC: top-left corner as a fraction of the free room
        const z = WinZones.box('move', t.fx, t.fy, w, t.s);
        const fx = z[2] >= 1 ? 0 : z[0] / (1 - z[2]), fy = z[3] >= 1 ? 0 : z[1] / (1 - z[3]);
        await deckCall('apps.move_window', { id: w.id, monitor: t.s.connector, fx: +fx.toFixed(4), fy: +fy.toFixed(4) });
      }
      if (t.s.connector !== w.connector || w.minimized) toast(`${winName(w)} → ${t.s.name}`);
    } catch (err) { toast(typeof deckErrText === 'function' ? deckErrText(err) : err.message, true); }
    refreshSoon();
  }

  async function winOp(w, op) {
    try {
      if (op === 'close') await deckCall('apps.close_window', { id: w.id });
      else if (winOps().includes('window_action')) await deckCall('apps.window_action', { id: w.id, action: op });
      else if (op === 'focus' && w.connector) await deckCall('apps.move_window', { id: w.id, monitor: w.connector, fx: -1, fy: -1 });
      else return;
      if (op === 'close') toast(`Asked ${winName(w)} to close. Unsaved work asks on the PC.`);
      if (op === 'minimize') toast(`Minimised ${winName(w)}`);
    } catch (err) { toast(typeof deckErrText === 'function' ? deckErrText(err) : err.message, true); }
    refreshSoon();
  }

  function refreshSoon() {
    redraw();
    setTimeout(loadWindows, 350);
    setTimeout(loadWindows, 1500);
  }

  function windowMenu(el, w) {
    const here = screens.find((s) => s.connector === w.connector) || {};
    const zone = (z, s = here) => () => placeWindow(w, { s, zone: z, fx: 0.5, fy: 0.5 });
    const portrait = here.h > here.w;
    const snap = canSnap();
    const halves = portrait
      ? [{ label: 'Top half', action: zone('top') }, { label: 'Bottom half', action: zone('bottom') }, { label: 'Left half', action: zone('left') }, { label: 'Right half', action: zone('right') }]
      : [{ label: 'Left half', action: zone('left') }, { label: 'Right half', action: zone('right') }, { label: 'Top half', action: zone('top') }, { label: 'Bottom half', action: zone('bottom') }];
    const others = screens.filter((s) => !s.virtual && s.connector !== w.connector);
    const acts = winOps().includes('window_action');
    let watch = null, finished = false;
    const done = () => { if (finished) return; finished = true; if (watch) watch.disconnect(); release(); redraw(); };
    const wrap = (it) => it && it !== '-' ? Object.assign({}, it, it.action ? { action: () => { done(); it.action(); } } : {}, it.sub ? { sub: () => it.sub().map(wrap) } : {}) : it;
    const items = [
      { label: w.minimized ? 'Restore' : 'Bring to front', icon: 'open', action: () => winOp(w, 'focus') },
      snap ? { label: 'Full screen', icon: 'monitor', action: zone('full') } : null,
      snap ? { label: 'Snap', sub: () => halves.concat(['-', { label: 'Top-left quarter', action: zone('tl') }, { label: 'Top-right quarter', action: zone('tr') },
        { label: 'Bottom-left quarter', action: zone('bl') }, { label: 'Bottom-right quarter', action: zone('br') }]) } : null,
      others.length ? { label: 'Move to screen', sub: () => others.map((o) => ({ label: o.name, icon: 'monitor', action: () => placeWindow(w, { s: o, zone: snap ? (w.maximized ? 'full' : 'move') : 'move', fx: 0.5, fy: 0.5 }) })) } : null,
      acts ? '-' : null,
      acts && !w.minimized ? { label: 'Minimise', icon: 'remove', action: () => winOp(w, 'minimize') } : null,
      winOps().includes('close_window') ? { label: 'Close window', icon: 'close', danger: true, action: () => winOp(w, 'close') } : null,
    ].map(wrap);
    openMenu(el, `${appIcon(w.app_id, winName(w))}<div><b>${esc(w.title || winName(w))}</b><span>${esc(winName(w))} · ${esc(here.name || '')}</span></div>`, items);
    // the scrim closes the menu without an item: let presses and redraws
    // back in the moment it hides (a 300 ms poll dropped a quick next tap)
    const scrim = document.getElementById('scrim');
    if (!scrim || scrim.hidden) { done(); return; }
    watch = new MutationObserver(() => { if (scrim.hidden) done(); });
    watch.observe(scrim, { attributes: true, attributeFilter: ['hidden'] });
  }

  async function loadWindows() {
    const cap = deckCap('apps.windows');
    if (!cap || cap.status === 'unsupported' || !scopes().includes('apps.windows')) { wins = []; return; }
    try { wins = (await deckCall('apps.windows')).windows || []; } catch (e) { wins = []; }
    redraw();
  }

  async function loadApps() {
    if (!deckCap('apps.launch')) { appsErr = 'This PC can\'t open apps from the deck.'; return; }
    try {
      const r = await deckCall('apps.list');
      apps = (r.apps || []).slice().sort((x, y) => (y.running ? 1 : 0) - (x.running ? 1 : 0) || x.name.localeCompare(y.name));
      appsErr = '';
    } catch (e) { appsErr = e.message; }
    redraw();
  }

  function drawStage() {
    const stage = sec.querySelector('[data-stage]');
    // as big as the page allows, down to the bottom of the screen. Minimise,
    // Close and the tray go under the screens or in a column on their left,
    // whichever leaves the screens bigger (a portrait one needs the height).
    const main = sec.querySelector('[data-main]'), foot = sec.querySelector('.mon-foot');
    const fullW = stage.clientWidth || 800;
    const fullH = window.innerHeight - stage.getBoundingClientRect().top - 30 - (dirty ? 60 : 0);
    const SIDE = 132 + 8, ROW = 54 + 8; // .mon-foot and its gap, in deck.css
    let W = fullW, H = Math.max(300, Math.round(fullH - (foot ? ROW : 0)));
    let fit = MonLayout.fit(screens, W, H);
    if (foot) {
      const sideH = Math.max(300, Math.round(fullH));
      const side = MonLayout.fit(screens, fullW - SIDE, sideH);
      if (side.k > fit.k * 1.03) { W = fullW - SIDE; H = sideH; fit = side; main.classList.add('mon-side'); }
    }
    const rects = fit.rects;
    stage.style.height = `${H}px`;
    stage.innerHTML = rects.map(({ s, i, l, t, w, h }) => `<div class="mon-box${s.primary ? ' main' : ''}${s.virtual ? ' virt' : ''}${open === s.connector ? ' sel' : ''}" data-b="${i}" aria-label="${esc(s.name)}"
      style="left:${l}px;top:${t}px;width:${w}px;height:${h}px">
      <small>${s.w}×${s.h}</small></div>
      <button class="mon-label${open === s.connector ? ' on' : ''}${s.virtual ? ' virt' : ''}" type="button" data-n="${i}" aria-expanded="${open === s.connector}"
        style="left:${l + w}px;top:${t}px;max-width:${Math.max(44, w * 0.6)}px"><span>${esc(s.name)}${s.primary ? ' ★' : ''}</span></button>`).join('');
    stage.querySelectorAll('[data-n]').forEach((b) => wireLabel(b, rects[+b.dataset.n], stage));
    const os = open && screens.find((x) => x.connector === open);
    if (os) {
      stage.insertAdjacentHTML('beforeend', popHtml());
      const pop = stage.querySelector('.mon-pop');
      const or = rects.find((r) => r.s === os);
      const cx = or.l + or.w / 2;
      pop.style.left = `${Math.max(8, Math.min(W - pop.offsetWidth - 8, cx - pop.offsetWidth / 2))}px`;
      pop.style.top = `${Math.max(4, Math.min(H - pop.offsetHeight - 6, or.t + 40))}px`; // under the name if it fits
      wirePop(pop);
    }
    drawWindows(stage, rects);
    stage.querySelectorAll('.mon-box:not(.virt)').forEach((el) => el.addEventListener('click', (e) => {
      if (e.target.closest('.mon-win, .mon-chip, .mon-label, .mon-pop')) return;
      const app = apps.find((x) => x.id === pick);
      if (app) launchOn(app, screens[+el.dataset.b]);
    }));
  }

  /** A screen's name: tap for its settings, drag to move the screen (it
      snaps to the others; Apply makes it real). */
  function wireLabel(b, r, stage) {
    const s = r.s;
    const box = stage.querySelector(`.mon-box[data-b="${r.i}"]`);
    b.addEventListener('pointerdown', (e) => {
      if (e.button > 0 || held) return;
      e.preventDefault();
      try { b.setPointerCapture(e.pointerId); } catch (err) { /* */ }
      held = true;
      const sx = e.clientX, sy = e.clientY, l0 = box.offsetLeft, t0 = box.offsetTop, bl = b.offsetLeft, bt = b.offsetTop;
      let moved = false, done = false;
      const can = !s.virtual && canArrange() && !busy;
      const move = (ev) => {
        const dx = ev.clientX - sx, dy = ev.clientY - sy;
        if (!moved && Math.hypot(dx, dy) < 8) return;
        moved = true;
        if (!can) return;
        box.classList.add('drag');
        box.style.left = `${l0 + dx}px`; box.style.top = `${t0 + dy}px`;
        b.style.left = `${bl + dx}px`; b.style.top = `${bt + dy}px`;
      };
      const up = (ev) => {
        if (done) return;
        done = true;
        b.removeEventListener('pointermove', move); b.removeEventListener('pointerup', up);
        b.removeEventListener('pointercancel', up); b.removeEventListener('lostpointercapture', up);
        held = false;
        pendingDraw = false; // the draw below covers it
        if (ev.type !== 'pointerup' || !b.isConnected) { draw(); return; }
        if (!moved) { open = open === s.connector ? null : s.connector; draw(); return; }
        if (!can) {
          toast(s.virtual ? 'GNOME places Extra Display screens itself.' : why0(), true);
          draw();
          return;
        }
        const nx = Math.round(s.x + (ev.clientX - sx) / r.k), ny = Math.round(s.y + (ev.clientY - sy) / r.k);
        const was = { x: s.x, y: s.y };
        Object.assign(s, { x: nx, y: ny });
        Object.assign(s, MonLayout.snap(s, screens.filter((x) => x !== s)));
        if (s.x !== was.x || s.y !== was.y) dirty = true;
        draw();
      };
      b.addEventListener('pointermove', move); b.addEventListener('pointerup', up);
      b.addEventListener('pointercancel', up); b.addEventListener('lostpointercapture', up);
    });
  }

  /** `p`, or an error after `ms`: a vanished PC can take minutes to fail. */
  const within = (ms, p) => Promise.race([p, new Promise((_, no) => { setTimeout(() => no(new GdError({ kind: 'timeout', message: 'The PC doesn\'t answer.' })), ms); })]);

  async function applyLayout() {
    const edit = MonLayout.normalise(screens.filter((s) => !s.virtual));
    await tryLayout('display.arrange', MonLayout.params(edit));
  }

  /** The saved layouts (the one that's on is ticked), Save and Delete. */
  async function layoutsMenu() {
    let list;
    try { list = (await deckCall('display.profiles')).profiles; } catch (e) { toast(deckErrText(e), true); return; }
    const b = sec.querySelector('[data-layouts]');
    if (!b || busy || held) return; // the page or the moment has gone
    openMenu(b, '', [
      ...list.map((p) => (p.missing.length ? { label: `${p.name} (${p.missing.join(', ')} not connected)`, disabled: true }
        : { label: p.name, icon: p.current ? 'check' : '', action: () => switchLayout(p) })),
      list.length ? '-' : null,
      { label: 'Save this layout', action: () => (dirty ? toast('Apply or reset your change first.', true) : saveLayoutSheet(list)) },
      list.length ? { label: 'Delete a layout', sub: () => list.map((p) => ({ label: p.name, icon: 'trash', danger: true, action: () => deleteLayout(p) })) } : null,
    ]);
  }

  async function switchLayout(p) {
    if (p.current) { await load(); return; } // it's on: only drops a change that wasn't applied
    await tryLayout('display.apply_profile', { name: p.name });
  }

  function saveLayoutSheet(list) {
    const s = openSheet(`<h2>Save this layout</h2>
      <input type="text" maxlength="40" autocomplete="off" aria-label="Name" placeholder="Name" data-name>
      <div class="row"><button class="btn" type="button" data-save disabled>Save</button><button class="btn ghost" type="button" data-no>Cancel</button></div>`);
    const input = s.querySelector('[data-name]'), ok = s.querySelector('[data-save]');
    let sending = false;
    input.addEventListener('input', () => {
      const name = input.value.trim().toLowerCase();
      ok.disabled = !name;
      ok.textContent = list.some((p) => p.name.toLowerCase() === name) ? 'Replace' : 'Save';
    });
    const save = async () => {
      const name = input.value.trim();
      if (!name || sending) return;
      sending = true;
      try {
        await deckCall('display.save_profile', { name });
        if (input.isConnected) closeSheet();
        toast(`Saved “${name}”`);
      } catch (e) { toast(deckErrText(e), true); }
      sending = false;
    };
    ok.addEventListener('click', save);
    s.querySelector('[data-no]').addEventListener('click', closeSheet);
    input.addEventListener('keydown', (e) => { if (e.key === 'Enter') save(); });
    setTimeout(() => input.focus(), 250);
  }

  async function deleteLayout(p) {
    if (!(await confirmSheet(`Delete “${p.name}”?`, 'The monitors stay as they are.', 'Delete', true))) return;
    try { await deckCall('display.delete_profile', { name: p.name }); toast(`Deleted “${p.name}”`); } catch (e) { toast(deckErrText(e), true); }
  }

  /** Changes the layout for a trial (display.arrange or apply_profile) and sees it through:
      kept, undone or gone back by itself. */
  async function tryLayout(method, params) {
    if (busy) return;
    busy = true; redraw();
    let before, r, lost = false;
    try {
      before = await deckCall('display.monitors');
      r = await deckCall(method, params);
    } catch (e) {
      toast(deckErrText(e), true);
      // no answer, or GNOME froze: the layout may change yet, and then goes
      // back by itself. Refused outright: the change stays here to edit
      lost = e.kind !== 'rpc';
      if (e.code === GD.CODES.backend) {
        try { lost = (await within(10000, deckCall('display.monitors'))).pending; } catch (x) { lost = true; }
      }
      if (lost) { dirty = false; follow = 15; }
    }
    if (r) {
      load(); // the map shows what's on trial
      await keepSheet(r.revert_after_s || 15, before);
    }
    busy = false;
    if (r || lost) await load(); else redraw();
  }

  /** "Keep these settings?" with a countdown; the PC goes back on its own too.
      It only says the layout is kept or back once the PC says so. */
  function keepSheet(secs, before) {
    return new Promise((done) => {
      let left = secs, sending = false, over = false, maybeKept = false;
      const sh = openSheet(`<h3>Keep these settings?</h3><p class="deck-p" data-count>Going back in <b data-left>${left}</b> s.</p><p class="deck-err" data-why hidden></p>
        <div class="row"><button class="btn primary" type="button" data-keep>Keep</button><button class="btn" type="button" data-undo>Undo</button></div>`, { dismiss: false });
      const [count, num, why, keepB, undoB] = ['[data-count]', '[data-left]', '[data-why]', '[data-keep]', '[data-undo]'].map((q) => sh.querySelector(q));
      const buttons = (on) => { keepB.disabled = undoB.disabled = !on; };
      const close = (text) => { if (count.isConnected) closeSheet(); if (text) toast(text); done(); };
      const bad = (title, text) => {
        const s = openSheet(`<h3>${esc(title)}</h3><p class="deck-p">${esc(text)}</p><div class="row"><button class="btn" type="button" data-ok>OK</button></div>`, { dismiss: false });
        s.querySelector('[data-ok]').addEventListener('click', () => { closeSheet(); done(); });
      };
      /** Time's up, or the PC has no trial any more: look at what's there. */
      const look = async () => {
        if (over) return;
        over = true;
        clearInterval(t);
        buttons(false); why.hidden = true; count.textContent = 'Going back…';
        let now = null, e = null;
        for (const end = Date.now() + 12000; Date.now() < end;) {
          try { now = await within(end - Date.now(), deckCall('display.monitors')); e = null; if (!now.pending) break; } catch (x) { e = x; now = null; }
          await new Promise((r) => setTimeout(r, 500));
        }
        if (!now) bad('Can\'t tell if the layout went back', `${deckErrText(e)} The PC goes back by itself unless something stops it.`);
        else if (MonLayout.same(now, before)) close('Layout not kept: back to how it was.');
        else if (maybeKept) close('Layout kept.'); // only the answer to Keep got lost
        else bad('The layout didn\'t change back', now.pending ? 'GNOME isn\'t answering. The PC keeps trying.' : 'The PC couldn\'t put the old one back. Change it here, or in Settings on the PC.');
      };
      const settle = async (keep) => {
        if (sending || over) return;
        sending = true; buttons(false); why.hidden = true;
        try {
          await deckCall(keep ? 'display.keep' : 'display.revert');
          over = true;
          clearInterval(t);
          close(keep ? 'Layout kept.' : 'Layout undone.');
        } catch (e) {
          sending = false;
          if (keep && e.kind !== 'rpc') maybeKept = true;
          if (e.code === GD.CODES.not_found || left <= 0) { look(); return; }
          why.textContent = deckErrText(e); why.hidden = false; // the countdown goes on
          buttons(true);
        }
      };
      const t = setInterval(() => {
        left -= 1;
        num.textContent = String(Math.max(0, left));
        if (left <= 0 && !sending) look();
      }, 1000);
      keepB.addEventListener('click', () => settle(true));
      undoB.addEventListener('click', () => settle(false));
    });
  }

  load();
  loadApps();
  loadWindows();
  winTimer = setInterval(loadWindows, 4000);
  return () => { clearInterval(winTimer); clearTimeout(trialTimer); sec.innerHTML = ''; };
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

if (typeof module !== 'undefined') module.exports = { MonLayout, WinZones, monScreens };
