// The pretend PC for android/test.sh: only /display, with a few canned bytes
// for video, on free ports. Prints JSON lines: {"port"} first, then each
// {"input"} and {"post"}. Lines on stdin steer it: cut, bye <why>, mute, unmute,
// refuse <why>, accept, deaf (nothing listens on the stream port it gives), hear.
import http from 'node:http';
import readline from 'node:readline';
import { fakeDisplay } from './fake-display.mjs';

const say = (o) => process.stdout.write(JSON.stringify(o) + '\n');
const AUD = [0, 0, 0, 1, 9, 0xf0];
const KEY = Buffer.from([...AUD, 0, 0, 0, 1, 0x67, 1, 2, 0, 0, 0, 1, 0x68, 3, 0, 0, 1, 0x65, 4]);
const DELTA = Buffer.from([...AUD, 0, 0, 1, 0x41, 5]);
let mute = false, refuse = '', deaf = false;

const d = fakeDisplay({ port: 0, log() {}, onInput: (input) => say({ input }), silentMs: 3000,
  source: (_s, onUnit) => {
    let n = 0;
    const t = setInterval(() => { if (!mute) onUnit(n % 10 ? DELTA : KEY, !(n++ % 10)); }, 10);
    return { stop: () => clearInterval(t) };
  } });
await d.listen();

const server = http.createServer(async (req, res) => {
  let s = '';
  for await (const c of req) s += c;
  const answer = (status, o) => { res.writeHead(status, { 'Content-Type': 'application/json' }); res.end(JSON.stringify(o).replace(/'/g, '\\u0027')); };
  if (req.headers['x-deck-pin'] !== '123456') return answer(401, { error: 'Wrong PIN.' });
  if (req.method === 'GET') return answer(200, d.status());
  const b = JSON.parse(s);
  say({ post: b.op });
  if (refuse && b.op === 'start') return answer(400, { error: refuse });
  const r = d.post(b);
  return answer(200, deaf && b.op === 'start' ? { ...r, port: 1 } : r);
});
server.listen(0, '127.0.0.1', () => say({ port: server.address().port }));

readline.createInterface({ input: process.stdin }).on('line', (line) => {
  const [cmd, ...rest] = line.split(' ');
  const text = rest.join(' ');
  if (cmd === 'cut') d.cut();
  else if (cmd === 'bye') d.end(text);
  else if (cmd === 'mute') mute = true;
  else if (cmd === 'unmute') mute = false;
  else if (cmd === 'refuse') refuse = text;
  else if (cmd === 'accept') refuse = '';
  else if (cmd === 'deaf') deaf = true;
  else if (cmd === 'hear') deaf = false;
  say({ did: cmd, running: d.status().running });
}).on('close', () => process.exit(0));
