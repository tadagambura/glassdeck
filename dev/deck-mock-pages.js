/* Canned answers for the deck's PC pages (ui/deck-<page>.js) on the deck mock
   (dev/deck-mock.js): processes, the mixer, the soundboard, media, apps and
   power, shaped like protocol/v1. Loaded right after deck-mock.js. */
(() => {
  'use strict';
  const M = window.GD_MOCK;
  if (!M) return;
  const svg = (bg, fg, glyph) => `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64"><rect width="64" height="64" rx="14" fill="${bg}"/>`
    + `<text x="32" y="43" font-family="sans-serif" font-size="30" font-weight="700" text-anchor="middle" fill="${fg}">${glyph}</text></svg>`;
  let blobN = 0;
  const offer = (mime, body) => { const path = `/v1/blob/mock${String(++blobN).padStart(14, '0')}`; M.blob(path, mime, body); return { path, expires_s: 60 }; };

  // ---------------------------------------------------------- processes
  const names = ['firefox', 'gnome-shell', 'Xwayland', 'pipewire', 'wireplumber', 'code', 'glassdeck', 'spotify', 'nautilus', 'systemd',
    'kworker/2:1', 'gnome-terminal-server', 'bash', 'cargo', 'rust-analyzer', 'tracker-miner-fs-3', 'evolution-data-server', 'snapd',
    'NetworkManager', 'dbus-daemon', 'gsd-color', 'ibus-daemon', 'discord', 'obs', 'steam'];
  const procs = names.map((name, i) => ({
    pid: name === 'systemd' ? 1 : 1200 + i * 137, start_ticks: 1000 + i, name,
    user: ['systemd', 'snapd', 'NetworkManager', 'dbus-daemon', 'kworker/2:1'].includes(name) ? 'root' : 'user',
    cpu_pct: 0, mem_bytes: (40 + ((i * 7919) % 900)) * 1048576, threads: 1 + (i * 3) % 40,
    app_id: ['firefox', 'code', 'spotify', 'nautilus', 'discord', 'obs', 'steam'].includes(name) ? name : null,
    protected: ['systemd', 'gnome-shell', 'Xwayland', 'glassdeck', 'dbus-daemon', 'kworker/2:1'].includes(name),
  }));
  const ended = new Set();
  const procList = ({ sort = 'cpu', limit = 80 } = {}) => {
    const t = Date.now() / 1000;
    const live = procs.filter((p) => !ended.has(p.pid)).map((p, i) => Object.assign({}, p, { cpu_pct: Math.max(0, Math.round((Math.sin(t / 3 + i) * 6 + (i % 5 === 0 ? 14 : 1.5)) * 10) / 10) }));
    live.sort(sort === 'name' ? (a, b) => a.name.localeCompare(b.name) : sort === 'memory' ? (a, b) => b.mem_bytes - a.mem_bytes : (a, b) => b.cpu_pct - a.cpu_pct);
    return { processes: live.slice(0, limit), total: live.length + 312 };
  };
  M.on('process.list', procList);
  M.topic('process.list', (emit, params) => { const t = setInterval(() => emit(procList(params)), 2000); emit(procList(params)); return () => clearInterval(t); });
  M.on('process.end', (p) => {
    const proc = procs.find((x) => x.pid === p.pid);
    if (!proc) throw Object.assign(new Error('That process has already ended.'), { kind: 'rpc', code: -32011 });
    ended.add(p.pid);
    return { how: proc.name === 'steam' ? 'killed' : 'terminated' };
  });

  // ---------------------------------------------------------------- mixer
  const mixer = {
    outputs: [
      { id: 52, name: 'Speakers (Navi 21 HDMI)', node_name: 'alsa_output.hdmi', kind: 'output', default: false, volume_pct: 64, muted: false },
      { id: 61, name: 'GAMING SOUNDBAR', node_name: 'bluez_output.soundbar', kind: 'output', default: true, volume_pct: 38, muted: false },
    ],
    inputs: [{ id: 70, name: 'USB Microphone', node_name: 'alsa_input.usb', kind: 'input', default: true, volume_pct: 80, muted: true }],
    apps: [
      { app: 'Firefox', binary: 'firefox', icon_name: 'firefox', kind: 'playback', streams: 2, volume_pct: 100, muted: false, active: true },
      { app: 'Spotify', binary: 'spotify', icon_name: 'spotify', kind: 'playback', streams: 1, volume_pct: 72, muted: false, active: false },
      { app: 'OBS Studio', binary: 'obs', icon_name: null, kind: 'record', streams: 1, volume_pct: 100, muted: false, active: true },
    ],
    streams: [
      { id: 101, app: 'Firefox', binary: 'firefox', icon_name: 'firefox', kind: 'playback', volume_pct: 100, muted: false, active: true, device: 61 },
      { id: 102, app: 'Firefox', binary: 'firefox', icon_name: 'firefox', kind: 'playback', volume_pct: 80, muted: false, active: false, device: 61 },
      { id: 103, app: 'Spotify', binary: 'spotify', icon_name: 'spotify', kind: 'playback', volume_pct: 72, muted: false, active: true, device: 52 },
      { id: 104, app: 'OBS Studio', binary: 'obs', icon_name: null, kind: 'record', volume_pct: 100, muted: false, active: true, device: 70 },
    ],
  };
  const findStream = (id) => mixer.streams.find((x) => x.id === id);
  M.on('audio.stream_set', ({ id, volume_pct, muted }) => {
    const st = findStream(id);
    if (!st) throw Object.assign(new Error('That stream has ended. Refresh the mixer.'), { kind: 'rpc', code: -32011 });
    if (volume_pct != null) st.volume_pct = volume_pct;
    if (muted != null) st.muted = muted;
    return { ok: true };
  });
  M.on('audio.move_stream', ({ id, device }) => { findStream(id).device = device; return { ok: true }; });
  // stand-in levels for the browser mock only: the real agent reads PipeWire
  // peaks. Outputs with an active stream move; the rest stay silent.
  M.topic('audio.levels', (emit) => {
    const t = setInterval(() => emit({ levels: [...mixer.outputs, ...mixer.inputs].map((d) => {
      const on = mixer.streams.some((st) => st.device === d.id && st.active && !st.muted) && !d.muted;
      const db = on ? -24 + 14 * Math.abs(Math.sin(Date.now() / 260 + d.id)) : null;
      return { id: d.id, peak: db == null ? null : 10 ** (db / 20), db };
    }) }), 100);
    return () => clearInterval(t);
  });
  const findDev = (id) => [...mixer.outputs, ...mixer.inputs].find((d) => d.id === id);
  M.on('audio.mixer', () => mixer);
  M.on('audio.set_volume', ({ id, volume_pct }) => { findDev(id).volume_pct = volume_pct; return { ok: true }; });
  M.on('audio.set_mute', ({ id, muted }) => { findDev(id).muted = muted; return { ok: true }; });
  M.on('audio.set_default', ({ id }) => { const d = findDev(id); mixer[d.kind === 'input' ? 'inputs' : 'outputs'].forEach((x) => { x.default = x === d; }); return { ok: true }; });
  M.on('audio.app_volume', ({ app, kind, volume_pct, muted }) => {
    const a = mixer.apps.find((x) => x.app === app && x.kind === (kind || 'playback'));
    if (volume_pct != null) a.volume_pct = volume_pct;
    if (muted != null) a.muted = muted;
    return { ok: true };
  });
  M.topic('audio.mixer', (emit) => { const t = setInterval(() => emit(JSON.parse(JSON.stringify(mixer))), 1000); emit(JSON.parse(JSON.stringify(mixer))); return () => clearInterval(t); });

  // ----------------------------------------------------------- soundboard
  const board = {
    volume_pct: 80, folder: '/home/user/.local/share/glassdeck/sounds',
    items: [
      ['airhorn.mp3', 'Air horn', '#ef4444', 2400], ['applause.wav', 'Applause', '#22c55e', 6100], ['drumroll.ogg', 'Drum roll', null, 4200],
      ['sad trombone.mp3', 'Sad trombone', '#9d6cf5', 3900], ['ding.flac', 'Ding', '#5cb8f2', 900], ['crickets.m4a', 'Crickets', null, 8000],
    ].map(([id, name, color, len]) => ({ id, name, volume_pct: 100, color, bytes: len * 24, length_ms: len })),
  };
  const playing = new Map(); // id -> started
  M.on('soundboard.list', () => board);
  M.on('soundboard.play', ({ id }) => { if (playing.has(id)) playing.delete(id); else playing.set(id, Date.now()); return { playing: playing.has(id) }; });
  M.on('soundboard.stop', ({ id }) => { if (id) playing.delete(id); else playing.clear(); return { ok: true }; });
  M.on('soundboard.set_volume', ({ volume_pct }) => { board.volume_pct = volume_pct; return { ok: true }; });
  M.on('soundboard.update', (p) => {
    const it = board.items.find((x) => x.id === p.id);
    if (p.name) it.name = p.name;
    if (p.volume_pct != null) it.volume_pct = p.volume_pct;
    if ('color' in p) it.color = p.color;
    return { ok: true };
  });
  M.on('soundboard.delete', ({ id }) => { board.items = board.items.filter((x) => x.id !== id); return { ok: true }; });
  M.on('soundboard.upload_token', ({ name, bytes, format }) => {
    const t = offer('application/octet-stream', '');
    board.items.push({ id: `${name}.${format}`, name, volume_pct: 100, color: null, bytes, length_ms: null });
    return t;
  });
  M.topic('soundboard.playing', (emit) => {
    const t = setInterval(() => {
      const now = Date.now();
      for (const [id, at] of playing) { const it = board.items.find((x) => x.id === id); if (!it || now - at > (it.length_ms || 3000)) playing.delete(id); }
      emit({ playing: [...playing].map(([id, at]) => ({ id, pos_ms: now - at, len_ms: (board.items.find((x) => x.id === id) || {}).length_ms || null })) });
    }, 250);
    return () => clearInterval(t);
  });

  // ---------------------------------------------------------------- media
  const art = svg('#1d4ed8', '#fde68a', '♪');
  const players = [
    { id: 'spotify', name: 'Spotify', status: 'playing', can_play_pause: true, can_next: true, can_prev: true, title: 'Night Drive',
      artist: 'Example Artist', album: 'Long Roads', length_ms: 241000, position_ms: 61000, art: null, art_url: null },
    { id: 'firefox.instance_1_23', name: 'Firefox', status: 'paused', can_play_pause: true, can_next: false, can_prev: false,
      title: 'A video', artist: null, album: null, length_ms: null, position_ms: null, art: null, art_url: null },
  ];
  let since = Date.now();
  const snap = (p) => Object.assign({}, p, { position_ms: p.position_ms == null ? null : p.position_ms + (p.status === 'playing' ? Date.now() - since : 0) });
  const active = () => players.find((p) => p.status === 'playing') || players.find((p) => p.status === 'paused') || players[0] || null;
  M.on('media.players', () => ({ players: players.map((p) => Object.assign(snap(p), { art: p.id === 'spotify' ? offer('image/svg+xml', art) : null })), active: (active() || {}).id || null }));
  const control = (fn) => ({ player }) => { const p = players.find((x) => x.id === player) || active(); fn(p); since = Date.now(); return { ok: true }; };
  M.on('media.play_pause', control((p) => {
    p.position_ms = snap(p).position_ms;
    p.status = p.status === 'playing' ? 'paused' : 'playing';
    if (p.status === 'playing') players.forEach((x) => { if (x !== p && x.status === 'playing') { x.position_ms = snap(x).position_ms; x.status = 'paused'; } });
  }));
  M.on('media.next', control((p) => { p.title = `${p.title} (next)`; p.position_ms = 0; }));
  M.on('media.prev', control((p) => { p.position_ms = 0; }));
  M.topic('media.now_playing', (emit) => {
    let token = null, last = '';
    const push = () => {
      const a = active();
      if (!a) { emit({ player: null }); return; }
      if (a.id === 'spotify' && !token) token = offer('image/svg+xml', art);
      const ev = { player: Object.assign(snap(a), { art: a.id === 'spotify' ? token : null }) };
      const key = JSON.stringify(Object.assign({}, ev.player, { position_ms: a.status === 'playing' ? Date.now() : ev.player.position_ms }));
      if (key !== last) { last = key; emit(ev); }
    };
    const t = setInterval(push, 1000); push();
    return () => clearInterval(t);
  });

  // ----------------------------------------------------------------- apps
  const appList = [
    ['firefox_firefox.desktop', 'Firefox', 'Browse the web', ['Network', 'WebBrowser'], true, '#ff7139'],
    ['org.gnome.Nautilus.desktop', 'Files', 'Access and organize files', ['Utility', 'FileManager'], true, '#5cb8f2'],
    ['code.desktop', 'Visual Studio Code', 'Code editing', ['Development'], true, '#2f80ed'],
    ['spotify.desktop', 'Spotify', 'Music for everyone', ['Audio', 'Music'], true, '#1db954'],
    ['discord.desktop', 'Discord', 'Chat', ['Network', 'Chat'], false, '#5865f2'],
    ['com.obsproject.Studio.desktop', 'OBS Studio', 'Record and stream', ['AudioVideo', 'Recorder'], false, '#302e31'],
    ['steam.desktop', 'Steam', 'Games', ['Game'], false, '#1b2838'],
    ['org.gnome.Terminal.desktop', 'Terminal', 'Use the command line', ['System', 'TerminalEmulator'], false, '#2d2d2d'],
    ['org.gnome.Settings.desktop', 'Settings', 'Change system settings', ['Settings'], false, '#6e6e77'],
    ['org.gnome.Calculator.desktop', 'Calculator', 'Perform calculations', ['Utility'], false, '#f5a524'],
    ['gimp.desktop', 'GNU Image Manipulation Program', 'Edit images', ['Graphics'], false, '#7c6f57'],
    ['libreoffice-writer.desktop', 'LibreOffice Writer', 'Write documents', ['Office'], false, '#1565c0'],
  ];
  const apps = appList.map(([id, name, comment, categories, running]) => ({ id, name, comment, categories, running }));
  M.on('apps.list', () => ({ apps }));

  // ----------------------------------------------------------- services
  const svc = (name, bus, description, active, enabled, prot = false) => ({ name, bus, description, load: 'loaded', active,
    sub: active === 'active' ? 'running' : active === 'failed' ? 'failed' : 'dead', enabled, protected: prot });
  const units = [
    svc('nginx.service', 'system', 'A high performance web server', 'active', 'enabled'),
    svc('docker.service', 'system', 'Docker Application Container Engine', 'active', 'enabled'),
    svc('cups.service', 'system', 'CUPS Scheduler', 'inactive', 'disabled'),
    svc('bluetooth.service', 'system', 'Bluetooth service', 'failed', 'enabled'),
    svc('dbus.service', 'system', 'D-Bus System Message Bus', 'active', 'static', true),
    svc('NetworkManager.service', 'system', 'Network Manager', 'active', 'enabled', true),
    svc('glassdeckd.service', 'user', 'GlassDeck agent', 'active', 'enabled', true),
    svc('syncthing.service', 'user', 'Syncthing - Open Source Continuous File Synchronization', 'active', 'enabled'),
    svc('ollama.service', 'user', 'Ollama', 'inactive', 'disabled'),
  ];
  // -------------------------------------------------------------- network
  // dev/mock-net.json is built from the i7's captured (and scrubbed) fixtures in
  // agent/crates/gd-mod-net/tests/fixtures, so the map shows real shapes
  let netSnap = null;
  M.on('net.snapshot', async () => {
    // XMLHttpRequest, because the mock replaces fetch for the deck's own requests
    netSnap = netSnap || await new Promise((ok, no) => {
      const x = new XMLHttpRequest();
      x.open('GET', '/dev/mock-net.json');
      x.onload = () => ok(JSON.parse(x.responseText));
      x.onerror = no;
      x.send();
    });
    return Object.assign({}, netSnap, { taken_at: new Date().toISOString() });
  });
  // made-up sockets: documentation addresses, plus the router, the LAN and the
  // tailnet peer from the scrubbed snapshot so traces have something to name
  M.on('net.connections', () => {
    const c = (proto, local, lp, remote, rp, state, pid, process) => ({ proto, local, local_port: lp, remote, remote_port: rp, state, pid, process });
    const rows = [
      c('tcp', '0.0.0.0', 22, null, null, 'listen', null, null),
      c('tcp', '::', 8788, null, null, 'listen', 4242, 'glassdeck'),
      c('tcp', '127.0.0.1', 11434, null, null, 'listen', 1800, 'ollama'),
      c('udp', '0.0.0.0', 5353, null, null, 'listen', null, null),
      c('tcp', '192.168.1.219', 8788, '192.168.1.224', 51544, 'established', 4242, 'glassdeck'),
      c('tcp', '192.168.1.219', 22, '192.168.1.224', 50110, 'established', null, null),
      c('tcp', '100.88.10.30', 41022, '100.82.124.8', 22, 'established', 3001, 'ssh'),
      c('tcp', '192.168.1.219', 53120, '198.51.100.7', 443, 'established', 2200, 'firefox'),
      c('tcp', '192.168.1.219', 53122, '198.51.100.7', 443, 'established', 2200, 'firefox'),
      c('tcp', '192.168.1.219', 53130, '203.0.113.20', 443, 'time_wait', null, null),
      c('tcp', '172.19.0.1', 40100, '172.19.0.3', 5432, 'established', 5100, 'node'),
    ];
    return { connections: rows, total: rows.length, unowned: rows.filter((r) => r.pid === null).length };
  });
  // a hub that keeps dashboards in this browser tab, with compare-and-set like
  // gd-mod-hub; ?hubrev=N starts it as if another deck had saved N times
  const hubDoc = { rev: +(new URLSearchParams(location.search).get('hubrev') || 0), boards: [] };
  if (hubDoc.rev) hubDoc.boards = [{ id: 'b1', name: 'From the other deck', widgets: [{ id: 'w1', type: 'cpu', x: 0, y: 0, w: 2, h: 1 }] }];
  M.on('hub.boards_get', () => JSON.parse(JSON.stringify(Object.assign({ updated_at: null, updated_by: null }, hubDoc))));
  M.on('hub.boards_put', ({ base_rev, boards }) => {
    if (base_rev !== hubDoc.rev) return { saved: false, doc: JSON.parse(JSON.stringify(hubDoc)) };
    hubDoc.rev += 1; hubDoc.boards = JSON.parse(JSON.stringify(boards));
    return { saved: true, doc: JSON.parse(JSON.stringify(hubDoc)) };
  });
  // a day of minute history with a 2-hour gap (the hub's PC was off), so
  // the charts show that gaps stay gaps
  M.on('hub.history', ({ metric, from, to }) => {
    const points = [];
    for (let t = from - (from % 60000); t <= to; t += 60000) {
      if (t > to - 9 * 3600e3 && t < to - 7 * 3600e3) continue;
      const h = (t / 3600e3) % 24;
      const v = metric === 'memory.used_pct' ? 45 + 8 * Math.sin(t / 7200e3) : 12 + 10 * Math.max(0, Math.sin((h - 8) / 3.8)) + 4 * Math.sin(t / 900e3);
      points.push({ ts: t, v, min: v - 3, max: v + 5 });
    }
    return { host: 'i7', metric, resolution: 'minute', points };
  });
  M.on('services.list', () => ({ units: units.map((u) => Object.assign({}, u)), buses: { system: true, user: true } }));
  const find = ({ name, bus }) => units.find((u) => u.name === name && u.bus === bus);
  const polkit = (u) => { if (u.bus === 'system' && u.name === 'docker.service') { throw { kind: 'rpc', code: -32000, data: { reason: 'polkit' }, message: "The PC doesn't let GlassDeck do that to docker.service: polkit needs an administrator's password for that, and the deck can't give one." }; } };
  for (const [verb, f] of Object.entries({
    start: (u) => { u.active = 'active'; u.sub = 'running'; }, stop: (u) => { u.active = 'inactive'; u.sub = 'dead'; },
    restart: (u) => { u.active = 'active'; u.sub = 'running'; }, enable: (u) => { u.enabled = 'enabled'; }, disable: (u) => { u.enabled = 'disabled'; },
  })) {
    const run = (p) => { const u = find(p); if (!u) throw { kind: 'rpc', code: -32007, data: null, message: 'There is no service called that.' }; polkit(u); f(u); return { ok: true }; };
    M.on(`services.${verb}`, verb === 'enable' || verb === 'disable' ? M.confirm(run) : run);
  }
  M.on('apps.launch', ({ id }) => { const a = apps.find((x) => x.id === id); setTimeout(() => { a.running = true; }, 1500); return { ok: true }; });
  M.on('apps.icon_token', ({ id }) => {
    const row = appList.find((x) => x[0] === id);
    if (!row || id.startsWith('libreoffice')) throw Object.assign(new Error('It has no icon file.'), { kind: 'rpc', code: -32011 }); // one falls back to a letter
    return offer('image/svg+xml', svg(row[5], '#fff', row[1][0]));
  });

  // ---------------------------------------------------------------- power
  const scheduled = (action) => ({ delay_s: d = 0 } = {}) => ({ at: d ? new Date(Date.now() + d * 1000).toISOString() : null, action });
  M.on('power.suspend', M.confirm(() => ({ at: null, action: 'suspend' })));
  M.on('power.reboot', M.confirm(scheduled('reboot')));
  M.on('power.shutdown', M.confirm(scheduled('shutdown')));
  M.on('power.cancel', () => ({ cancelled: true }));
  M.on('system.info', () => ({ hostname: 'i7', os: { name: 'Ubuntu', version: '26.04', kernel: '7.0.0' }, desktop: { name: 'GNOME', session: 'wayland' },
    cpu: { model: '13th Gen Intel(R) Core(TM) i7-13700KF', cores: 16, threads: 24 }, gpus: [], memory_total_bytes: 34359738368, boot_time: '2026-12-01T09:00:00Z' }));
})();
