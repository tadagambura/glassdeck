/* Sys Health: one card per part of the PC (processor, memory, graphics, disks,
   network, sensors, fans), from the shared system.telemetry subscription
   (deckOnTele), with the hub's history below.

   Each card carries its own round usage gauge, and the processor and graphics
   cards a temperature bar too. With three or more columns, Disks is two rows
   tall and Sensors, two columns wide, fills the space under Fans and Network,
   ending level with Disks. Sensors that don't fit there are behind a dropdown
   that opens a small window with all of them. A reading the PC can't take says so in place
   ("not available"); it is never drawn as an empty gauge or a 0. */
'use strict';

deckPage({ id: 'health', label: 'Sys Health', parent: 'home', icon: SVG.heart, cap: 'system.telemetry', order: 0, render: deckRenderHealth });

const SH_CHEVRON = '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M7 10l5 5 5-5z"/></svg>';

/** Colour class for a percentage and a temperature: '' (fine), 'warn' or 'bad'. */
const shPctCls = (p) => (p == null ? '' : p >= 90 ? 'bad' : p >= 75 ? 'warn' : '');
const shTempCls = (c) => (c == null ? '' : c >= 85 ? 'bad' : c >= 70 ? 'warn' : '');
const shClamp = (v) => Math.max(0, Math.min(100, v));

/** A round % gauge, or nothing without a reading: an empty ring would look like
    0%. The card says why in words (shNone). `size` 'sm' is for lists. */
function shGauge(label, pct, size = '') {
  if (pct == null) return '';
  return `<div class="sh-ring ${size} ${shPctCls(pct)}" style="--p:${shClamp(pct)}" role="img"
      aria-label="${esc(label)} ${Math.round(pct)}%"><b>${Math.round(pct)}<small>%</small></b></div>`;
}

/** "<label>: not available", and why. */
const shNone = (label, why) => `<div class="sh-temp none"><div class="sh-temp-top"><span>${esc(label)}</span><b>not available</b></div><span class="hint">${esc(why)}</span></div>`;

/** A temperature bar on a 0–100 °C scale, marked where it turns amber (70) and red (85).
    `why` replaces the bar when the PC has no reading. */
function shTempBar(c, why) {
  if (c == null) return shNone('Temperature', why);
  return `<div class="sh-temp ${shTempCls(c)}" role="img" aria-label="Temperature ${Math.round(c)}°C">
      <div class="sh-temp-top"><span>Temperature</span><b>${Math.round(c)}°C</b></div>
      <div class="sh-temp-bar"><i style="width:${shClamp(c)}%"></i><s style="left:70%"></s><s style="left:85%"></s></div></div>`;
}

/** A flat bar with a label and value; for video memory. */
function shMeter(label, pct, value) {
  return `<div class="sh-meter ${shPctCls(pct)}"><div class="sh-temp-top"><span>${esc(label)}</span><b>${esc(value)}</b></div>
      <div class="sh-temp-bar"><i style="width:${pct == null ? 0 : shClamp(pct)}%"></i></div></div>`;
}

/** The facts beside a gauge: [label, value] rows; empty values are left out. */
const shFacts = (rows) => `<div class="deck-kvs sh-facts">${rows.filter(([, v]) => v).map(([k, v]) => `<div class="deck-kv"><span>${esc(k)}</span><b>${esc(v)}</b></div>`).join('')}</div>`;

/** Why a reading is missing, from the capability the PC reported for it. */
function shWhy(capId, fallback) {
  const c = typeof deckCap === 'function' ? deckCap(capId) : null;
  return (c && c.status !== 'available' && c.note) || fallback;
}

function deckRenderHealth(sec) {
  const hist = { cpu: [], mem: [], gpu: [] };
  const keep = (arr, v) => { arr.push(v); if (arr.length > 60) arr.shift(); };
  let info = null;
  // live cards redraw into `live`; the hub's history sits below and loads once
  sec.innerHTML = '<div data-live style="display:contents"><div class="card deck-card deck-wide"><b class="c-title">Waiting for the PC…</b></div></div><div class="card deck-card deck-wide hi-box" data-hist hidden></div>';
  const live = sec.querySelector('[data-live]');
  const histBox = sec.querySelector('[data-hist]');
  if (typeof deckHistory === 'function') deckHistory(histBox, (DECK.hello && DECK.hello.host && DECK.hello.host.name) || (DECK.host && DECK.host.name));

  deckCall('system.info').then((i) => { info = i; draw(DECK.tele); }).catch(() => {});

  const memPctOf = (m) => (m && m.total_bytes ? (100 * m.used_bytes) / m.total_bytes : null);
  const record = (t) => {
    if (!t || t.error) return;
    keep(hist.cpu, (t.cpu || {}).util_pct);
    keep(hist.mem, memPctOf(t.memory));
    (t.gpus || []).forEach((g, i) => keep(hist.gpu[i] = hist.gpu[i] || [], g.util_pct));
  };

  const card = (title, sub, body, cls = '') => `<div class="card deck-card hl-card ${cls}"><div class="hl-head"><b class="c-title">${esc(title)}</b>${sub ? `<span class="c-sub">${esc(sub)}</span>` : ''}</div>${body}</div>`;
  const noTemp = () => shWhy('system.sensors', "This PC doesn't report it");

  function cpuCard(t) {
    const cpu = t.cpu || {};
    const cores = (cpu.per_core_pct || []).map((p) => `<i style="--p:${shClamp(p || 0)}%" title="${Math.round(p || 0)}%"></i>`).join('');
    const facts = shFacts([
      ['Speed', cpu.freq_mhz ? `${(cpu.freq_mhz / 1000).toFixed(2)} GHz` : ''],
      ['Load', cpu.load_avg && cpu.load_avg.length ? cpu.load_avg.map((l) => l.toFixed(2)).join('  ') : ''],
      ['Cores', info && info.cpu ? `${info.cpu.cores} · ${info.cpu.threads} threads` : ''],
    ]);
    return card('Processor', info && info.cpu ? info.cpu.model : '', `
      <div class="sh-main">${shGauge('Processor', cpu.util_pct)}<div class="sh-side">${shTempBar(cpu.temp_c, noTemp())}${facts}</div></div>
      ${deckSpark(hist.cpu, 'cpu')}${cores ? `<div class="hl-cores" style="--n:${cpu.per_core_pct.length}">${cores}</div>` : ''}`);
  }

  function memCard(t) {
    const mem = t.memory || {};
    const facts = shFacts([
      ['In use', mem.total_bytes ? `${fmtBytes(mem.used_bytes)} of ${fmtBytes(mem.total_bytes)}` : ''],
      ['Swap', mem.swap_total_bytes ? `${fmtBytes(mem.swap_used_bytes)} of ${fmtBytes(mem.swap_total_bytes)}` : ''],
      ['Up', t.uptime_s != null ? fmtUptime(t.uptime_s) : ''],
    ]);
    return card('Memory', '', `<div class="sh-main">${shGauge('Memory', memPctOf(mem))}<div class="sh-side">${facts}</div></div>${deckSpark(hist.mem, 'mem')}`);
  }

  function gpuCards(t) {
    const gpus = t.gpus || [];
    if (!gpus.length) {
      return card('Graphics', '', `<div class="sh-temp none sh-na"><div class="sh-temp-top"><span>Usage and temperature</span><b>not available</b></div>
        <span class="hint">${esc(shWhy('system.gpu', "This PC doesn't report its graphics card"))}</span></div>`);
    }
    return gpus.map((g, i) => {
      const facts = shFacts([
        ['Power', g.power_w != null ? `${Math.round(g.power_w)} W` : ''],
        ['Fan', g.fan_pct != null ? `${Math.round(g.fan_pct)}%` : ''],
        // Windows gives what's in use but not the card's total
        ['VRAM in use', !g.mem_total_bytes && g.mem_used_bytes != null ? fmtBytes(g.mem_used_bytes) : ''],
      ]);
      const use = g.util_pct == null ? shNone('Usage', shWhy('system.gpu', "This PC doesn't report it")) : '';
      const vram = g.mem_total_bytes ? shMeter('VRAM', (100 * g.mem_used_bytes) / g.mem_total_bytes, `${fmtBytes(g.mem_used_bytes)} of ${fmtBytes(g.mem_total_bytes)}`) : '';
      return card(gpus.length > 1 ? `Graphics ${i + 1}` : 'Graphics', g.name || '', `
        <div class="sh-main">${shGauge('Graphics', g.util_pct)}<div class="sh-side">${use}${shTempBar(g.temp_c, noTemp())}${vram}${facts}</div></div>
        ${g.util_pct == null ? '' : deckSpark(hist.gpu[i] || [], 'gpu')}`);
    }).join('');
  }

  function diskCard(t) {
    const rows = (t.disks || []).map((d) => {
      const used = d.total_bytes && d.free_bytes != null ? (100 * (d.total_bytes - d.free_bytes)) / d.total_bytes : null;
      const lines = [
        used != null ? `${fmtBytes(d.free_bytes)} free of ${fmtBytes(d.total_bytes)}`
          : d.total_bytes ? `${fmtBytes(d.total_bytes)}${d.mount ? '' : ' · not mounted'}` : 'Size not available',
        d.read_bps != null || d.write_bps != null ? `read ${fmtRate(d.read_bps)} · write ${fmtRate(d.write_bps)}` : '',
      ].filter(Boolean).map((l) => `<span class="hint">${esc(l)}</span>`).join('');
      const temp = d.temp_c != null ? `<em class="${shTempCls(d.temp_c)}">${Math.round(d.temp_c)}°C</em>` : '';
      // how full it is isn't known: no ring, as an empty gauge would read as 0
      return `<div class="sh-disk">${used == null ? '' : shGauge(`Disk ${d.mount || d.name}`, used, 'sm')}
        <div class="sh-disk-text"><div class="hl-row-head"><b>${esc(d.mount || d.name)}</b><span class="hint">${[d.mount ? esc(d.name) : '', temp].filter(Boolean).join(' · ')}</span></div>${lines}</div></div>`;
    }).join('');
    return rows ? card('Disks', '', `<div class="hl-rows">${rows}</div>`, 'sh-disks') : '';
  }

  function netCard(t) {
    const rows = (t.net || []).map((n) => `<div class="deck-kv"><span>${esc(n.iface)} <em class="hint">${esc(n.kind || '')}</em></span>
      <b>${n.up ? `↓ ${fmtRate(n.rx_bps)}  ↑ ${fmtRate(n.tx_bps)}` : '<span class="hint">down</span>'}</b></div>`).join('');
    return rows ? card('Network', '', `<div class="deck-kvs">${rows}</div>`) : '';
  }

  const sensorRows = (t) => (t.temps || []).filter((s) => s.value_c != null).map((s) => `<div class="deck-kv"><span>${esc(s.label || s.id)} <em class="hint">${esc(s.chip || '')}</em></span><b class="${shTempCls(s.value_c)}">${Math.round(s.value_c)}°C</b></div>`);

  function sensorCard(t) {
    const rows = sensorRows(t);
    if (!rows.length) return '';
    return `<div class="card deck-card hl-card sh-sensors"><div class="hl-head"><b class="c-title">Sensors</b>
        <button type="button" class="sh-more" data-sens-more hidden aria-haspopup="dialog" aria-expanded="${pop ? 'true' : 'false'}"><span>All ${rows.length}</span>${SH_CHEVRON}</button></div>
      <div class="deck-kvs sh-sens-list">${rows.join('')}</div></div>`;
  }

  /* --- Sensors: what fits beside Disks, and the small window with all of them --- */
  let pop = null;
  const cols = () => getComputedStyle(sec).gridTemplateColumns.split(' ').filter(Boolean).length;

  /** Hides the sensor rows that don't fit the card and shows the dropdown when any are hidden. */
  function fitSensors() {
    sec.dataset.cols = cols();
    const list = live.querySelector('.sh-sens-list'), btn = live.querySelector('[data-sens-more]');
    if (!list || !btn) { closePop(); return; }
    const rows = [...list.children];
    rows.forEach((r) => { r.hidden = false; });
    let hidden = 0;
    if (list.scrollHeight > list.clientHeight + 1) {
      rows.forEach((r) => { if (r.offsetTop + r.offsetHeight > list.clientHeight) { r.hidden = true; hidden++; } });
    }
    btn.hidden = !hidden;
    if (!hidden) closePop(); else placePop();
  }

  function placePop() {
    const btn = live.querySelector('[data-sens-more]');
    if (!pop || !btn || btn.hidden) return;
    const r = btn.getBoundingClientRect();
    const top = Math.min(r.bottom + 8, innerHeight - 160);
    pop.style.top = `${top}px`;
    pop.style.right = `${Math.max(8, innerWidth - r.right)}px`;
    pop.style.maxHeight = `${innerHeight - top - 12}px`;
  }

  function fillPop(t) {
    if (pop && t && !t.error) pop.querySelector('.deck-kvs').innerHTML = sensorRows(t).join('');
  }

  function openPop() {
    pop = document.createElement('div');
    pop.className = 'card deck-card sh-pop';
    pop.setAttribute('role', 'dialog');
    pop.setAttribute('aria-label', 'All sensors');
    pop.innerHTML = '<div class="hl-head"><b class="c-title">All sensors</b><button type="button" class="sh-more" data-pop-close aria-label="Close">✕</button></div><div class="deck-kvs"></div>';
    document.body.appendChild(pop);
    fillPop(DECK.tele);
    placePop();
    const b = live.querySelector('[data-sens-more]');
    if (b) b.setAttribute('aria-expanded', 'true');
  }

  function closePop() {
    if (!pop) return;
    pop.remove();
    pop = null;
    const b = live.querySelector('[data-sens-more]');
    if (b) b.setAttribute('aria-expanded', 'false');
  }

  const onDocDown = (e) => {
    if (!pop) return;
    if (e.target.closest('[data-pop-close]') || (!pop.contains(e.target) && !e.target.closest('[data-sens-more]'))) closePop();
  };
  const onKey = (e) => { if (e.key === 'Escape') closePop(); };
  sec.addEventListener('click', (e) => { if (e.target.closest('[data-sens-more]')) { if (pop) closePop(); else openPop(); } });
  document.addEventListener('pointerdown', onDocDown, true);
  document.addEventListener('keydown', onKey);
  sec.addEventListener('scroll', placePop, { passive: true });
  const resized = new ResizeObserver(() => fitSensors());
  resized.observe(sec);

  /** Fans the owner named (config.json modules.system.fans, which adds a note)
      always show, stopped or not; the board's other headers only when spinning. */
  function fanCard(t) {
    const fans = t.fans || [];
    const shown = fans.filter((f) => f.rpm || f.note);
    const idle = fans.length - shown.length;
    if (!fans.length) return '';
    const rows = shown.map((f) => `<div class="deck-kv sh-fan"><span><b>${esc(f.label || f.id)}</b>${f.note ? `<em class="hint">${esc(f.note)}</em>` : ''}</span>
      <b class="${f.rpm ? '' : 'bad'}">${f.rpm ? `${f.rpm} rpm` : 'stopped'}</b></div>`).join('');
    return card('Fans', '', `<div class="deck-kvs">${rows}</div>${idle ? `<span class="hint">${idle} other ${idle === 1 ? 'header' : 'headers'} not spinning or not connected</span>` : ''}`);
  }

  function draw(t) {
    if (!t) return;
    if (t.error) { live.innerHTML = deckNote("The PC isn't sending readings", t.error); return; }
    live.innerHTML = cpuCard(t) + gpuCards(t) + memCard(t) + diskCard(t) + fanCard(t) + netCard(t) + sensorCard(t);
    fitSensors();
    fillPop(t);
  }

  const stopTele = deckOnTele((t) => { record(t); draw(t); });
  return () => {
    if (stopTele) stopTele();
    closePop();
    resized.disconnect();
    document.removeEventListener('pointerdown', onDocDown, true);
    document.removeEventListener('keydown', onKey);
  };
}
