// A pretend Windows PC for Extra Display, for working on the tablet's side
// (android/.../DisplayActivity.java) without Windows. It makes a moving test
// picture with ffmpeg and prints the input the tablet sends back.
//
//   node dev/mock-server.mjs                 (serves /display through this file)
//   adb reverse tcp:8787 tcp:8787 && adb reverse tcp:8789 tcp:8789
//
// Ways to make it misbehave, as environment variables of the mock server:
//   DISPLAY_DROP_S=10    cut each connection after 10 s, without a word
//   DISPLAY_BYE_S=10     end the display after 10 s, with a reason
//   DISPLAY_REASON=...   this PC can't do it, and why (supported: false)
//   DISPLAY_OLD=1        a PC from before Extra Display (GET /display is 404)
//   DISPLAY_ABSOLUTE=1   a PC without relative pointer motion
//
// The contract: HTTP `GET /display`, `POST /display`, then TCP port 8789. The
// tablet sends {"token":"..."}\n. After that, both ways: u32 big-endian length
// and a body. PC -> tablet: 1 type byte + payload. Tablet -> PC: JSON.
import net from 'node:net';
import crypto from 'node:crypto';
import { spawn } from 'node:child_process';

export const MSG = { config: 1, key: 2, delta: 3, bye: 5 };
const TOKEN_MS = 30000;
const SILENT_MS = 10000;
const MAX_IN = 4096; // the tablet's messages are small

/** One framed message: u32 length, type byte, payload. */
export function pack(type, payload) {
  const body = Buffer.isBuffer(payload) ? payload : Buffer.from(JSON.stringify(payload));
  const head = Buffer.alloc(5);
  head.writeUInt32BE(body.length + 1, 0);
  head[4] = type;
  return Buffer.concat([head, body]);
}

/** A video message's payload: the time in µs, then the access unit. */
export function frame(us, unit) {
  const t = Buffer.alloc(8);
  t.writeBigUInt64BE(BigInt(us), 0);
  return Buffer.concat([t, unit]);
}

/** Takes bytes as they come, calls onBody(buffer) for each framed message. */
export function unpacker(onBody, max = MAX_IN) {
  let buf = Buffer.alloc(0);
  return (chunk) => {
    buf = Buffer.concat([buf, chunk]);
    while (buf.length >= 4) {
      const n = buf.readUInt32BE(0);
      if (n > max) throw new Error(`message of ${n} bytes`);
      if (buf.length < 4 + n) return;
      const body = buf.subarray(4, 4 + n);
      buf = buf.subarray(4 + n);
      onBody(body);
    }
  };
}

const AUD = Buffer.from([0, 0, 0, 1, 9]);

/** Cuts an Annex-B stream into access units. Each must start with an access
    unit delimiter (ffmpeg: h264_metadata=aud=insert). onUnit(unit, isKey). */
export function unitSplitter(onUnit) {
  let buf = Buffer.alloc(0);
  return (chunk) => {
    buf = Buffer.concat([buf, chunk]);
    for (;;) {
      const next = buf.indexOf(AUD, AUD.length);
      if (next < 0) return;
      const unit = buf.subarray(0, next);
      buf = buf.subarray(next);
      onUnit(unit, hasIdr(unit));
    }
  };
}

export function hasIdr(unit) {
  for (let i = unit.indexOf('000001', 0, 'hex'); i >= 0; i = unit.indexOf('000001', i + 3, 'hex')) {
    if ((unit[i + 3] & 31) === 5) return true;
  }
  return false;
}

/** The test picture. -> { stop() } */
function ffmpegSource({ width, height, fps }, onUnit, onEnd) {
  const p = spawn('ffmpeg', ['-hide_banner', '-loglevel', 'error', '-re', '-f', 'lavfi', '-i', `testsrc2=size=${width}x${height}:rate=${fps}`,
    '-c:v', 'libx264', '-preset', 'ultrafast', '-tune', 'zerolatency', '-pix_fmt', 'yuv420p', '-b:v', '12M', '-maxrate', '12M', '-bufsize', '1M',
    '-g', String(fps * 2), '-bf', '0', '-x264-params', 'repeat-headers=1', '-bsf:v', 'h264_metadata=aud=insert', '-f', 'h264', '-flush_packets', '1', 'pipe:1'],
  { stdio: ['ignore', 'pipe', 'inherit'] });
  let stopped = false;
  p.stdout.on('data', unitSplitter(onUnit));
  p.on('error', (e) => { if (!stopped) { stopped = true; onEnd(e.message); } });
  p.on('exit', () => { if (!stopped) { stopped = true; onEnd('the encoder stopped'); } });
  return { stop() { stopped = true; p.kill('SIGKILL'); } };
}

/** opts: port, source (for tests), dropS, byeS, reason, absolute, log. */
export function fakeDisplay(opts = {}) {
  const { port = 8789, source = ffmpegSource, dropS = 0, byeS = 0, reason = '', absolute = false, log = console.log, silentMs = SILENT_MS } = opts;
  let size = null;         // the running display, or null
  let token = null;        // { value, until }, single use
  let client = null;       // the one connection that shows it
  let gone = null;         // removes the monitor when nobody comes back

  const status = () => ({ supported: !reason, reason, driver: !reason, running: !!size, width: size ? size.width : 0, height: size ? size.height : 0 });

  function remove(why) {
    if (!size) return;
    log(`display: monitor removed (${why})`);
    size = null; token = null;
    clearTimeout(gone);
    const c = client;
    client = null;
    if (c) c.end(why);
  }
  function expectBack() {
    clearTimeout(gone);
    gone = setTimeout(() => remove('the tablet went silent'), silentMs);
  }

  function start(b) {
    if (reason) throw new Error(reason);
    const width = Math.trunc(b.width), height = Math.trunc(b.height), fps = Math.trunc(b.fps) || 60;
    if (!(width >= 640 && width <= 3840 && height >= 480 && height <= 2160) || width % 2 || height % 2) throw new Error("That screen size doesn't work.");
    const same = size && size.width === width && size.height === height;
    if (!same) { remove('a new size'); log(`display: monitor added, ${width}x${height} at ${fps}`); }
    size = { width, height, fps };
    token = { value: crypto.randomBytes(16).toString('hex'), until: Date.now() + TOKEN_MS };
    if (!client) expectBack();
    return { port: server.address().port, token: token.value, width, height, relative_pointer: !absolute };
  }

  function serve(sock, rest) {
    if (client) client.end(null); // the new connection replaces the old one
    const { width, height, fps } = size;
    const timers = [];
    let src = null, ready = false, needKey = true, lastRestart = 0;
    const me = {
      /** why: a reason to tell the tablet, or null to say nothing. */
      end(why) {
        timers.forEach(clearTimeout);
        if (src) src.stop();
        if (client === me) client = null;
        if (why) sock.end(pack(MSG.bye, { reason: why })); else sock.destroy();
      },
    };
    client = me;
    clearTimeout(gone);
    const run = () => {
      if (src) src.stop();
      needKey = true;
      lastRestart = Date.now();
      src = source({ width, height, fps }, (unit, isKey) => {
        if (client !== me) return;
        if (!ready) { ready = true; log('display: video flowing'); }
        if (needKey && !isKey) return;
        // a slow link: skip to the next key frame, as the real PC does
        if (!isKey && sock.writableLength > 512 * 1024) { needKey = true; return; }
        needKey = false;
        sock.write(pack(isKey ? MSG.key : MSG.delta, frame(Math.round(performance.now() * 1000), unit)));
      }, (why) => { if (client === me) remove(`The picture stopped: ${why}.`); });
    };
    let alive = setTimeout(() => {}, 0);
    const heard = () => {
      clearTimeout(alive);
      alive = setTimeout(() => { if (client === me) remove('the tablet went silent'); }, silentMs);
      timers.push(alive);
      if (timers.length > 50) timers.splice(2, 40);
    };
    if (dropS) timers.push(setTimeout(() => { log('display: cutting the connection'); me.end(null); expectBack(); }, dropS * 1000));
    if (byeS) timers.push(setTimeout(() => remove('Extra Display was turned off on the PC.'), byeS * 1000));
    const read = unpacker((body) => {
      const m = JSON.parse(body.toString('utf8'));
      heard();
      if (opts.onInput) opts.onInput(m);
      if (m.t === 'keyframe') { if (Date.now() - lastRestart > 500) run(); }
      log('display <-', JSON.stringify(m));
    });
    const feed = (c) => { try { read(c); } catch (e) { log('display: bad message,', e.message); me.end(null); expectBack(); } };
    sock.on('data', feed);
    sock.on('close', () => {
      clearTimeout(alive);
      if (client !== me) return;
      log('display: the tablet hung up');
      me.end(null);
      expectBack();
    });
    sock.write(pack(MSG.config, { codec: 'avc1.64002A', width, height }));
    heard();
    run();
    if (rest.length) feed(rest);
  }

  const server = net.createServer((sock) => {
    sock.setNoDelay(true);
    sock.on('error', () => {});
    let hello = Buffer.alloc(0);
    const late = setTimeout(() => sock.destroy(), 5000);
    const onData = (c) => {
      hello = Buffer.concat([hello, c]);
      const nl = hello.indexOf(10);
      if (nl < 0) { if (hello.length > 512) sock.destroy(); return; }
      sock.off('data', onData);
      clearTimeout(late);
      let given = null;
      try { given = JSON.parse(hello.subarray(0, nl).toString('utf8')).token; } catch (e) { /* not ours */ }
      const ok = size && token && given === token.value && Date.now() < token.until;
      if (!ok) { log('display: wrong or old token'); sock.destroy(); return; }
      token = null;
      serve(sock, hello.subarray(nl + 1));
    };
    sock.on('data', onData);
    sock.on('close', () => clearTimeout(late));
  });

  return {
    status,
    post(b) {
      if (b && b.op === 'start') return start(b);
      if (b && b.op === 'stop') { remove('Extra Display was stopped.'); return { ok: true }; }
      throw new Error('Unknown display action.');
    },
    /** Cuts the connection without a word, as bad Wi-Fi does. */
    cut() { if (client) { client.end(null); expectBack(); } },
    end: (why) => remove(why),
    listen: () => new Promise((res, rej) => { server.once('error', rej); server.listen(port, () => res(server.address().port)); }),
    close() { remove('closing'); clearTimeout(gone); server.close(); },
  };
}

export function fromEnv(env = process.env) {
  return fakeDisplay({ port: Number(env.DISPLAY_PORT || 8789), dropS: Number(env.DISPLAY_DROP_S || 0), byeS: Number(env.DISPLAY_BYE_S || 0),
    reason: env.DISPLAY_REASON || '', absolute: !!env.DISPLAY_ABSOLUTE });
}
