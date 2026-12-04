/* Hub history charts (docs/CYBER.md step 6c): CPU and memory over the last
   day for the PC in use, from hub.history on the PC that is the hub. A gap in
   the data stays a gap in the line; nothing is filled in. Shown on Home › Health
   page only when the PC offers hub.history. */
'use strict';

const HIST_METRICS = [['cpu.util_pct', 'Processor'], ['memory.used_pct', 'Memory']];

/** points [{ts, v}] → SVG path data in a W×H box over [from, to] (v 0–100).
    A jump of more than 2.5 × the usual spacing starts a new segment. */
function histPath(points, from, to, W = 300, H = 60) {
  const p = (points || []).filter((x) => x.ts >= from && x.ts <= to && Number.isFinite(x.v));
  if (!p.length || to <= from) return '';
  const gaps = p.slice(1).map((x, i) => x.ts - p[i].ts).sort((a, b) => a - b);
  const step = gaps.length ? gaps[Math.floor(gaps.length / 2)] : Infinity;
  const X = (t) => ((t - from) / (to - from)) * W, Y = (v) => H - (Math.max(0, Math.min(100, v)) / 100) * H;
  return p.map((x, i) => `${i === 0 || x.ts - p[i - 1].ts > 2.5 * step ? 'M' : 'L'}${X(x.ts).toFixed(1)},${Y(x.v).toFixed(1)}`).join(' ');
}

/** Renders the charts into el for host (its hostname as the hub records it). */
async function deckHistory(el, host, hours = 24) {
  const cap = typeof deckCap === 'function' && deckCap('hub.history');
  if (!cap || cap.status === 'unsupported') { el.hidden = true; return; }
  el.hidden = false;
  const to = Date.now(), from = to - hours * 3600 * 1000;
  el.innerHTML = `<span class="hint">History, last ${hours} h</span>` + HIST_METRICS.map(([m, l]) => `
    <div class="hi-row" data-m="${m}"><span class="hi-l">${l}</span>
      <svg class="hi-svg" viewBox="0 0 300 60" preserveAspectRatio="none"><path class="hi-line" d=""/></svg><span class="hi-v hint">…</span></div>`).join('');
  for (const [m] of HIST_METRICS) {
    const row = el.querySelector(`[data-m="${m}"]`);
    try {
      const r = await deckCall('hub.history', { host, metric: m, from, to });
      row.querySelector('.hi-line').setAttribute('d', histPath(r.points, from, to));
      const last = r.points[r.points.length - 1];
      row.querySelector('.hi-v').textContent = r.points.length ? `${Math.round(last.v)}%` : 'no data yet';
    } catch (e) {
      row.querySelector('.hi-v').textContent = typeof deckErrText === 'function' ? deckErrText(e) : 'unavailable';
    }
  }
}

if (typeof module !== 'undefined') module.exports = { histPath, HIST_METRICS };
