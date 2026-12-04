/* Media: what's playing on the PC (media.now_playing), with its artwork,
   progress and controls, and the other players to switch to. */
'use strict';

deckPage({ id: 'nowplaying', label: 'Now playing', parent: 'media', icon: DECK_ICONS.music, cap: 'media.mpris', order: 40, render: deckRenderMedia });

function deckRenderMedia(sec) {
  let player = null;      // the active player, from the topic
  let seen = 0;           // when it was seen, for the progress between pushes
  let artPath = null;     // the token the shown art came from
  let artUrl = null;      // its object URL
  let target = null;      // a player picked from the list, else the active one
  let others = [];
  let dead = false;

  sec.innerHTML = `
    <div class="card deck-card deck-wide md-now">
      <div class="md-art" data-art>${DECK_ICONS.music}</div>
      <div class="md-info">
        <span class="hint" data-src></span>
        <b class="md-title" data-title>Nothing playing</b>
        <span class="md-artist" data-artist></span>
        <div class="md-time"><span data-pos></span><div class="hl-bar"><i data-prog></i></div><span data-len></span></div>
        <div class="md-ctl">
          <button type="button" class="round md-btn" data-act="prev" aria-label="Previous">${SVG.prev}</button>
          <button type="button" class="round md-btn md-main" data-act="play_pause" aria-label="Play or pause">${DECK_ICONS.playOnly}</button>
          <button type="button" class="round md-btn" data-act="next" aria-label="Next">${SVG.next}</button>
        </div>
      </div>
    </div>
    <div class="card deck-card deck-wide md-list"><b class="c-title">Players</b><div class="md-players" data-players><span class="hint">Looking…</span></div></div>`;
  const $q = (s) => sec.querySelector(s);

  // local art comes as a one-time token (fetch when its path changes); web
  // art as a plain https URL, shown directly if the deck may load it
  async function setArt(p) {
    const token = p && p.art;
    const web = p && !token ? p.art_url : null;
    const path = (token && token.path) || web || null;
    if (path === artPath) return;
    artPath = path;
    const url = token ? await deckBlobUrl(token) : null;
    if (dead || artPath !== path) { if (url) URL.revokeObjectURL(url); return; }
    if (artUrl) URL.revokeObjectURL(artUrl);
    artUrl = url;
    const box = $q('[data-art]');
    const src = url || web;
    box.innerHTML = src ? `<img alt="" referrerpolicy="no-referrer" src="${esc(src)}">` : DECK_ICONS.music;
    const img = box.querySelector('img');
    if (img) img.addEventListener('error', () => { box.innerHTML = DECK_ICONS.music; }, { once: true });
  }

  function progress() {
    if (!player) return;
    const len = player.length_ms;
    let pos = player.position_ms;
    if (pos != null && player.status === 'playing') pos += Date.now() - seen;
    if (len && pos != null) pos = Math.min(pos, len);
    $q('[data-pos]').textContent = fmtDur(pos);
    $q('[data-len]').textContent = fmtDur(len);
    $q('[data-prog]').style.width = len && pos != null ? `${(100 * pos) / len}%` : '0';
  }

  function show(p) {
    const changed = !player || !p || player.id !== p.id;
    player = p; seen = Date.now();
    sec.classList.toggle('md-idle', !p);
    $q('[data-title]').textContent = p ? p.title || p.name : 'Nothing playing';
    $q('[data-artist]').textContent = p ? [p.artist, p.album].filter(Boolean).join(' · ') : 'Start something on the PC and it shows here.';
    $q('[data-src]').textContent = p ? `${p.name} · ${p.status}` : '';
    const main = $q('[data-act="play_pause"]');
    main.innerHTML = p && p.status === 'playing' ? DECK_ICONS.pause : DECK_ICONS.playOnly;
    main.disabled = !p || !p.can_play_pause;
    $q('[data-act="prev"]').disabled = !p || !p.can_prev;
    $q('[data-act="next"]').disabled = !p || !p.can_next;
    setArt(p);
    progress();
    if (changed) listPlayers();
  }

  async function listPlayers() {
    try {
      const r = await deckCall('media.players');
      if (dead) return;
      others = r.players || [];
      $q('[data-players]').innerHTML = others.map((p) => `
        <button type="button" class="md-player${p.id === r.active ? ' on' : ''}" data-id="${esc(p.id)}">
          <b>${esc(p.name)}</b><span class="hint">${esc(p.title || p.status)}</span>
          <span class="md-st">${p.status === 'playing' ? DECK_ICONS.pause : DECK_ICONS.playOnly}</span></button>`).join('')
        || '<span class="hint">No media players are open on the PC.</span>';
    } catch (e) {
      $q('[data-players]').innerHTML = `<span class="hint">${esc(deckErrText(e))}</span>`;
    }
  }

  sec.addEventListener('click', async (e) => {
    const b = e.target.closest('[data-act]');
    const pl = e.target.closest('.md-player');
    if (!b && !pl) return;
    const method = b ? b.dataset.act : 'play_pause';
    const id = pl ? pl.dataset.id : target;
    try {
      await deckCall(`media.${method}`, id ? { player: id } : {});
      if (pl) setTimeout(listPlayers, 400);
    } catch (err) { toast(deckErrText(err), true); }
  });

  const tick = setInterval(progress, 500);
  const stop = deckSubscribe('media.now_playing', {}, (ev) => show(ev.player || null), (err) => {
    show(null);
    $q('[data-artist]').textContent = err ? deckErrText(err) : 'The PC stopped sending what it plays.';
  });
  return () => { dead = true; clearInterval(tick); stop(); if (artUrl) URL.revokeObjectURL(artUrl); };
}
