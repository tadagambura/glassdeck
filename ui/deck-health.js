/* Sys Health: round gauges for the main readings, the owner's dashboard
   widgets (deck-widgets.js, once the separate Dashboards page), then the PC's processor, memory, graphics, disks, network, sensors and
   fans, from the shared system.telemetry subscription (deckOnTele). */
'use strict';

deckPage({ id: 'health', label: 'Sys Health', parent: 'home', icon: SVG.heart, cap: 'system.telemetry', order: 0, render: deckRenderHealth });

function deckRenderHealth(sec) {
  const hist = { cpu: [], mem: [], gpu: {} };
  const keep = (arr, v) => { arr.push(v); if (arr.length > 60) arr.shift(); };
  let info = null;
  // live readings redraw into `live`; the hub's history sits below and loads once
  sec.innerHTML = '<div class="card deck-card deck-wide sh-gauges" data-gauges></div><div class="deck-wide sh-boards" data-boards></div><div data-live style="display:contents"><div class="card deck-card deck-wide"><b class="c-title">Waiting for the PC…</b></div></div><div class="card deck-card deck-wide hi-box" data-hist hidden></div>';
  const live = sec.querySelector('[data-live]');
  const gaugeBox = sec.querySelector('[data-gauges]');
  const boardsBox = sec.querySelector('[data-boards]');
  const stopBoards = typeof deckRenderBoards === 'function' ? deckRenderBoards(boardsBox) : null;
  if (!stopBoards) boardsBox.remove();
  const histBox = sec.querySelector('[data-hist]');
  if (typeof deckHistory === 'function') deckHistory(histBox, (DECK.hello && DECK.hello.host && DECK.hello.host.name) || (DECK.host && DECK.host.name));

  deckCall('system.info').then((i) => { info = i; draw(DECK.tele); }).catch(() => {});

  // history is kept per reading; draw() only renders
  const record = (t) => {
    if (!t || t.error) return;
    const mem = t.memory || {};
    keep(hist.cpu, (t.cpu || {}).util_pct);
    keep(hist.mem, mem.total_bytes ? (100 * mem.used_bytes) / mem.total_bytes : null);
    (t.gpus || []).forEach((g, i) => { keep(hist.gpu[i] = hist.gpu[i] || [], g.util_pct); });
  };

  const tempCls = (t) => (t == null ? '' : t >= 85 ? 'bad' : t >= 70 ? 'warn' : '');
  const pctCls = (p) => (p == null ? '' : p >= 90 ? 'bad' : p >= 75 ? 'warn' : '');
  const meter = (label, pct, sub, extra = '') => `
    <div class="hl-meter ${pctCls(pct)}"><div class="hl-meter-top"><span>${esc(label)}</span><b>${pct == null ? '–' : `${Math.round(pct)}%`}</b></div>
      <div class="hl-bar"><i style="width:${pct == null ? 0 : Math.min(100, pct)}%"></i></div>${sub ? `<span class="hint">${esc(sub)}</span>` : ''}${extra}</div>`;

  /** A round % gauge; `pct` null shows a dash. `cls` colours it (warn/bad). */
  const gauge = (label, pct, sub, cls) => `<div class="sh-g ${cls || ''}" role="img" aria-label="${esc(label)} ${pct == null ? 'unknown' : Math.round(pct) + '%'}">
      <div class="sh-ring" style="--p:${pct == null ? 0 : Math.max(0, Math.min(100, pct))}"><b>${pct == null ? '–' : Math.round(pct)}<small>%</small></b></div>
      <span class="sh-l">${esc(label)}</span>${sub ? `<span class="hint">${esc(sub)}</span>` : ''}</div>`;
  const tempGauge = (label, c) => `<div class="sh-g ${tempCls(c)}" role="img" aria-label="${esc(label)} ${Math.round(c)}°C">
      <div class="sh-ring" style="--p:${Math.max(0, Math.min(100, c))}"><b>${Math.round(c)}<small>°C</small></b></div><span class="sh-l">${esc(label)}</span></div>`;

  function drawGauges(t) {
    const cpu = t.cpu || {}, mem = t.memory || {};
    const g = [gauge('CPU', cpu.util_pct, '', pctCls(cpu.util_pct))];
    const memPct = mem.total_bytes ? (100 * mem.used_bytes) / mem.total_bytes : null;
    g.push(gauge('RAM', memPct, mem.total_bytes ? `${fmtBytes(mem.used_bytes)} / ${fmtBytes(mem.total_bytes)}` : '', pctCls(memPct)));
    (t.disks || []).filter((d) => d.total_bytes && d.free_bytes != null).forEach((d) => {
      const p = (100 * (d.total_bytes - d.free_bytes)) / d.total_bytes;
      g.push(gauge(`Disk ${d.mount || d.name}`, p, `${fmtBytes(d.free_bytes)} free`, pctCls(p)));
    });
    (t.gpus || []).forEach((x, i) => { if (x.util_pct != null) g.push(gauge((t.gpus.length > 1 ? `GPU ${i + 1}` : 'GPU'), x.util_pct, '', pctCls(x.util_pct))); });
    if (cpu.temp_c != null) g.push(tempGauge('CPU temp', cpu.temp_c));
    (t.gpus || []).forEach((x, i) => { if (x.temp_c != null) g.push(tempGauge(t.gpus.length > 1 ? `GPU ${i + 1} temp` : 'GPU temp', x.temp_c)); });
    gaugeBox.innerHTML = `<div class="sh-row">${g.join('')}</div>`;
  }

  function draw(t) {
    if (!t) return;
    if (!t.error) drawGauges(t); else gaugeBox.innerHTML = '';
    if (t.error) { live.innerHTML = deckNote("The PC isn't sending readings", t.error); return; }
    const cpu = t.cpu || {}, mem = t.memory || {};
    const memPct = mem.total_bytes ? (100 * mem.used_bytes) / mem.total_bytes : null;

    const model = info && info.cpu ? info.cpu.model : '';
    const cores = (cpu.per_core_pct || []).map((p) => `<i style="--p:${Math.min(100, p || 0)}%" title="${Math.round(p || 0)}%"></i>`).join('');
    const cpuSub = [cpu.temp_c != null ? `${Math.round(cpu.temp_c)}°C` : '', cpu.freq_mhz ? `${(cpu.freq_mhz / 1000).toFixed(2)} GHz` : '',
      cpu.load_avg && cpu.load_avg.length ? `load ${cpu.load_avg.map((l) => l.toFixed(2)).join(' ')}` : ''].filter(Boolean).join(' · ');
    const swap = mem.swap_total_bytes ? `Swap ${fmtBytes(mem.swap_used_bytes)} of ${fmtBytes(mem.swap_total_bytes)}` : '';

    const gpus = (t.gpus || []).map((g, i) => `
      <div class="card deck-card hl-card"><div class="hl-head"><b class="c-title">${esc(g.name || 'Graphics')}</b>
        <span class="hl-big ${tempCls(g.temp_c)}">${g.temp_c == null ? '' : `${Math.round(g.temp_c)}°C`}</span></div>
        ${meter('Busy', g.util_pct, [g.power_w != null ? `${Math.round(g.power_w)} W` : '', g.fan_pct != null ? `fan ${Math.round(g.fan_pct)}%` : ''].filter(Boolean).join(' · '))}
        ${g.mem_total_bytes ? meter('Video memory', (100 * g.mem_used_bytes) / g.mem_total_bytes, `${fmtBytes(g.mem_used_bytes)} of ${fmtBytes(g.mem_total_bytes)}`) : ''}
        ${deckSpark(hist.gpu[i] || [], 'gpu')}</div>`).join('');

    const disks = (t.disks || []).map((d) => {
      const used = d.total_bytes && d.free_bytes != null ? (100 * (d.total_bytes - d.free_bytes)) / d.total_bytes : null;
      const io = d.read_bps != null || d.write_bps != null ? `read ${fmtRate(d.read_bps)} · write ${fmtRate(d.write_bps)}` : '';
      return `<div class="hl-row"><div class="hl-row-head"><b>${esc(d.mount || d.name)}</b><span class="hint">${esc(d.name)}${d.temp_c != null ? ` · <em class="${tempCls(d.temp_c)}">${Math.round(d.temp_c)}°C</em>` : ''}</span></div>
        ${used == null ? '' : meter(`${fmtBytes(d.free_bytes)} free of ${fmtBytes(d.total_bytes)}`, used, io)}${used == null && io ? `<span class="hint">${esc(io)}</span>` : ''}</div>`;
    }).join('');

    const nets = (t.net || []).map((n) => `<div class="deck-kv"><span>${esc(n.iface)} <em class="hint">${esc(n.kind || '')}</em></span>
      <b>${n.up ? `↓ ${fmtRate(n.rx_bps)}  ↑ ${fmtRate(n.tx_bps)}` : '<span class="hint">down</span>'}</b></div>`).join('');

    const temps = (t.temps || []).filter((s) => s.value_c != null).map((s) => `<div class="deck-kv"><span>${esc(s.label || s.id)} <em class="hint">${esc(s.chip || '')}</em></span><b class="${tempCls(s.value_c)}">${Math.round(s.value_c)}°C</b></div>`).join('');
    const fans = (t.fans || []).filter((f) => f.rpm).map((f) => `<div class="deck-kv"><span>${esc(f.label || f.id)}</span><b>${f.rpm} rpm</b></div>`).join('');
    const stopped = (t.fans || []).filter((f) => !f.rpm).length;

    live.innerHTML = `
      <div class="card deck-card hl-card"><div class="hl-head"><b class="c-title">Processor</b><span class="hl-big ${tempCls(cpu.temp_c)}">${cpu.util_pct == null ? '–' : `${Math.round(cpu.util_pct)}%`}</span></div>
        <span class="c-sub">${esc(model)}</span>${deckSpark(hist.cpu, 'cpu')}
        <span class="hint">${esc(cpuSub)}</span>${cores ? `<div class="hl-cores">${cores}</div>` : ''}</div>
      <div class="card deck-card hl-card"><div class="hl-head"><b class="c-title">Memory</b><span class="hl-big ${pctCls(memPct)}">${memPct == null ? '–' : `${Math.round(memPct)}%`}</span></div>
        <span class="c-sub">${fmtBytes(mem.used_bytes)} of ${fmtBytes(mem.total_bytes)} in use</span>${deckSpark(hist.mem, 'mem')}
        ${swap ? `<span class="hint">${esc(swap)}</span>` : ''}${t.uptime_s != null ? `<span class="hint">Up ${esc(fmtUptime(t.uptime_s))}</span>` : ''}</div>
      ${gpus}
      ${disks ? `<div class="card deck-card hl-card"><b class="c-title">Disks</b><div class="hl-rows">${disks}</div></div>` : ''}
      ${nets ? `<div class="card deck-card hl-card"><b class="c-title">Network</b><div class="deck-kvs">${nets}</div></div>` : ''}
      ${temps ? `<div class="card deck-card hl-card"><b class="c-title">Sensors</b><div class="deck-kvs">${temps}</div></div>` : ''}
      ${fans || stopped ? `<div class="card deck-card hl-card"><b class="c-title">Fans</b><div class="deck-kvs">${fans}</div>${stopped ? `<span class="hint">${stopped} not spinning or not connected</span>` : ''}</div>` : ''}`;
  }

  const stopTele = deckOnTele((t) => { record(t); draw(t); });
  return () => { if (stopTele) stopTele(); if (stopBoards) stopBoards(); };
}
