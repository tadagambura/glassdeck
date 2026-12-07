/* A fake deck app for the browser: the Tauri bridge (invoke + event.listen)
   with canned answers, so the deck UI (ui/deck*.js) runs without Windows,
   without a PC and without keys. For screenshots and trying pages.

   node dev/mock-server.mjs          (or PORT=8850 node dev/mock-server.mjs)
   open http://localhost:<port>/ui/?mock=deck

   The mock server adds this script to index.html only for ?mock=deck; the
   app itself never loads it. Options in the URL:
     &pcs=0       start with no paired PC (first run: the Add a PC sheet)
     &trial=3     a monitor layout goes back after 3 s instead of 15 unless kept
     &offline=1   the PC doesn't answer (the offline banner, Wake PC)
     &tele=i7    Sys Health shows a real reading taken on the i7
     &tele=windows  telemetry shaped like the Windows agent's (GPU use, no GPU temperature)
     &tele=windows-bare  the same, when Windows shares no temperatures or GPU use

   Pages add their own answers, in the console or a dev script:
     GD_MOCK.on('process.list', (params) => ({ processes: [...] }))   a method
     GD_MOCK.on('power.shutdown', GD_MOCK.confirm(() => ({})))        asks first (-32004)
     GD_MOCK.topic('audio.levels', (emit) => { const t = setInterval(() => emit({...}), 500); return () => clearInterval(t); })
     GD_MOCK.blob('/v1/blob/icon-firefox', 'image/png', bytes)        for GD.getBlob
     GD_MOCK.caps([{ id: 'process.list', status: 'available' }, ...]) replace the capability list
   GD_MOCK.calls lists every invoke as [cmd, args]; GD_MOCK.uploads holds put bytes. */
'use strict';

(function () {
  const q = new URLSearchParams(location.search);
  const listeners = {};
  const emit = (event, payload) => (listeners[event] || []).slice().forEach((f) => f({ event, payload }));
  const KEY = 'gd.mock.hosts';
  const PC = { id: 'ab'.repeat(32), name: 'i7', addr: '192.168.1.50:8788', can_wake: true };
  if (q.get('pcs') === '0' && !sessionStorage.getItem('gd.mock.started')) localStorage.setItem(KEY, '[]');
  sessionStorage.setItem('gd.mock.started', '1');
  let hosts = JSON.parse(localStorage.getItem(KEY) || 'null') || [PC];
  let awake = q.get('offline') !== '1';
  // ?away=1: the i7 sleeps; the N95 is on and can wake it (deck-refresh.js)
  const away = q.get('away') === '1';
  const N95 = { id: 'cd'.repeat(32), name: 'n95', addr: 'n95.tail0000.ts.net:8788', can_wake: true };
  if (away) { hosts = [PC, N95]; awake = false; }
  const known = [{ host: 'i7', ip: '192.168.1.50', can_wake: true, can_shutdown: true }];
  const up = (id) => awake || (away && id === N95.id);
  const save = () => localStorage.setItem(KEY, JSON.stringify(hosts));

  let caps = [
    'system.telemetry', 'system.sensors', 'system.gpu', 'process.list', 'audio.mixer', 'media.mpris',
    'soundboard', 'soundboard.upload', 'apps.launch', 'apps.icons', 'power.lock', 'power.suspend', 'power.reboot', 'power.shutdown',
    'display.virtual', 'display.monitors', 'apps.windows', 'services', 'net.snapshot', 'net.connections', 'hub.history', 'hub.boards',
  ].map((id) => ({ id, status: 'available', consent: 'none', operations: [], note: null }));
  // &oldpc=1: an agent from before snapping windows (move_window only)
  caps.find((c) => c.id === 'apps.windows').operations = q.get('oldpc') ? ['windows', 'move_window']
    : ['windows', 'move_window', 'arrange_window', 'window_action', 'close_window'];
  // &oldpc=1: no saved layouts either
  caps.find((c) => c.id === 'display.monitors').operations = ['monitors', 'arrange', 'keep', 'revert'].concat(q.get('oldpc') ? [] : ['profiles', 'save_profile', 'apply_profile', 'delete_profile']);
  const MOCK_METHODS = [
    ['apps.windows', 'apps.windows', 'read'], ['apps.move_window', 'apps.windows', 'benign'],
    ['apps.arrange_window', 'apps.windows', 'benign'], ['apps.window_action', 'apps.windows', 'benign'], ['apps.close_window', 'apps.windows', 'consequential'],
    ['apps.icon_token', 'apps.launch', 'read'], ['apps.launch', 'apps.launch', 'benign'], ['apps.list', 'apps.launch', 'read'],
    ['media.next', 'media', 'benign'], ['media.play_pause', 'media', 'benign'], ['media.players', 'media', 'read'], ['media.prev', 'media', 'benign'],
    ['power.cancel', 'power.shutdown', 'benign'], ['power.lock', 'power.lock', 'benign'], ['power.reboot', 'power.shutdown', 'destructive'],
    ['power.shutdown', 'power.shutdown', 'destructive'], ['power.suspend', 'power.shutdown', 'destructive'],
    ['process.end', 'process.kill', 'consequential'], ['process.list', 'monitor.read', 'read'], ['system.info', 'monitor.read', 'read'],
    ['services.list', 'monitor.read', 'read'], ['net.snapshot', 'monitor.read', 'read'], ['net.connections', 'monitor.read', 'read'], ['hub.history', 'hub.sync', 'read'], ['hub.boards_get', 'hub.sync', 'read'], ['hub.boards_put', 'hub.sync', 'benign'], ['services.start', 'services.control', 'consequential'], ['services.stop', 'services.control', 'consequential'],
    ['services.restart', 'services.control', 'consequential'], ['services.enable', 'services.manage', 'destructive'], ['services.disable', 'services.manage', 'destructive'],
  ].map(([method, scope, risk]) => ({ method, scope, risk }));
  const hello = () => ({
    protocol: { major: 1, minor: 0 },
    host: { id: PC.id, facts: { os: 'linux', os_version: 'Ubuntu 26.04 LTS', hostname: PC.name, desktop: { kind: 'gnome', version: '50.1', server: 'wayland' } }, macs: ['02:00:00:00:00:01'] },
    device: { id: 'cd'.repeat(32), name: 'ELITEBOOK', scopes: ['apps.launch', 'audio', 'media', 'monitor.read', 'power.lock', 'display.configure', 'apps.windows'] },
    capabilities: caps,
    // what a current agent sends; &oldpc=1 leaves it out, like an older one
    ...(new URLSearchParams(location.search).get('oldpc') ? {} : { methods: MOCK_METHODS }),
  });

  // telemetry that moves a little, shaped like the agent's system.telemetry
  let tick = 0;
  const telemetry = () => {
    const w = (base, span) => +(base + span * Math.sin(tick / 3 + base)).toFixed(1);
    return {
      cpu: { util_pct: w(12, 6), per_core_pct: Array.from({ length: 16 }, (_, i) => w(8 + i, 6)), temp_c: w(42, 3), freq_mhz: 2400, load_avg: [1.2, 1.4, 1.5] },
      gpus: [{ name: 'NVIDIA GeForce RTX 3060', util_pct: w(9, 5), temp_c: w(48, 2), fan_pct: 0, power_w: 31.5, mem_used_bytes: 2.1e9, mem_total_bytes: 12.9e9 }],
      memory: { used_bytes: 1.9e10, total_bytes: 3.3e10, swap_used_bytes: 1e9, swap_total_bytes: 8.6e9 },
      disks: [{ name: 'nvme0n1', mount: '/', total_bytes: 9.8e11, free_bytes: 3.9e11, read_bps: 1.2e5, write_bps: 3.4e5, temp_c: 30 }],
      net: [{ iface: 'eno1', kind: 'ethernet', up: true, rx_bps: 5.1e4, tx_bps: 1.2e4 }],
      temps: [{ id: 'hwmon:coretemp:temp1', chip: 'coretemp', label: 'Package id 0', value_c: w(42, 3) }],
      fans: [{ id: 'hwmon:nct6687:fan1', chip: 'nct6687', label: 'CPU Fan', note: null, rpm: 0 },
        { id: 'hwmon:nct6687:fan5', chip: 'nct6687', label: 'CPU FAN', note: 'AIO: pump + 2 radiator fans', rpm: Math.round(w(900, 80)) },
        { id: 'hwmon:nct6687:fan7', chip: 'nct6687', label: 'SYS FAN', note: 'Case fan at the back', rpm: 1800 }],
      uptime_s: 360000 + tick,
    };
  };

  // bottom to top, as the GNOME extension lists them
  const MOCK_WINS = [
    { id: 14, title: 'Downloads', app_id: 'org.gnome.Nautilus.desktop', app_name: 'Files', connector: 'DP-1', x: 1380, y: 700, width: 1000, height: 650, minimized: false, maximized: false, focused: false },
    { id: 11, title: 'glassdeck — Visual Studio Code', app_id: 'code.desktop', app_name: 'Visual Studio Code', connector: 'DP-1', x: 0, y: 32, width: 1280, height: 1408, minimized: false, maximized: false, focused: false },
    { id: 13, title: 'Discord', app_id: 'discord.desktop', app_name: 'Discord', connector: 'DP-1', x: 0, y: 0, width: 0, height: 0, minimized: true, maximized: false, focused: false },
    { id: 12, title: 'Spotify Premium', app_id: 'spotify.desktop', app_name: 'Spotify', connector: 'HDMI-1', x: 2560, y: 212, width: 1920, height: 1048, minimized: false, maximized: true, focused: false },
    { id: 15, title: 'GlassDeck · Pull requests — Mozilla Firefox', app_id: 'firefox_firefox.desktop', app_name: 'Firefox', connector: 'DP-1', x: 1280, y: 32, width: 1280, height: 1408, minimized: false, maximized: false, focused: true },
  ];
  const MOCK_MONS = { 'DP-1': [0, 32, 2560, 1408], 'HDMI-1': [2560, 212, 1920, 1048] }; // work areas (top bar on each)
  const ZONE = { left: [0, 0, 0.5, 1], right: [0.5, 0, 0.5, 1], top: [0, 0, 1, 0.5], bottom: [0, 0.5, 1, 0.5],
    tl: [0, 0, 0.5, 0.5], tr: [0.5, 0, 0.5, 0.5], bl: [0, 0.5, 0.5, 0.5], br: [0.5, 0.5, 0.5, 0.5] };
  const gone = () => { throw Object.assign(new Error('That window or screen isn\'t there any more.'), { kind: 'rpc', code: -32011 }); };
  const raise = (w) => { MOCK_WINS.forEach((x) => { x.focused = false; }); w.focused = true; w.minimized = false; MOCK_WINS.splice(MOCK_WINS.indexOf(w), 1); MOCK_WINS.push(w); };
  // the monitors' layout, its trial (back after 15 s, or &trial=, unless kept) and the saved ones
  const logical = (...s) => s.map(([connector, mode, x, y, transform, primary]) => ({ x, y, scale: 1, transform, primary, monitors: [{ connector, mode }] }));
  const DP = ['DP-1', '2560x1440@60'], HDMI = ['HDMI-1', '1920x1080@60'];
  const trialS = Number(q.get('trial')) || 15;
  let layout = logical([...DP, 0, 0, 0, true], [...HDMI, 2560, 180, 0, false]), trial = null;
  let saved = [{ name: 'Desk', logical: layout, missing: [] }, { name: 'Portrait', logical: logical([...DP, 0, 240, 0, true], [...HDMI, 2560, 0, 1, false]), missing: [] },
    { name: 'Sofa', logical: [], missing: ['Samsung TV'] }];
  const isNamed = (p) => (x) => x.name.toLowerCase() === p.name.trim().toLowerCase();
  const profiles = () => ({ profiles: saved.map((x) => ({ name: x.name, current: JSON.stringify(x.logical) === JSON.stringify(layout), missing: x.missing })) });
  const rpcFail = (message, code) => { throw Object.assign(new Error(message), { kind: 'rpc', code }); };
  const tryLayout = (next) => {
    if (trial) rpcFail('Keep or undo the last layout change first.', -32602);
    trial = { prev: layout, timer: setTimeout(() => settle(false), trialS * 1000) };
    layout = next;
    return { revert_after_s: trialS };
  };
  const settle = (keep) => {
    if (!trial) rpcFail('There\'s no layout change waiting. It may have been undone already.', -32011);
    clearTimeout(trial.timer);
    // GD_MOCK.stuck: GNOME refuses the old layout
    if (!keep && !GD_MOCK.stuck) layout = trial.prev;
    trial = null;
    return {};
  };
  const methods = new Map([
    ['display.arrange', (p) => tryLayout(p.logical)],
    ['display.keep', () => settle(true)],
    ['display.revert', () => settle(false)],
    ['display.profiles', profiles],
    ['display.save_profile', (p) => {
      const i = saved.findIndex(isNamed(p)), one = { name: p.name.trim(), logical: layout, missing: [] };
      if (i < 0) saved.push(one); else saved[i] = one;
      return profiles();
    }],
    ['display.apply_profile', (p) => tryLayout((saved.find(isNamed(p)) || rpcFail('There\'s no saved layout by that name.', -32011)).logical)],
    ['display.delete_profile', (p) => { saved = saved.filter((x) => !isNamed(p)(x)); return profiles(); }],
    ['power.lock', () => ({})],
    ['display.start', (p) => ({ id: 'v1', stream: { path: '/v1/stream/mock-' + Date.now(), expires_s: 60 }, width: p.width, height: p.height, codec: 'avc1.42E01F' })],
    ['display.stop', () => ({})],
    ['apps.windows', () => ({ windows: MOCK_WINS })],
    ['apps.move_window', (p) => {
      const w = MOCK_WINS.find((x) => x.id === p.id);
      const a = MOCK_MONS[p.monitor];
      if (!w || !a) gone();
      w.connector = p.monitor;
      if (!w.maximized) { w.x = a[0] + Math.round(Math.max(0, p.fx) * (a[2] - w.width)); w.y = a[1] + Math.round(Math.max(0, p.fy) * (a[3] - w.height)); }
      raise(w);
      return { ok: true };
    }],
    ['apps.arrange_window', (p) => {
      const w = MOCK_WINS.find((x) => x.id === p.id);
      const a = MOCK_MONS[p.monitor];
      if (!w || !a) gone();
      const wasMax = w.maximized;
      w.connector = p.monitor;
      w.maximized = p.zone === 'full';
      if (p.zone === 'full') Object.assign(w, { x: a[0], y: a[1], width: a[2], height: a[3] });
      else if (p.zone === 'move') {
        const nw = Math.min(a[2], wasMax || !w.width ? Math.round(a[2] * 0.7) : w.width), nh = Math.min(a[3], wasMax || !w.height ? Math.round(a[3] * 0.7) : w.height);
        const x = Math.round(a[0] + p.fx * a[2] - nw / 2), y = Math.round(a[1] + p.fy * a[3] - nh / 2);
        Object.assign(w, { width: nw, height: nh, x: Math.max(a[0], Math.min(x, a[0] + a[2] - nw)), y: Math.max(a[1], Math.min(y, a[1] + a[3] - nh)) });
      } else {
        const z = ZONE[p.zone];
        Object.assign(w, { x: a[0] + Math.round(z[0] * a[2]), y: a[1] + Math.round(z[1] * a[3]), width: Math.round(z[2] * a[2]), height: Math.round(z[3] * a[3]) });
      }
      raise(w);
      return { ok: true };
    }],
    ['apps.window_action', (p) => {
      const w = MOCK_WINS.find((x) => x.id === p.id);
      if (!w) gone();
      if (p.action === 'focus') raise(w);
      else if (p.action === 'minimize') { w.minimized = true; w.focused = false; }
      return { ok: true };
    }],
    ['apps.close_window', (p) => {
      const i = MOCK_WINS.findIndex((x) => x.id === p.id);
      if (i < 0) gone();
      MOCK_WINS.splice(i, 1);
      return { ok: true };
    }],
    ['display.monitors', () => {
      const m = (connector, name, w, h, builtin) => ({ connector, name, builtin, virtual: false,
        modes: [{ id: `${w}x${h}@60`, width: w, height: h, refresh: 60, preferred: true, current: true, scales: [1, 1.25, 1.5, 2] }] });
      return { can_change: true, layout_mode: 1, revert_after_s: trialS, pending: !!trial,
        monitors: [m('DP-1', 'Dell U2720Q', 2560, 1440, false), m('HDMI-1', 'LG 24GN600', 1920, 1080, false)],
        logical: layout };
    }],
  ]);
  // &tele=i7 replays a real reading from the i7 (protocol/v1/examples); &tele=windows
  // and windows-bare have the Windows agent's shape (portable.rs), values made up
  const teleMode = new URLSearchParams(location.search).get('tele');
  let i7 = null;
  if (teleMode === 'i7') fetch('/dev/i7-telemetry.json').then((r) => r.json()).then((j) => { i7 = j; });
  if (teleMode === 'windows-bare') {
    caps = caps.map((c) => (c.id === 'system.sensors' ? { ...c, status: 'degraded', note: "This PC doesn't share its temperature sensors with GlassDeck." }
      : c.id === 'system.gpu' ? { ...c, status: 'degraded', note: "Windows doesn't share this graphics card's use, so it's left out." } : c));
  }
  const reading = () => {
    if (teleMode === 'i7') return i7 || { error: 'Loading the i7 reading…' };
    const t = telemetry();
    if (teleMode === 'windows' || teleMode === 'windows-bare') {
      const bare = teleMode === 'windows-bare';
      t.cpu.load_avg = []; t.fans = [];
      t.gpus = [{ name: 'Intel(R) Iris(R) Xe Graphics', util_pct: bare ? null : t.gpus[0].util_pct, temp_c: null, fan_pct: null, power_w: null, mem_used_bytes: bare ? null : 9.1e8, mem_total_bytes: null }];
      if (bare) { t.cpu.temp_c = null; t.temps = []; } else t.temps = [{ id: 'acpi:tz0', chip: 'acpi', label: 'CPU zone', value_c: t.cpu.temp_c }];
      t.disks = [{ name: 'C:', mount: 'C:\\', total_bytes: 2.55e11, free_bytes: 1.02e11, read_bps: null, write_bps: null, temp_c: null }];
    }
    return t;
  };
  const topics = new Map([['system.telemetry', (send) => { const t = setInterval(() => { tick++; send(reading()); }, 1000); send(reading()); return () => clearInterval(t); }]]);
  const blobs = new Map();
  const subs = new Map();
  let nextSub = 1;
  let pairing = null;

  const fail = (kind, message, extra = {}) => { throw Object.assign({ kind, message, code: null, data: null }, extra); };
  const online = (id) => { if (!up(id)) fail('connect', "Can't reach the PC."); };

  const H = {
    gd_device_name: () => 'ELITEBOOK',
    gd_hosts: () => hosts.map((h) => Object.assign({}, h, { online: up(h.id) })),
    gd_refresh: () => new Promise((r) => setTimeout(() => r(H.gd_hosts()), 1200)),
    gd_hello: ({ host }) => { online(host); return hello(); },
    gd_call: async ({ host, method, params }) => {
      online(host);
      if (away && host === N95.id) {
        if (method === 'net.wake') { setTimeout(() => { awake = true; }, q.get('nowake') ? 1e9 : 6000); return { host: params.host, done: true, detail: `Wake packet sent from this PC to ${params.host}` }; }
        if (method === 'net.snapshot') return Object.assign(await methods.get(method)({}), { known });
      }
      const f = methods.get(method);
      if (!f) fail('rpc', "This PC doesn't know that command.", { code: -32601 });
      return f(params || {});
    },
    gd_subscribe: ({ host, topic, params }) => {
      online(host);
      const f = topics.get(topic);
      if (!f) fail('rpc', "This PC doesn't know that topic.", { code: -32601 });
      const sub = 'd' + nextSub++;
      subs.set(sub, f((data) => emit('gd:event', { sub, data }), params || {}) || (() => {}));
      return sub;
    },
    gd_unsubscribe: ({ sub }) => { const stop = subs.get(sub); if (stop) stop(); subs.delete(sub); return null; },
    gd_pair: ({ addr, code }) => new Promise((resolve, reject) => {
      if (code !== '123456') { setTimeout(() => reject({ kind: 'pairing', message: 'The code is wrong or expired. (The mock takes 123456.)' }), 400); return; }
      pairing = { resolve, reject, addr };
      setTimeout(() => emit('gd:pair-words', { words: ['tulip', 'canyon', 'mosaic', 'ember'] }), 400);
    }),
    gd_pair_confirm: ({ matches }) => {
      const p = pairing;
      if (!p) return false;
      pairing = null;
      if (!matches) { p.reject({ kind: 'pairing', message: "Stopped: the words didn't match." }); return true; }
      emit('gd:pair-status', { stage: 'approve_on_pc' });
      setTimeout(() => {
        hosts = [Object.assign({}, PC, { addr: /:\d+$/.test(p.addr) ? p.addr : p.addr + ':8788' })];
        save();
        p.resolve(Object.assign({}, hosts[0], { online: false }));
      }, 1500);
      return true;
    },
    gd_forget: ({ host }) => { hosts = hosts.filter((h) => h.id !== host); save(); return null; },
    gd_discover: () => new Promise((r) => setTimeout(() => r([
      { name: PC.name, id: PC.id, addrs: [PC.addr], paired: hosts.some((h) => h.id === PC.id) },
      { name: 'office-pc', id: 'ef'.repeat(32), addrs: ['192.168.1.77:8788'], paired: false },
    ]), 800)),
    gd_local_net: () => [{ name: 'Wi-Fi', network: 'Mock cafe', ip: '10.1.2.3', gateway: '10.1.2.1' }],
    gd_wake: () => { setTimeout(() => { awake = true; }, 8000); return null; },
    gd_get_blob: ({ path }) => {
      online();
      const b = blobs.get(path);
      if (!b) fail('refused', 'That link expired. Ask for it again.');
      const m = new TextEncoder().encode(b.mime);
      const out = new Uint8Array(1 + m.length + b.bytes.length);
      out[0] = m.length; out.set(m, 1); out.set(b.bytes, 1 + m.length);
      return out.buffer;
    },
    gd_put_blob: (bytes, opts) => {
      online();
      const path = opts && opts.headers && opts.headers['gd-path'];
      if (!path || !path.startsWith('/v1/blob/')) fail('rpc', "That isn't a blob path from the PC.");
      if (bytes.length > 32 << 20) fail('refused', 'The file is too big.');
      GD_MOCK.uploads.push({ path, bytes });
      return null;
    },
    gd_stream_open: ({ path, onEvent }, opts) => {
      online();
      const start = GD_MOCK.calls.slice().reverse().find((c) => c[0] === 'gd_call' && c[1].method === 'display.start');
      const p = (start && start[1].params) || { width: 1280, height: 800 };
      const id = 's' + nextSub++;
      streams.set(id, fakeDisplay(p.width, p.height, (m) => onEvent.onmessage(m)));
      return id;
    },
    gd_stream_send: ({ stream, text }) => {
      const s = streams.get(stream);
      if (!s) fail('closed', 'The display stream closed.');
      const m = JSON.parse(text);
      GD_MOCK.input.push(m);
      s.input(m);
      return null;
    },
    gd_stream_close: ({ stream }) => { const s = streams.get(stream); if (s) s.stop(); streams.delete(stream); return null; },
    deck_fullscreen: ({ on }) => on,
    deck_keep_awake: () => null,
    deck_remote_desktop: () => null,
  };

  // Extra Display: a fake desktop, really H.264-encoded by the browser, so the
  // deck's WebCodecs path runs for real. Input is echoed as the pointer.
  const streams = new Map();
  function fakeDisplay(w, h, out) {
    w = Math.min(w, 1920); h = Math.min(h, 1200); // keep the mock light
    const c = new OffscreenCanvas(w, h);
    const g = c.getContext('2d');
    const msg = (type, payload) => {
      const b = payload instanceof Uint8Array ? payload : new TextEncoder().encode(JSON.stringify(payload));
      const u = new Uint8Array(1 + b.length); u[0] = type; u.set(b, 1); out(u.buffer);
    };
    let wantKey = true, n = 0, touch = null, stopped = false;
    const enc = new VideoEncoder({
      output: (chunk) => {
        if (stopped) return;
        const u = new Uint8Array(9 + chunk.byteLength);
        u[0] = chunk.type === 'key' ? 2 : 3;
        new DataView(u.buffer).setBigUint64(1, BigInt(chunk.timestamp));
        chunk.copyTo(u.subarray(9));
        out(u.buffer);
      },
      error: (e) => console.warn('mock encoder', e),
    });
    enc.configure({ codec: 'avc1.42E01F', width: w, height: h, avc: { format: 'annexb' }, latencyMode: 'realtime', framerate: 30, bitrate: 4e6 });
    msg(1, { codec: 'avc1.42E01F', width: w, height: h });
    // a small arrow, sent once as the pointer's shape
    const ac = new OffscreenCanvas(16, 24), ag = ac.getContext('2d');
    ag.fillStyle = '#fff'; ag.strokeStyle = '#000'; ag.beginPath(); ag.moveTo(1, 1); ag.lineTo(1, 20); ag.lineTo(6, 15); ag.lineTo(10, 23); ag.lineTo(13, 22); ag.lineTo(9, 14); ag.lineTo(15, 14); ag.closePath(); ag.fill(); ag.stroke();
    let shape = null;
    ac.convertToBlob().then((b) => b.arrayBuffer()).then((a) => { shape = { png: btoa(String.fromCharCode(...new Uint8Array(a))), hx: 1, hy: 1 }; });
    const timer = setInterval(() => {
      if (enc.encodeQueueSize > 2) return;
      const grd = g.createLinearGradient(0, 0, w, h); grd.addColorStop(0, '#1d3557'); grd.addColorStop(1, '#2a9d8f');
      g.fillStyle = grd; g.fillRect(0, 0, w, h);
      g.fillStyle = 'rgba(20,20,24,.92)'; g.fillRect(w * 0.1, h * 0.12, w * 0.5, h * 0.55);
      g.fillStyle = '#333'; g.fillRect(w * 0.1, h * 0.12, w * 0.5, 34);
      g.fillStyle = '#eee'; g.font = `${Math.round(h / 30)}px sans-serif`;
      g.fillText('Virtual monitor · ' + w + '×' + h, w * 0.1 + 14, h * 0.12 + 24);
      g.fillText(new Date().toLocaleTimeString(), w * 0.1 + 14, h * 0.3);
      g.fillText('frame ' + n, w * 0.1 + 14, h * 0.38);
      if (touch) { g.fillStyle = 'rgba(255,200,0,.8)'; g.beginPath(); g.arc(touch.x * w, touch.y * h, 24, 0, 7); g.fill(); }
      const f = new VideoFrame(c, { timestamp: n * 33333 });
      enc.encode(f, { keyFrame: wantKey || n % 60 === 0 });
      wantKey = false; n++;
      f.close();
    }, 33);
    return {
      input(m) {
        if (m.t === 'keyframe') wantKey = true;
        if (m.t === 'touch') touch = m.phase === 'up' || m.phase === 'cancel' ? null : m;
        if (m.t === 'pointer') {
          // the shape goes with the first position only, like the PC does
          msg(4, Object.assign({ x: m.x * w, y: m.y * h, visible: true }, shape ? { shape } : {}));
          if (shape) shape = null;
        }
      },
      stop() { stopped = true; clearInterval(timer); try { enc.close(); } catch (e) { /* closed */ } },
      bye(reason) { msg(5, { reason }); this.stop(); },
    };
  }

  const GD_MOCK = {
    input: [],
    /** Ends every display stream the way the PC would, with a reason. */
    endDisplay(reason = 'The display was stopped on the PC.') { streams.forEach((s) => s.bye(reason)); streams.clear(); },
    calls: [],
    uploads: [],
    on(method, fn) { methods.set(method, fn); return GD_MOCK; },
    method: (name) => methods.get(name),
    stuck: false, // true: the monitors' old layout doesn't come back
    topic(name, fn) { topics.set(name, fn); return GD_MOCK; },
    blob(path, mime, bytes) { blobs.set(path, { mime, bytes: bytes instanceof Uint8Array ? bytes : new TextEncoder().encode(String(bytes)) }); return GD_MOCK; },
    caps(list) { caps = list; return GD_MOCK; },
    /** Wraps a method so it first answers confirm_required, like a destructive one. */
    confirm(fn) {
      return (params) => {
        if (params.$confirm === 'mock-token') return fn(params);
        fail('rpc', 'Confirm on the deck first.', { code: -32004, data: { confirm_token: 'mock-token' } });
      };
    },
    setOnline(on) { awake = !!on; return GD_MOCK; },
    emit,
  };
  window.GD_MOCK = GD_MOCK;
  window.__TAURI_INTERNALS__ = {};
  window.__TAURI__ = {
    core: {
      Channel: class { constructor() { this.onmessage = () => {}; } },
      async invoke(cmd, args, opts) {
        GD_MOCK.calls.push([cmd, args]);
        await new Promise((r) => setTimeout(r, 30)); // answers are never instant in the real app either
        const h = H[cmd];
        if (!h) fail('app', `The mock has no ${cmd}.`);
        return h(args || {}, opts);
      },
    },
    event: {
      async listen(event, f) {
        (listeners[event] = listeners[event] || []).push(f);
        return () => { listeners[event] = (listeners[event] || []).filter((g) => g !== f); };
      },
    },
  };
  console.info('GlassDeck: the deck mock is on (dev/deck-mock.js). Pairing code 123456.');
})();
