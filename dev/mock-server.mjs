// Pretend PC for working on the tablet UI without Windows.
//   node dev/mock-server.mjs            (PIN 123456, port 8787)
//   adb reverse tcp:8787 tcp:8787       (then use 127.0.0.1 in the app)
// It also serves ui/ at http://localhost:8787/ui/ for a desktop browser.
import http from 'node:http';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const root = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
const PIN = '123456';
const PORT = Number(process.env.PORT || 8787);
const config = JSON.parse(fs.readFileSync(path.join(root, 'pc/config.default.json'), 'utf8'));
const running = new Set(['spotify', 'discord', 'steam', 'chrome']);
let fanProfile = 'balanced';
let rgb = '64D2FF';
const t0 = Date.now();

const wave = (base, amp, period) => base + amp * Math.sin((Date.now() - t0) / period);
const apps = ['Spotify', 'Discord', 'Steam', 'Google Chrome', 'OBS Studio', 'Logitech G HUB', 'AMD Ryzen Master', 'GIGABYTE Control Center',
  'NVIDIA app', 'Epic Games Launcher', 'Rockstar Games Launcher', 'WhatsApp', 'Netflix', 'Crunchyroll', 'TikTok', 'Notepad', 'Paint',
  'Calculator', 'VLC media player', 'Blender', 'Visual Studio Code'].map((name) => ({ name, id: name.replace(/\W/g, '') + '.exe' }));

function closable() {
  const ids = [];
  for (const p of config.pages) for (const t of p.tiles) if (t && !t.widget && ((t.process || []).length || /\.exe$/.test(t.appId || ''))) ids.push(t.id);
  return ids;
}

const layout = () => ({
  host: 'BROTHER-PC',
  pages: config.pages,
  monitors: [{ index: 1, name: 'Display 1', primary: true, width: 2560, height: 1440 }, { index: 2, name: 'Display 2', primary: false, width: 1920, height: 1080 }],
  closable: closable(),
  controls: { fanProfiles: config.controls.fanProfiles.map(({ id, name }) => ({ id, name })), rgbPresets: config.controls.rgbPresets },
});

const sensors = () => ({
  ok: true,
  cpuTemp: wave(58, 8, 4000), gpuTemp: wave(64, 10, 5000), cpuLoad: wave(22, 15, 3000), gpuLoad: wave(40, 30, 3500), ram: 48,
  fans: [{ name: 'CPU Fan', rpm: Math.round(wave(1150, 200, 4000)) }, { name: 'System Fan #1', rpm: 820 }, { name: 'System Fan #2', rpm: 790 }, { name: 'GPU Fan', rpm: Math.round(wave(1500, 300, 5000)) }],
});

const health = () => {
  const s = sensors();
  return {
    sensorsOk: true,
    cpu: { name: 'AMD Ryzen 7 7800X3D 8-Core Processor', load: s.cpuLoad, temp: s.cpuTemp, clock: 4850, power: wave(55, 15, 3000) },
    gpu: { name: 'NVIDIA GeForce RTX 4070 SUPER', load: s.gpuLoad, temp: s.gpuTemp, hotspot: s.gpuTemp + 11, clock: 2610, power: wave(140, 60, 3500), memUsed: 5321, memTotal: 12282 },
    ram: { usedGB: 15.4, totalGB: 31.9 },
    disks: [{ name: 'Samsung SSD 990 PRO 2TB', health: 'Healthy', type: 'SSD' }, { name: 'WD Blue SN580 1TB', health: 'Healthy', type: 'SSD' }],
    volumes: [{ drive: 'C:', label: 'Windows', sizeGB: 1862, freeGB: 912 }, { drive: 'D:', label: 'Games', sizeGB: 931, freeGB: 61 }],
    net: { downMbps: wave(24, 20, 2000), upMbps: wave(2, 1.5, 2500) },
    wifi: { kind: 'Ethernet', name: 'Ethernet', link: '1 Gbps' },
    pingMs: 14, uptimeH: 30.5, fans: s.fans,
    perf: { cpuUtil: Math.round(s.cpuLoad), speedGHz: 4.71, baseGHz: 4.2, cores: 8, threads: 16, processes: 241, threadsRunning: 3712,
      disks: [{ name: 'C:', util: Math.round(wave(6, 5, 2000)), readMBs: 1.2, writeMBs: 0.4 }, { name: 'D:', util: 1, readMBs: 0, writeMBs: 0 }] },
    warnings: ['D: is nearly full (61 GB left)'],
  };
};

const procs = () => [
  ['chrome', 14, 3.1, 1830, true], ['Discord', 6, 1.2, 610, true], ['Spotify', 5, 0.8, 340, true], ['steamwebhelper', 9, 0.6, 420, false],
  ['obs64', 1, 0, 0, false], ['lghub', 3, 0.2, 180, false], ['explorer', 1, 0.4, 120, true], ['svchost', 92, 0.9, 900, false],
  ['dwm', 1, 1.6, 140, false], ['MsMpEng', 1, 0.3, 260, false],
].filter((p) => p[0] !== 'obs64' || running.has('obs')).map(([name, count, cpu, memMB, app]) => ({
  name, count, cpu: +(cpu * (0.6 + Math.random() * 0.8)).toFixed(1), memMB, app,
  protected: ['svchost', 'dwm', 'msmpeng'].includes(name.toLowerCase()),
}));

function find(id) {
  for (const p of config.pages) for (const t of p.tiles) if (t && t.id === id) return t;
  return null;
}

function send(res, status, obj, type = 'application/json') {
  res.writeHead(status, { 'Content-Type': type, 'Access-Control-Allow-Origin': '*', 'Cache-Control': 'no-store' });
  res.end(type === 'application/json' ? JSON.stringify(obj) : obj);
}

async function body(req) {
  let s = '';
  for await (const c of req) s += c;
  return s ? JSON.parse(s) : null;
}

http.createServer(async (req, res) => {
  const url = new URL(req.url, 'http://x');
  const p = url.pathname.replace(/\/$/, '');
  if (req.method === 'OPTIONS') {
    res.writeHead(204, { 'Access-Control-Allow-Origin': '*', 'Access-Control-Allow-Methods': 'GET, POST, PUT, OPTIONS',
      'Access-Control-Allow-Headers': 'Content-Type, X-Deck-Pin', 'Access-Control-Max-Age': '600' });
    return res.end();
  }
  if (p.startsWith('/ui')) {
    const f = path.join(root, 'ui', p.slice(3) || 'index.html');
    if (!f.startsWith(path.join(root, 'ui')) || !fs.existsSync(f)) return send(res, 404, { error: 'nope' });
    const type = { '.html': 'text/html', '.css': 'text/css', '.js': 'text/javascript', '.svg': 'image/svg+xml' }[path.extname(f)] || 'application/octet-stream';
    return send(res, 200, fs.readFileSync(f), type);
  }
  if (p === '/hello') return send(res, 200, { app: 'GlassDeck', version: 'mock', host: 'BROTHER-PC', mac: 'AA:BB:CC:DD:EE:FF' });
  const pin = req.headers['x-deck-pin'] || url.searchParams.get('pin');
  if (pin !== PIN) return send(res, 401, { error: 'Wrong PIN.' });
  await new Promise((r) => setTimeout(r, 60));
  try {
    const key = `${req.method} ${p}`;
    if (key === 'GET /layout') return send(res, 200, layout());
    if (key === 'GET /state') return send(res, 200, { running: [...running], sensors: sensors(), fanProfile, rgb });
    if (key === 'GET /health') return send(res, 200, health());
    if (key === 'GET /processes') return send(res, 200, procs());
    if (key === 'GET /apps') return send(res, 200, apps);
    if (key === 'GET /icon') return send(res, 404, { error: 'No icon.' });
    if (key === 'POST /action') {
      const b = await body(req);
      const t = find(b.id);
      if (!t) return send(res, 400, { error: 'Unknown button.' });
      console.log('action', b.action, t.name, b.monitor ? `display ${b.monitor}` : '');
      if (b.action === 'open' || b.action === 'restart') running.add(t.id);
      if (b.action === 'close' || b.action === 'kill') running.delete(t.id);
      return send(res, 200, { ok: true, message: { move: `Moved to display ${b.monitor}`, close: 'Closing', kill: 'Force quit', restart: 'Restarted', uninstall: `Uninstaller for ${t.name} is open on the PC.` }[b.action] || 'Opened' });
    }
    if (key === 'POST /control') {
      const b = await body(req);
      console.log('control', b.type, b.value);
      if (b.type === 'fan') fanProfile = b.value;
      if (b.type === 'rgb') rgb = b.value.toUpperCase();
      return send(res, 200, { ok: true, message: b.type === 'fan' ? `Fans: ${b.value}` : '' });
    }
    if (key === 'POST /endtask') {
      const b = await body(req);
      return send(res, 200, { ok: true, message: `Ended ${b.name}` });
    }
    if (key === 'POST /rename') {
      const b = await body(req);
      if (b.page) config.pages.find((x) => x.id === b.page).title = b.name;
      else find(b.id).name = b.name;
      return send(res, 200, layout());
    }
    if (key === 'PUT /tile') {
      const b = await body(req);
      const pg = config.pages.find((x) => x.id === b.page);
      const a = b.tile && apps.find((x) => x.id === b.tile.appId);
      pg.tiles[b.index] = a ? { id: 'c' + Math.random().toString(16).slice(2, 8), name: a.name, icon: 'pc', color: '#3A3A3C', app: a.name, appId: a.id, open: '', process: [] } : null;
      return send(res, 200, layout());
    }
    send(res, 404, { error: 'Not found.' });
  } catch (e) {
    send(res, 400, { error: e.message });
  }
}).listen(PORT, () => console.log(`mock GlassDeck PC on :${PORT}, PIN ${PIN}`));
