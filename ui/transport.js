/* GlassDeck transport adapter (docs/DECK.md §1).

   Pages talk to a PC only through window.GD. There are two kinds:

   - 'tauri': the Windows deck app (deck/app). Calls go to its gd_* commands;
     its Rust side holds the device key and the pinned mutual-TLS session to
     the PC (protocol v1). This page never sees a key, a socket or a PIN.
   - 'legacy-http': the MatePad app or a browser talking to the Windows PC's
     original HTTP server on port 8787 with the PIN. GD.legacy.request() is
     the one place that sends the PIN; app.js's api() calls it.

   Errors are GdError { kind, code, message, data } with PROTOCOL §2 codes where
   there is one; `message` is written for people and can be shown as is.

   Loaded before app.js and works in Node too (dev/transport.test.mjs). */
'use strict';

(function (root) {
  const CODES = { method_not_found: -32601, invalid_params: -32602, forbidden: -32001, unsupported: -32002, needs_setup: -32003, confirm_required: -32004, rate_limited: -32005, backend: -32010, not_found: -32011 };

  class GdError extends Error {
    constructor({ kind = 'rpc', code = null, message = 'Something went wrong.', data = null, status } = {}) {
      super(message);
      this.name = 'GdError';
      this.kind = kind;
      this.code = code;
      this.data = data;
      if (status !== undefined) this.status = status; // the HTTP status, legacy only
    }
  }

  // ------------------------------------------------------------------ tauri
  function tauriTransport(T) {
    const invoke = (cmd, args, opts) => T.core.invoke(cmd, args, opts).catch((e) => {
      throw new GdError(e && typeof e === 'object' ? e : { kind: 'app', message: String(e) });
    });

    // One listener for every subscription. The deck may send a subscription's
    // first events before gd_subscribe's answer arrives here, so events for an
    // id nobody has claimed yet wait a moment in `early`.
    const subs = new Map();
    const early = new Map();
    T.event.listen('gd:event', ({ payload: p }) => {
      if (!p || !p.sub) return;
      const h = subs.get(p.sub);
      if (!h) {
        if (!early.has(p.sub)) { early.set(p.sub, []); setTimeout(() => early.delete(p.sub), 5000); }
        early.get(p.sub).push(p);
        return;
      }
      deliver(h, p);
    });
    function deliver(h, p) {
      if ('data' in p) h.onData(p.data);
      else if (p.status) h.onStatus(p.status);
      else if (p.ended) { subs.delete(p.sub); h.onStatus('ended', p.error ? new GdError(p.error) : null); }
    }

    return {
      kind: 'tauri',
      deviceName: () => invoke('gd_device_name'),
      /** -> [{ id, name, addr, via?, online, can_wake }]; via is the address the
          open session uses (a LAN one when addr didn't answer) */
      hosts: () => invoke('gd_hosts'),
      /** The same list after asking every paired PC right now (tailnet and LAN):
          hosts() only knows about open sessions. Takes seconds if one is off. */
      refresh: () => invoke('gd_refresh'),
      /** -> { protocol, host: { id, facts }, device, capabilities } */
      hello: (host) => invoke('gd_hello', { host }),
      /** -> the method's result. A destructive method first throws code -32004
          with data.confirm_token: ask, then call again with params.$confirm. */
      call: (host, method, params = {}) => invoke('gd_call', { host, method, params }),
      /** onStatus(status, err): 'reconnecting', 'live' or 'ended' (err says why
          the PC refused to restart it). Resolves to a function that stops it. */
      async subscribe(host, topic, params, onData, onStatus = () => {}) {
        const sub = await invoke('gd_subscribe', { host, topic, params: params || {} });
        const h = { onData, onStatus };
        subs.set(sub, h);
        (early.get(sub) || []).forEach((p) => deliver(h, p));
        early.delete(sub);
        return () => { if (subs.delete(sub)) invoke('gd_unsubscribe', { sub }).catch(() => {}); };
      },
      /** Pairs with the PC showing `code`. onWords(words) shows the four words
          and resolves to whether they match the PC's. onStatus('approve_on_pc')
          means the owner must now approve on the PC. -> the new host. */
      async pair(addr, code, name, { onWords, onStatus = () => {} }) {
        const offWords = await T.event.listen('gd:pair-words', async ({ payload }) => {
          let ok = false;
          try { ok = !!(await onWords(payload.words)); } catch (e) { ok = false; }
          invoke('gd_pair_confirm', { matches: ok }).catch(() => {});
        });
        const offStatus = await T.event.listen('gd:pair-status', ({ payload }) => onStatus(payload.stage));
        try {
          return await invoke('gd_pair', { addr, code, name: name || null });
        } finally { offWords(); offStatus(); }
      },
      /** Stops a pairing that's waiting for the words or the answer. */
      cancelPair: () => invoke('gd_pair_confirm', { matches: false }),
      forget: (host) => invoke('gd_forget', { host }),
      /** PCs announcing themselves on the LAN (DNS-SD), after listening ~2.5 s.
          -> [{ name, id, addrs: ['ip:port', ...] best first, paired }] */
      discover: (ms) => invoke('gd_discover', { ms: ms || null }),
      /** Wake-on-LAN to a paired PC that's off. Works once the deck has
          connected to it while it was on (hosts()[].can_wake). */
      wake: (host) => invoke('gd_wake', { host }),
      /** This deck's own network: [{ name, network, ip, gateway }] (Windows decks). */
      localNet: () => invoke('gd_local_net'),
      /** Opens a stream a method handed out ({ path: '/v1/stream/<token>' },
          e.g. display.start). onData(ArrayBuffer) gets each binary message;
          onEnd(err) once, when the PC or the network ends it (err null if
          cleanly). -> { send(obj) (JSON text to the PC), close() } */
      async openStream(host, path, onData, onEnd = () => {}) {
        const ch = new T.core.Channel();
        let ended = false;
        ch.onmessage = (m) => {
          if (m instanceof ArrayBuffer) onData(m);
          else if (ArrayBuffer.isView(m)) onData(m.buffer.slice(m.byteOffset, m.byteOffset + m.byteLength));
          else if (m && m.ended && !ended) { ended = true; onEnd(m.error ? new GdError(m.error) : null); }
        };
        const stream = await invoke('gd_stream_open', { host, path, onEvent: ch });
        return {
          send: (msg) => invoke('gd_stream_send', { stream, text: JSON.stringify(msg) }),
          close: () => { ended = true; invoke('gd_stream_close', { stream }).catch(() => {}); },
        };
      },
      /** Downloads a blob a method offered ({ path: '/v1/blob/<token>' }, used
          once, within 60 s). -> { mime, bytes: Uint8Array } */
      async getBlob(host, path) {
        const u = new Uint8Array(await invoke('gd_get_blob', { host, path }));
        const n = u[0] || 0;
        return { mime: new TextDecoder().decode(u.subarray(1, 1 + n)), bytes: u.subarray(1 + n) };
      },
      /** Uploads bytes (Uint8Array) to a blob path a method handed out. The PC's
          refusal (too big, wrong kind of file) throws kind 'refused' with its reason. */
      putBlob: (host, path, bytes) => invoke('gd_put_blob', bytes instanceof Uint8Array ? bytes : new Uint8Array(bytes), { headers: { 'gd-host': host, 'gd-path': path } }).then(() => undefined),
      /** The deck's own window: full screen, and keeping the screen on while in front. */
      app: {
        fullscreen: (on) => invoke('deck_fullscreen', { on: !!on }),
        keepAwake: (on) => invoke('deck_keep_awake', { on: !!on }),
        /** Opens a PC's screen in the system's remote desktop client
            (mstsc on Windows) at a host name or IP, with `user` filled in. */
        remoteDesktop: (target, user) => invoke('deck_remote_desktop', { target: String(target || ''), user: user ? String(user) : null }),
      },
    };
  }

  // ------------------------------------------------------------ legacy-http
  function legacyTransport(fetchImpl) {
    // app.js tells us where the PC is and what the PIN is (configure()).
    let cfg = { host: () => '', pin: () => '', port: 8787 };
    const urlFor = (host) => (host.includes(':') ? `http://${host}` : `http://${host}:${cfg.port}`);

    /** The original API, with the same timeouts, messages and errors app.js
        always had. `host`/`pin` override the configured ones (pairing probes). */
    async function request(path, opts = {}) {
      const { method = 'GET', body, timeout = 6000, host, pin } = opts;
      const url = urlFor(host || cfg.host()) + path;
      const ctl = new AbortController();
      const t = setTimeout(() => ctl.abort(), timeout);
      try {
        const headers = { 'X-Deck-Pin': pin != null ? pin : cfg.pin() };
        if (body !== undefined) headers['Content-Type'] = 'application/json';
        const r = await fetchImpl(url, { method, headers, body: body !== undefined ? JSON.stringify(body) : undefined, signal: ctl.signal });
        const j = await r.json().catch(() => ({}));
        if (!r.ok) {
          throw new GdError({ kind: 'rpc', code: r.status === 401 ? CODES.forbidden : CODES.backend, message: j.error || `The PC answered ${r.status}`, status: r.status });
        }
        return j;
      } catch (e) {
        if (e.name === 'AbortError') throw new GdError({ kind: 'connect', message: "The PC didn't answer in time." });
        if (e instanceof TypeError) throw new GdError({ kind: 'connect', message: "Can't reach the PC." });
        throw e;
      } finally {
        clearTimeout(t);
      }
    }

    // v1 methods the old server can do with the same meaning. Anything else is
    // 'unsupported' until a page needs it (the full table is in DECK.md §2).
    const control = (type, value) => request('/control', { method: 'POST', body: { type, value } });
    const V1 = {
      'media.play_pause': () => control('media', 'playpause'),
      'media.next': () => control('media', 'next'),
      'media.prev': () => control('media', 'prev'),
      'power.lock': () => control('power', 'lock'),
      'power.suspend': () => control('power', 'sleep'),
      'power.reboot': () => control('power', 'restart'),
      'power.shutdown': () => control('power', 'shutdown'),
      'power.cancel': () => control('power', 'cancel'),
    };
    const unsupported = (what) => new GdError({ kind: 'rpc', code: CODES.unsupported, message: `This PC runs the older GlassDeck server, which can't do ${what}.`, data: { capability: what } });

    return {
      kind: 'legacy-http',
      legacy: {
        configure(c) { cfg = Object.assign({}, cfg, c); },
        request,
      },
      deviceName: async () => 'Tablet',
      async hosts() {
        const h = cfg.host();
        return h ? [{ id: h, name: h, addr: h, online: true }] : [];
      },
      refresh() { return this.hosts(); },
      async hello() { throw unsupported('session.hello'); },
      async call(host, method, params = {}) {
        const f = V1[method];
        if (!f) throw unsupported(method);
        return f(params);
      },
      async subscribe(host, topic) { throw unsupported(topic); },
      async pair() { throw unsupported('protocol v1 pairing'); },
      async cancelPair() {},
      async forget() { throw unsupported('forgetting a PC here'); },
      async discover() { return []; }, // the tablet has its own Find my PC
      async wake() { throw unsupported('Wake-on-LAN through this transport'); }, // app.js has its own
    };
  }

  const T = root.__TAURI__;
  const GD = root.__TAURI_INTERNALS__ && T && T.core && T.event
    ? tauriTransport(T)
    : legacyTransport((...a) => root.fetch(...a));
  GD.GdError = GdError;
  GD.CODES = CODES;
  root.GD = GD;
  root.GdError = GdError;
})(typeof window !== 'undefined' ? window : globalThis);
