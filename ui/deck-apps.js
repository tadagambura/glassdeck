/* Apps: the PC's installed desktop apps, searchable, with their icons and
   which are running; a tap starts one. */
'use strict';

deckPage({ id: 'myapps', label: 'My Apps', parent: 'apps', icon: DECK_ICONS.apps, cap: 'apps.launch', order: 50, render: deckRenderApps });

// object URLs of fetched icons, per PC and app; kept while the deck runs
const DECK_APP_ICONS = new Map();

function deckRenderApps(sec) {
  let apps = [];
  let q = '';
  let onlyRunning = store.get('deckAppsRunning', false);
  let dead = false;
  const placeOk = (deckCap('apps.place') || {}).status === 'available' && (deckCap('display.monitors') || {}).status !== 'unsupported';
  let onScreen = store.get('deckAppsScreen', '');
  const iconsOk = (deckCap('apps.icons') || {}).status === 'available' && typeof GD.getBlob === 'function';

  sec.innerHTML = `
    <div class="card deck-card deck-wide ap-card">
      <div class="pr-tools">
        <input type="search" class="pr-search" placeholder="Find an app" autocomplete="off" spellcheck="false" data-q>
        ${placeOk ? '<label class="ap-on">Open on <select data-on><option value="">Wherever it opens</option></select></label>' : ''}
        <div class="seg" data-show><button type="button" data-k="all">All</button><button type="button" data-k="run">Running</button></div>
      </div>
      <div class="ap-grid" data-grid><span class="hint">Loading…</span></div>
    </div>`;
  const grid = sec.querySelector('[data-grid]');
  const segs = sec.querySelectorAll('[data-show] button');
  const markSeg = () => segs.forEach((b) => b.classList.toggle('on', (b.dataset.k === 'run') === onlyRunning));
  markSeg();

  const iconKey = (id) => `${DECK.host.id}|${id}`;
  function tile(a) {
    const url = DECK_APP_ICONS.get(iconKey(a.id));
    return `<button type="button" class="ap-app${a.running ? ' run' : ''}" data-id="${esc(a.id)}" title="${esc(a.comment || a.name)}">
      <span class="ap-icon">${url ? `<img alt="" src="${url}">` : deckLetter(a.name, 'dk-letter big')}</span>
      <b>${esc(a.name)}</b></button>`;
  }

  function draw() {
    const s = q.trim().toLowerCase();
    const list = apps.filter((a) => (!onlyRunning || a.running) && (!s || a.name.toLowerCase().includes(s)
      || (a.comment || '').toLowerCase().includes(s) || a.categories.some((c) => c.toLowerCase().includes(s))));
    grid.innerHTML = list.map(tile).join('') || `<span class="hint">${onlyRunning && !s ? 'None of these apps are running.' : 'Nothing matches.'}</span>`;
  }

  // icons: a few at a time, each a one-time download
  async function fetchIcons() {
    if (!iconsOk) return;
    const todo = apps.filter((a) => !DECK_APP_ICONS.has(iconKey(a.id)));
    const worker = async () => {
      while (todo.length && !dead) {
        const a = todo.shift();
        let url = null;
        try { url = await deckBlobUrl(await deckCall('apps.icon_token', { id: a.id, size: 96 })); } catch (e) { url = null; }
        DECK_APP_ICONS.set(iconKey(a.id), url);
        const el = !dead && url && grid.querySelector(`[data-id="${CSS.escape(a.id)}"] .ap-icon`);
        if (el) el.innerHTML = `<img alt="" src="${url}">`;
      }
    };
    await Promise.all([worker(), worker(), worker(), worker()]);
  }

  async function load() {
    try {
      const r = await deckCall('apps.list');
      if (dead) return;
      apps = r.apps || [];
      draw();
      fetchIcons();
    } catch (e) {
      if (!dead) grid.innerHTML = `<span class="hint">${esc(deckErrText(e))}</span>`;
    }
  }

  // real screens only (not the Extra Display); names from display.monitors
  async function loadScreens() {
    const sel = sec.querySelector('[data-on]');
    if (!sel) return;
    try {
      const r = await deckCall('display.monitors');
      const used = new Set((r.logical || []).flatMap((l) => (l.monitors || []).map((m) => m.connector)));
      const mons = (r.monitors || []).filter((m) => !m.virtual && used.has(m.connector));
      if (dead) return;
      if (!mons.some((m) => m.connector === onScreen)) onScreen = '';
      sel.innerHTML = '<option value="">Wherever it opens</option>' + mons.map((m) =>
        `<option value="${esc(m.connector)}" ${m.connector === onScreen ? 'selected' : ''}>${esc(m.name)} (${esc(m.connector)})</option>`).join('');
    } catch (e) { sel.closest('label').hidden = true; }
    sel.addEventListener('change', () => { onScreen = sel.value; store.set('deckAppsScreen', onScreen); });
  }

  sec.querySelector('[data-q]').addEventListener('input', (e) => { q = e.target.value; draw(); });
  segs.forEach((b) => b.addEventListener('click', () => {
    onlyRunning = b.dataset.k === 'run';
    store.set('deckAppsRunning', onlyRunning);
    markSeg(); draw();
  }));
  grid.addEventListener('click', async (e) => {
    const b = e.target.closest('[data-id]');
    const a = b && apps.find((x) => x.id === b.dataset.id);
    if (!a) return;
    b.classList.add('busy');
    try {
      await deckCall('apps.launch', onScreen ? { id: a.id, monitor: onScreen } : { id: a.id });
      toast(`Starting ${a.name}`);
      setTimeout(load, 2500); // it shows as running once it's up
    } catch (err) {
      toast(deckErrText(err), true);
    } finally { b.classList.remove('busy'); }
  });

  load();
  loadScreens();
  const refresh = setInterval(load, 15000);
  return () => { dead = true; clearInterval(refresh); };
}
