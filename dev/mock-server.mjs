// Pretend PC for working on the tablet UI without Windows.
//   node dev/mock-server.mjs            (PIN 123456, port 8787)
//   adb reverse tcp:8787 tcp:8787       (then use 127.0.0.1 in the app)
// It also serves ui/ at http://localhost:8787/ui/ for a desktop browser, and
// /ui/?mock=deck runs the deck app's UI on a fake Tauri bridge (dev/deck-mock.js).
import http from 'node:http';
import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { fromEnv } from './fake-display.mjs';

const root = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
const PIN = '123456';
const PAIR = { id: '6d6f636b70633031', key: 'mock-pair-key-for-development-only' };
const PORT = Number(process.env.PORT || 8787);
const config = JSON.parse(fs.readFileSync(path.join(root, 'pc/config.default.json'), 'utf8'));
const running = new Set(['spotify', 'discord', 'steam', 'chrome']);
let fanProfile = 'auto';
let rgb = '64D2FF';
// LIGHTS=unchecked: sizes typed into OpenRGB; LIGHTS=old: a PC server without /lights
const LIGHTS = process.env.LIGHTS || 'dark';
const lightHeaders = ['D_LED1', 'D_LED2'].map((zone, i) => ({ device: 'B550M GAMING X WIFI6', type: 'motherboard', zone, name: '', leds: LIGHTS === 'unchecked' ? [2, 7][i] : 0, max: 1024, checked: false, empty: false }));
let lightsBusyUntil = 0;
const lights = () => ({ ready: true, ok: true, busy: Date.now() < lightsBusyUntil, error: '', room: 256, headers: lightHeaders, effects: LIGHT_EFFECTS, parts: lightParts(), profiles: lightProfiles.map((p) => p.name), profile: lightProfile() });
const LIGHT_EFFECTS = ['off', 'static', 'breathing', 'cycle', 'rainbow', 'wave'];
const lightLooks = {}, lightProfiles = [];
const lightProfile = () => (lightProfiles.find((p) => JSON.stringify(p.looks) === JSON.stringify(lightLooks)) || { name: '' }).name;
const lightParts = () => [
  { device: 'Logitech G915', zone: '', type: 'keyboard', name: 'Logitech G915', leds: 117, effects: LIGHT_EFFECTS, count: [] },
  ...lightHeaders.filter((h) => h.leds).map((h) => ({ device: h.device, zone: h.zone, type: h.type, name: h.name || h.zone, leds: h.leds, effects: LIGHT_EFFECTS, count: h.checked ? [] : ['rainbow', 'wave'] })),
  { device: 'B550M GAMING X WIFI6', zone: '*', type: 'motherboard', name: 'Board', leds: 3, effects: LIGHT_EFFECTS.slice(0, 4), count: [] },
  { device: 'GeForce RTX 4070', zone: '', type: 'gpu', name: 'GeForce RTX 4070', leds: 1, effects: LIGHT_EFFECTS.slice(0, 4), count: [] },
].map((p) => ({ ...p, look: lightLooks[`${p.device}/${p.zone}`] || null }));
const lightsShown = () => { const e = [...new Set(lightParts().map((p) => (p.look ? p.look.effect : '')))]; return e.length > 1 ? 'mixed' : e[0]; };
const lightsState = () => ({ parts: lightParts().length, profile: lightProfile(), effect: lightsShown(), headers: lightHeaders.length, dark: lightHeaders.filter((h) => !h.leds && !h.empty).length, unchecked: lightHeaders.filter((h) => h.leds && !h.checked).length });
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

// his setup: portrait on the left, landscape (main) on the right
const monitors = [
  { index: 1, name: 'Left', portrait: true, primary: false, x: -1080, y: -400, width: 1080, height: 1920, work: { x: -1080, y: -400, width: 1080, height: 1872 } },
  { index: 2, name: 'Right', portrait: false, primary: true, x: 0, y: 0, width: 2560, height: 1440, work: { x: 0, y: 0, width: 2560, height: 1392 } },
];
const windows = [
  { id: '1001', title: 'Discord', process: 'Discord', x: -1080, y: -400, width: 1080, height: 936, max: false, min: false, monitor: 1 },
  { id: '1002', title: 'Spotify Premium', process: 'Spotify', x: -1080, y: 536, width: 1080, height: 936, max: false, min: false, monitor: 1 },
  { id: '1003', title: 'Elden Ring', process: 'eldenring', x: 0, y: 0, width: 2560, height: 1440, max: true, min: false, monitor: 2 },
  { id: '1004', title: 'Steam', process: 'steam', x: 300, y: 200, width: 1280, height: 800, max: false, min: false, monitor: 2 },
  { id: '1005', title: 'YouTube - Google Chrome', process: 'chrome', x: 1280, y: 0, width: 1280, height: 1392, max: false, min: false, monitor: 2 },
  { id: '1006', title: 'G HUB', process: 'lghub', x: 400, y: 300, width: 1100, height: 700, max: false, min: true, monitor: 2 },
];
function place(w, m, zone, fx, fy) {
  const a = m.work, hw = Math.floor(a.width / 2), hh = Math.floor(a.height / 2);
  const r = { full: [a.x, a.y, a.width, a.height], left: [a.x, a.y, hw, a.height], right: [a.x + hw, a.y, a.width - hw, a.height],
    top: [a.x, a.y, a.width, hh], bottom: [a.x, a.y + hh, a.width, a.height - hh], tl: [a.x, a.y, hw, hh], tr: [a.x + hw, a.y, a.width - hw, hh],
    bl: [a.x, a.y + hh, hw, a.height - hh], br: [a.x + hw, a.y + hh, a.width - hw, a.height - hh] }[zone];
  if (r) [w.x, w.y, w.width, w.height] = r;
  else {
    const nw = w.max ? a.width * 0.7 : Math.min(w.width, a.width), nh = w.max ? a.height * 0.7 : Math.min(w.height, a.height);
    w.x = Math.round(Math.max(a.x, Math.min(a.x + fx * a.width - nw / 2, a.x + a.width - nw)));
    w.y = Math.round(Math.max(a.y, Math.min(a.y + fy * a.height - nh / 2, a.y + a.height - nh)));
    w.width = Math.round(nw); w.height = Math.round(nh);
  }
  w.max = zone === 'full'; w.min = false; w.monitor = m.index;
  windows.splice(windows.indexOf(w), 1); windows.unshift(w);
}

const layout = () => ({
  host: 'GAMING-PC',
  pages: config.pages,
  monitors,
  closable: closable(),
  controls: {
    fanProfiles: config.controls.fanProfiles.map(({ id, name }) => (id === 'auto' ? { id, name: 'GIGABYTE' }
      : { id, name: curves[id].name || name, points: curves[id].points, source: curves[id].source, edited: !!curves[id].edited })),
    pumpModes: [['auto', 'GIGABYTE'], ['quiet', 'Quiet'], ['standard', 'Standard'], ['max', 'Max']].map(([id, name]) => ({ id, name })),
    rgbPresets: config.controls.rgbPresets,
  },
});

const sensors = () => ({
  ok: true,
  cpuTemp: wave(58, 8, 4000), gpuTemp: wave(64, 10, 5000), cpuLoad: wave(22, 15, 3000), gpuLoad: wave(40, 30, 3500), ram: 48,
  fans: [{ name: 'CPU Fan', rpm: Math.round(wave(1150, 200, 4000)) }, { name: 'System Fan #1', rpm: 820 }, { name: 'System Fan #2', rpm: 790 }, { name: 'GPU Fan', rpm: Math.round(wave(1500, 300, 5000)) }],
});

// A Gigabyte board with the AIO pump on CPU_OPT, like the real one is likely to be
const curves = {
  quiet: { points: [[40, 30], [60, 38], [72, 55], [80, 80], [85, 100]], source: 'max' },
  balanced: { points: [[40, 38], [60, 50], [72, 70], [80, 90], [85, 100]], source: 'max' },
  turbo: { points: [[40, 60], [60, 75], [70, 100]], source: 'max' },
};
let note = null, noteAt = null;
let pumpMode = 'auto';
let pumpId = '';
const PUMP_PCT = { quiet: 60, standard: 80, max: 100 };
const FAN_PCT = { auto: null, quiet: 38, balanced: 55, turbo: 85 };
const cooling = () => {
  const fp = FAN_PCT[fanProfile] ?? null;
  const pp = PUMP_PCT[pumpMode] ?? null;
  const heads = [
    ['/lpc/it8689e/0/control/0', 'CPU Fan', 1150], ['/lpc/it8689e/0/control/1', 'System Fan #1', 820],
    ['/lpc/it8689e/0/control/2', 'System Fan #2', 790], ['/lpc/it8689e/0/control/4', 'CPU Optional Fan', 2650],
  ].map(([id, name, base]) => {
    const isPump = pumpId ? id === pumpId : name === 'CPU Optional Fan';
    const pct = isPump ? (pp ?? 72) : (fp ?? 45);
    return { id, name, pct, rpm: Math.round(isPump ? base * (pct / 72) : wave(base * (pct / 45), 40, 3000)), pump: isPump };
  });
  const p = heads.find((h) => h.pump);
  return { ok: true, fanMode: fanProfile, pumpMode, pump: p ? { id: p.id, name: p.name, rpm: p.rpm, pct: p.pct } : null,
    pumpChosen: !!pumpId, liquidTemp: +wave(31.5, 1.5, 6000).toFixed(1), headers: heads, error: null,
    autoName: 'GIGABYTE', board: 'Gigabyte Technology Co., Ltd. B550M GAMING WIFI', note, noteAt };
};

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

// ------------------------------------------------------- soundboard & mixer
const sounds = { volume: 80, items: [
  ['Airhorn.mp3', 'Airhorn', '#ff6b6b', 3200], ['Bruh.mp3', 'Bruh', '', 900], ['Vine boom.mp3', 'Vine boom', '#5865f2', 1400],
  ['Sad trombone.mp3', 'Sad trombone', '#ffb689', 4100], ['Applause.wav', 'Applause', '#23a55a', 6000], ['Emotional damage.mp3', 'Emotional damage', '', 1800],
  ['Rizz.mp3', 'Rizz', '#c77dff', 1200],
].map(([file, name, color, len], i) => ({ file, name, color, volume: 100, kb: 40 + len / 50, len, hold: name === 'Applause', cat: ['Memes', 'Memes', 'Memes', 'Reactions', 'Reactions', '', 'Memes'][i] })),
categories: ['Memes', 'Reactions', 'Gaming', 'Anime', 'Custom'] };
const playing = new Map(); // file -> started at
const paused = new Map(); // file -> where it stands
const soundList = () => ({ folder: 'C:\\Users\\Tao\\Music\\GlassDeck Sounds', volume: sounds.volume, items: sounds.items.map(({ len, ...i }) => i),
  ...(process.env.MIX === 'old' ? {} : { categories: sounds.categories }) });
const nowPlaying = () => [...playing].flatMap(([file, t]) => {
  const it = sounds.items.find((i) => i.file === file);
  const pos = paused.has(file) ? paused.get(file) : Date.now() - t;
  if (!it || pos > it.len) { playing.delete(file); return []; }
  return [{ file, pos, len: it.len, paused: paused.has(file) }];
});
const mixer = {
  output: { devices: [{ id: 'o1', name: 'Speakers (Realtek(R) Audio)', default: true }, { id: 'o2', name: 'Headset (HyperX Cloud II)', default: false }, { id: 'o3', name: 'LG ULTRAGEAR (NVIDIA High Definition Audio)', default: false }], volume: 42, muted: false },
  input: { devices: [{ id: 'i1', name: 'Microphone (HyperX Cloud II)', default: true }, { id: 'i2', name: 'Microphone (Realtek(R) Audio)', default: false }], volume: 80, muted: false },
  apps: [['spotify', 'Spotify', 64, true], ['discord', 'Discord', 100, true], ['chrome', 'Google Chrome', 80, false], ['steam', 'Steam', 50, false], ['valorant', 'VALORANT', 70, true], ['system', 'System sounds', 30, false]]
    .map(([key, name, volume, active]) => ({ key, name, volume, muted: false, active })),
};

// Extra Display: the picture itself comes from dev/fake-display.mjs on port 8789
const display = process.env.DISPLAY_OLD ? null : fromEnv();
if (display) display.listen().catch((e) => console.log('no Extra Display:', e.message));

// voice chat: MIX=none has no virtual cable, MIX=old is a PC without /mix
const cableOut = { id: 'c1', name: 'CABLE Input (VB-Audio Virtual Cable)' };
const mix = { on: process.env.MIX === 'on', levels: { mic: 100, friends: 80, pc: 100 }, chosen: { mic: '', headset: '', cable: '' } };
let checkAt = 0;
function mixCheck() {
  if (!checkAt) return null;
  const t = Date.now() - checkAt, bad = process.env.CHECK === 'bad';
  const line = (key, after, ok, no) => ({ key, state: t < after ? 'wait' : no ? 'bad' : 'ok', text: t < after ? (key === 'mic' ? 'Say something into your mic' : '') : no || ok });
  return { done: t > 1200, lines: [
    line('mic', 600, 'Your mic is heard: Microphone (HyperX Cloud II)', bad && 'Microphone (HyperX Cloud II) is on but silent. Check the mute button on the mic or headset, and Microphone in the mixer.'),
    line('cable', 1200, 'The beep came out of CABLE Output (VB-Audio Virtual Cable). Pick that one in Discord.'),
    line('head', 1200, "Sound is playing on Headset (HyperX Cloud II). If you didn't hear a beep, pick another headset above.")] };
}
const mixDevices = { mic: () => mixer.input.devices, headset: () => mixer.output.devices, cable: () => (process.env.MIX === 'none' ? [] : [cableOut]) };
function mixState() {
  const side = (k) => {
    const list = mixDevices[k]();
    const now = list.find((d) => d.id === mix.chosen[k]) || list.find((d) => d.default) || list[0];
    return { chosen: mix.chosen[k], chosenName: mix.chosen[k] && now ? now.name : '', id: mix.on && now ? now.id : '', name: mix.on && now ? now.name : '',
      state: mix.on ? 'ok' : 'off', devices: list.map(({ id, name }) => ({ id, name })) };
  };
  return { ok: true, installed: mixDevices.cable().length > 0, on: mix.on, ready: mix.on, levels: { ...mix.levels, headset: sounds.volume },
    peaks: mix.on ? { mic: Math.round(Math.random() * 60), friends: Math.round(Math.random() * 70) } : { mic: 0, friends: 0 }, gaps: { mic: 0, headset: 0 },
    check: mixCheck(), cable: side('cable'), mic: side('mic'), headset: side('headset') };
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
  // the deck app's fake Tauri bridge: /ui/?mock=deck (dev/deck-mock.js says more)
  if (p === '/dev/deck-mock.js') return send(res, 200, fs.readFileSync(path.join(root, 'dev/deck-mock.js')), 'text/javascript');
  if (p === '/dev/deck-mock-pages.js') return send(res, 200, fs.readFileSync(path.join(root, 'dev/deck-mock-pages.js')), 'text/javascript');
  if (p === '/dev/i7-telemetry.json') return send(res, 200, JSON.parse(fs.readFileSync(path.join(root, 'protocol/v1/examples/system.TelemetryEvent.json'), 'utf8')));
  if (p === '/dev/mock-net.json') return send(res, 200, JSON.parse(fs.readFileSync(path.join(root, 'dev/mock-net.json'), 'utf8')));
  if ((p === '/ui' || p === '/ui/index.html') && url.searchParams.get('mock') === 'deck') {
    const html = fs.readFileSync(path.join(root, 'ui/index.html'), 'utf8')
      .replace('<script src="transport.js">', '<script src="/dev/deck-mock.js"></script>\n  <script src="/dev/deck-mock-pages.js"></script>\n  <script src="transport.js">');
    return send(res, 200, html, 'text/html');
  }
  if (p.startsWith('/ui')) {
    const f = path.join(root, 'ui', p.slice(3) || 'index.html');
    if (!f.startsWith(path.join(root, 'ui')) || !fs.existsSync(f)) return send(res, 404, { error: 'nope' });
    const type = { '.html': 'text/html', '.css': 'text/css', '.js': 'text/javascript', '.svg': 'image/svg+xml' }[path.extname(f)] || 'application/octet-stream';
    return send(res, 200, fs.readFileSync(f), type);
  }
  if (p === '/hello') {
    const nonce = url.searchParams.get('nonce');
    const proof = nonce ? crypto.createHmac('sha256', PAIR.key).update('glassdeck:' + nonce).digest('hex') : undefined;
    return send(res, 200, { app: 'GlassDeck', version: 'mock', host: 'GAMING-PC', mac: 'AA:BB:CC:DD:EE:FF', id: PAIR.id, proof });
  }
  const pin = req.headers['x-deck-pin'] || url.searchParams.get('pin');
  if (pin !== PIN) return send(res, 401, { error: 'Wrong PIN.' });
  await new Promise((r) => setTimeout(r, 60));
  try {
    const key = `${req.method} ${p}`;
    if (key === 'GET /layout') return send(res, 200, layout());
    if (key === 'GET /pair') return send(res, 200, PAIR);
    if (key === 'GET /state') return send(res, 200, { playing: nowPlaying(), running: [...running], sensors: sensors(), fanProfile, cooling: cooling(), rgb, ...(LIGHTS === 'old' ? {} : { lights: lightsState() }) });
    if (key === 'GET /sounds') return send(res, 200, soundList());
    if (key === 'POST /sound') {
      const b = await body(req);
      console.log('sound', b.op, b.file || b.url || b.value || '');
      const it = sounds.items.find((i) => i.file === b.file);
      let message = '';
      if (['play', 'start', 'stop'].includes(b.op)) { if (b.file) paused.delete(b.file); else paused.clear(); }
      if (b.op === 'start' && it) playing.set(b.file, Date.now());
      else if (b.op === 'holding') message = '';
      else if ((b.op === 'pause' || b.op === 'resume') && playing.has(b.file)) {
        if (b.op === 'pause') paused.set(b.file, Date.now() - playing.get(b.file));
        else { playing.set(b.file, Date.now() - paused.get(b.file)); paused.delete(b.file); }
      } else if (b.op === 'category') {
        if (!b.name) sounds.categories.push(b.to);
        else sounds.categories = sounds.categories.flatMap((c) => (c !== b.name ? [c] : b.to ? [b.to] : []));
        sounds.items.forEach((i) => { if (b.name && i.cat === b.name) i.cat = b.to || ''; });
      } else if (b.op === 'play') { if (playing.has(b.file)) playing.delete(b.file); else playing.set(b.file, Date.now()); }
      else if (b.op === 'stop') { if (b.file) playing.delete(b.file); else playing.clear(); }
      else if (b.op === 'update' && it) { if (b.name) it.name = b.name; if (b.volume != null) it.volume = b.volume; if (b.color != null) it.color = b.color; if (b.hold != null) it.hold = b.hold; if (b.cat != null) it.cat = b.cat; message = 'Saved'; }
      else if (b.op === 'move' && it) { sounds.items.splice(sounds.items.indexOf(it), 1); sounds.items.splice(b.index, 0, it); }
      else if (b.op === 'delete' && it) { sounds.items.splice(sounds.items.indexOf(it), 1); message = `Moved ${it.name} to the Recycle Bin`; }
      else if (b.op === 'volume') sounds.volume = b.value;
      else if (b.op === 'folder') message = 'The sounds folder is open on the PC';
      else if (b.op === 'import') {
        if (!/^https?:\/\//.test(b.url || '')) return send(res, 400, { error: 'Paste a link that starts with https://' });
        const name = b.name || decodeURIComponent(b.url.split('/').pop().replace(/\.\w+(\?.*)?$/, ''));
        sounds.items.push({ file: `${name}.mp3`, name, color: '', volume: 100, kb: 50, len: 2000 }); message = `Added ${name}`;
      } else return send(res, 400, { error: 'Unknown sound action.' });
      return send(res, 200, { ok: true, message, sounds: soundList() });
    }
    if (key === 'POST /sound/upload') {
      let n = 0; for await (const c of req) n += c.length;
      const name = (url.searchParams.get('name') || 'Sound').replace(/\.\w+$/, '');
      console.log('upload', name, n, 'bytes');
      sounds.items.push({ file: `${name}.mp3`, name, color: '', volume: 100, kb: Math.round(n / 1024), len: 2500 });
      return send(res, 200, { ok: true, message: `Added ${name}`, file: `${name}.mp3`, sounds: soundList() });
    }
    if (key === 'GET /lights' && LIGHTS !== 'old') return send(res, 200, lights());
    if (key === 'POST /lights' && LIGHTS !== 'old') {
      const b = await body(req);
      console.log('lights', b.op, b.zone || '', b.at || b.leds || '', b.name || '');
      if (b.op === 'profile') {
        const i = lightProfiles.findIndex((p) => p.name.toLowerCase() === b.name.toLowerCase());
        if (b.do !== 'save' && i < 0) return send(res, 400, { error: `There's no profile called ${b.name}.` });
        if (b.do === 'save' && !Object.keys(lightLooks).length) return send(res, 400, { error: 'Pick an effect first, then save it.' });
        if (b.do === 'save') lightProfiles.splice(i < 0 ? lightProfiles.length : i, 1, { name: b.name, looks: structuredClone(lightLooks) });
        if (b.do === 'use') Object.assign(lightLooks, structuredClone(lightProfiles[i].looks));
        if (b.do === 'delete') lightProfiles.splice(i, 1);
        return send(res, 200, { ok: true, message: b.do === 'use' ? b.name : `${b.do === 'save' ? 'Saved' : 'Deleted'} ${b.name}`, lights: lights() });
      }
      if (b.op === 'look') {
        const to = lightParts().filter((p) => b.all || (p.device === b.device && p.zone === b.zone));
        const guess = to.find((p) => p.count.includes(b.effect));
        if (guess) return send(res, 400, { error: `Check the number of LEDs on ${guess.name} first.` });
        for (const p of to) lightLooks[`${p.device}/${p.zone}`] = { effect: p.effects.includes(b.effect) ? b.effect : b.effect === 'rainbow' ? 'cycle' : 'breathing', color: b.color, brightness: b.brightness, speed: b.speed };
        lightsBusyUntil = Date.now() + 200;
        return send(res, 200, { ok: true, message: '', lights: lights() });
      }
      const h = lightHeaders.find((x) => x.device === b.device && x.zone === b.zone);
      if (b.op !== 'cancel' && !h) return send(res, 400, { error: "OpenRGB can't see that header right now." });
      if (b.op === 'set') Object.assign(h, { leds: b.leds, name: b.name || '', checked: true, empty: false });
      if (b.op === 'empty') Object.assign(h, { leds: 0, name: b.name || '', checked: false, empty: true });
      if (b.op !== 'find') lightsBusyUntil = Date.now() + 600;
      return send(res, 200, { ok: true, message: b.op === 'set' ? `${b.name || b.zone}: ${b.leds} LEDs` : b.op === 'empty' ? `${b.zone}: nothing plugged in` : '', lights: lights() });
    }
    if (key === 'GET /mixer') return send(res, 200, { ok: true, ...mixer, apps: mixer.apps.map((a) => ({ ...a, active: a.active && Math.random() > 0.1 })) });
    if (key === 'POST /mixer') {
      const b = await body(req);
      console.log('mixer', b.op, b.flow ?? '', b.key || b.id || '', b.value ?? '');
      const side = b.flow === 1 ? mixer.input : mixer.output;
      let message = '';
      if (b.op === 'volume') side.volume = b.value;
      else if (b.op === 'mute') side.muted = b.value;
      else if (b.op === 'appvolume' || b.op === 'appmute') {
        const a = mixer.apps.find((x) => x.key === b.key);
        if (!a) return send(res, 400, { error: "That app isn't playing sound any more." });
        if (b.op === 'appvolume') a.volume = b.value; else a.muted = b.value;
      } else if (b.op === 'device') {
        side.devices.forEach((d) => { d.default = d.id === b.id; });
        message = `${b.flow === 1 ? 'Mic' : 'Sound'}: ${side.devices.find((d) => d.id === b.id).name}`;
      }
      return send(res, 200, { ok: true, message, mixer: { ok: true, ...mixer } });
    }
    if (p === '/mix' && process.env.MIX !== 'old') {
      if (req.method === 'GET') return send(res, 200, mixState());
      const b = await body(req);
      console.log('mix', b.op, b.key || '', b.value ?? b.id ?? '');
      let message = '';
      if (b.op === 'on') {
        if (b.value && !mixState().installed) return send(res, 400, { error: 'There is no virtual microphone on this PC yet. Run install.cmd on the PC to add VB-CABLE.' });
        mix.on = b.value === true; playing.clear(); message = mix.on ? 'Friends can hear the soundboard' : 'Voice chat sound is off';
      } else if (b.op === 'check') {
        if (!mix.on) return send(res, 400, { error: 'Turn it on first.' });
        checkAt = Date.now();
      } else if (b.op === 'level' && b.key === 'headset') sounds.volume = b.value;
      else if (b.op === 'level' && b.key in mix.levels) mix.levels[b.key] = b.value;
      else if (b.op === 'device' && b.key in mix.chosen) { mix.chosen[b.key] = b.id; message = (mixDevices[b.key]().find((d) => d.id === b.id) || { name: 'Follows Windows' }).name; }
      else return send(res, 400, { error: 'Unknown voice chat action.' });
      return send(res, 200, { ok: true, message, mix: mixState() });
    }
    if (key === 'GET /health') return send(res, 200, health());
    if (key === 'GET /processes') return send(res, 200, procs());
    if (key === 'GET /windows') return send(res, 200, { monitors, windows });
    if (key === 'POST /windows/closeall') {
      const keep = ['LibreHardwareMonitor', 'OpenRGB', 'FanControl'];
      const gone = windows.filter((w) => !keep.includes(w.process) && !/GlassDeck/.test(w.title));
      gone.forEach((w) => windows.splice(windows.indexOf(w), 1));
      console.log('close all', gone.length);
      return send(res, 200, { ok: true, closed: gone.length, message: gone.length ? `Closing ${gone.length} app${gone.length === 1 ? '' : 's'}` : 'Nothing to close' });
    }
    if (key === 'POST /window') {
      const b = await body(req);
      const w = windows.find((x) => x.id === b.id);
      if (!w) return send(res, 400, { error: 'That window has closed.' });
      console.log('window', b.op, w.title, b.zone || '', b.monitor || '');
      if (b.op === 'minimize') { w.min = true; return send(res, 200, { ok: true, message: 'Minimised' }); }
      if (b.op === 'close') { windows.splice(windows.indexOf(w), 1); return send(res, 200, { ok: true, message: 'Closing window' }); }
      if (b.op === 'focus') { w.min = false; windows.splice(windows.indexOf(w), 1); windows.unshift(w); return send(res, 200, { ok: true, message: '' }); }
      const m = monitors.find((x) => x.index === b.monitor);
      if (!m) return send(res, 400, { error: `There is no display ${b.monitor}.` });
      place(w, m, b.zone, b.fx, b.fy);
      return send(res, 200, { ok: true, message: '' });
    }
    if (display && key === 'GET /display') return send(res, 200, display.status());
    if (display && key === 'POST /display') return send(res, 200, display.post(await body(req)));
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
      if (b.type === 'pump') pumpMode = b.value;
      if (b.type === 'pumpheader') pumpId = b.value;
      if (b.type === 'fancurve') {
        const v = JSON.parse(b.value);
        if (v.reset) curves[v.id] = { ...curves[v.id], edited: false };
        else curves[v.id] = { points: v.points, source: v.source, name: v.name, edited: true };
      }
      if (b.type === 'rgb') rgb = b.value.toUpperCase();
      const msg = { fan: `Fans: ${b.value}`, pump: `Pump: ${b.value}`, pumpheader: b.value ? 'Pump header saved' : 'Pump header: automatic' }[b.type] || '';
      return send(res, 200, { ok: true, message: msg });
    }
    if (key === 'POST /dev/gcc') { // pretend GIGABYTE Control Center took over
      fanProfile = 'auto'; note = 'Something else changed the fans (GIGABYTE Control Center?), so the tablet handed them back to GIGABYTE.'; noteAt = new Date().toISOString();
      return send(res, 200, { ok: true });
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
