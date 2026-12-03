/* A fake deck app for the browser: the Tauri bridge (invoke + event.listen)
   with canned answers, so the deck UI (ui/deck*.js) runs without Windows,
   without a PC and without keys. For screenshots and trying pages.

   node dev/mock-server.mjs          (or PORT=8850 node dev/mock-server.mjs)
   open http://localhost:<port>/ui/?mock=deck

   The mock server adds this script to index.html only for ?mock=deck; the
   app itself never loads it. Options in the URL:
     &pcs=0       start with no paired PC (first run: the Add a PC sheet)
     &offline=1   the PC doesn't answer (the offline banner, Wake PC)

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
  const save = () => localStorage.setItem(KEY, JSON.stringify(hosts));

  let caps = [
    'system.telemetry', 'system.sensors', 'system.gpu', 'process.list', 'audio.mixer', 'media.mpris',
    'soundboard', 'soundboard.upload', 'apps.launch', 'apps.icons', 'power.lock', 'power.suspend', 'power.reboot', 'power.shutdown',
  ].map((id) => ({ id, status: 'available', consent: 'none', operations: [], note: null }));
  const hello = () => ({
    protocol: { major: 1, minor: 0 },
    host: { id: PC.id, facts: { os: 'linux', os_version: 'Ubuntu 26.04 LTS', hostname: PC.name, desktop: { kind: 'gnome', version: '50.1', server: 'wayland' } }, macs: ['02:00:00:00:00:01'] },
    device: { id: 'cd'.repeat(32), name: 'ELITEBOOK', scopes: ['apps.launch', 'audio', 'media', 'monitor.read', 'power.lock'] },
    capabilities: caps,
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
      fans: [{ id: 'hwmon:nct6687:fan1', chip: 'nct6687', label: 'CPU Fan', rpm: 1100 }],
      uptime_s: 360000 + tick,
    };
  };

  const methods = new Map([['power.lock', () => ({})]]);
  const topics = new Map([['system.telemetry', (send) => { const t = setInterval(() => { tick++; send(telemetry()); }, 1000); send(telemetry()); return () => clearInterval(t); }]]);
  const blobs = new Map();
  const subs = new Map();
  let nextSub = 1;
  let pairing = null;

  const fail = (kind, message, extra = {}) => { throw Object.assign({ kind, message, code: null, data: null }, extra); };
  const online = () => { if (!awake) fail('connect', "Can't reach the PC."); };

  const H = {
    gd_device_name: () => 'ELITEBOOK',
    gd_hosts: () => hosts.map((h) => Object.assign({}, h, { online: awake })),
    gd_hello: () => { online(); return hello(); },
    gd_call: ({ method, params }) => {
      online();
      const f = methods.get(method);
      if (!f) fail('rpc', "This PC doesn't know that command.", { code: -32601 });
      return f(params || {});
    },
    gd_subscribe: ({ topic, params }) => {
      online();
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
    deck_fullscreen: ({ on }) => on,
    deck_keep_awake: () => null,
  };

  const GD_MOCK = {
    calls: [],
    uploads: [],
    on(method, fn) { methods.set(method, fn); return GD_MOCK; },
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
