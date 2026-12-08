// A pretend tablet for checking the PC side of Extra Display (docs/DISPLAY.md section 11).
import net from 'node:net';

export const sleep = ms => new Promise(r => setTimeout(r, ms));
export const ok = (cond, what) => { if (!cond) throw new Error(`FAILED: ${what}`); console.log(`ok: ${what}`); };

export function api(pin, host = '127.0.0.1') {
  const http = async (method, body) => {
    const r = await fetch(`http://${host}:8787/display`, {
      method, headers: { 'X-Deck-Pin': pin, 'Content-Type': 'application/json' }, body: body && JSON.stringify(body),
    });
    return { status: r.status, ...(await r.json()) };
  };
  return { http, start: (o = {}) => http('POST', { op: 'start', width: 1024, height: 640, fps: 30, ...o }) };
}

export async function until(f, ms, what) {
  const end = Date.now() + ms;
  while (!f()) { if (Date.now() > end) throw new Error(`FAILED: timed out on ${what}`); await sleep(50); }
}

export class Tablet {
  constructor(port, token, host = '127.0.0.1') {
    this.messages = []; this.busy = 0; this.closed = false; this.raw = 0;
    let buf = Buffer.alloc(0);
    this.s = net.connect(port, host, () => this.s.write(JSON.stringify({ token }) + '\n'));
    this.s.setNoDelay(true);
    this.s.on('data', d => {
      this.raw += d.length;
      buf = Buffer.concat([buf, d]);
      while (buf.length >= 4 && buf.length >= 4 + buf.readUInt32BE(0)) {
        const n = buf.readUInt32BE(0);
        // type 0: the PC is still working on the first picture
        if (buf[4] === 0) this.busy++;
        else this.messages.push({ type: buf[4], body: Buffer.from(buf.subarray(5, 4 + n)), at: Date.now() });
        buf = buf.subarray(4 + n);
      }
    });
    this.s.on('error', () => {});
    this.s.on('close', () => { this.closed = true; });
  }
  send(o) { const j = Buffer.from(JSON.stringify(o)); const h = Buffer.alloc(4); h.writeUInt32BE(j.length); this.s.write(Buffer.concat([h, j])); }
  beat() { this.timer = setInterval(() => this.send({ t: 'stats', decoded: 1, dropped: 0 }), 2000); }
  quiet() { clearInterval(this.timer); }
  frames() { return this.messages.filter(m => m.type === 2 || m.type === 3); }
  bye() { const m = this.messages.find(x => x.type === 5); return m && JSON.parse(m.body).reason; }
  until(f, ms, what) { return until(f, ms, what); }
}
