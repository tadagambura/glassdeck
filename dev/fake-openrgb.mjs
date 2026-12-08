// A stand-in for OpenRGB's SDK server, for testing pc/GlassDeck.Rgb.cs.
//   node dev/fake-openrgb.mjs [scenario] [--port 6742] [--protocol 6] [--log file]
// It plays a B550M GAMING X WIFI6 with the headers and modes OpenRGB 1.1 gives
// that board, plus a keyboard. The packet layout follows 1.1's RGBController.cpp
// and NetworkServer.cpp. Every request's id goes to the log, one per line, with
// what it changed, so a test can prove what was and wasn't sent.
//
// Scenarios: zero     both addressable headers at 0 LEDs (how 1.1 starts them)
//            sized    D_LED1 has 60 LEDs, D_LED2 is empty
//            noboard  the board's chip is on USB but OpenRGB didn't take it
//            nochip   no board and no chip
//            lossy    like zero, but each device ignores its first request, as
//                     1.1 does when its queue thread misses a wake-up
//            stubborn says yes to a new size but keeps the old one
//            silent   accepts the connection and never answers
//            garbage  answers with something that isn't the SDK protocol
import net from 'node:net';
import fs from 'node:fs';

const args = process.argv.slice(2);
const opt = (name, fallback) => { const i = args.indexOf('--' + name); return i < 0 ? fallback : args[i + 1]; };
const scenario = args[0] && !args[0].startsWith('--') ? args[0] : 'zero';
const PORT = Number(opt('port', 6742));
const SERVER_PROTOCOL = Number(opt('protocol', 6));
const LOG = opt('log', '');

// ------------------------------------------------------------ serialising
const u16 = (n) => { const b = Buffer.alloc(2); b.writeUInt16LE(n); return b; };
const u32 = (n) => { const b = Buffer.alloc(4); b.writeUInt32LE(n >>> 0); return b; };
const str = (s) => { const b = Buffer.from(s + '\0', 'utf8'); return Buffer.concat([u16(b.length), b]); };
const cat = (...parts) => Buffer.concat(parts.flat());

const mode = (m, v) => cat(
  str(m.name), v < 6 ? u32(m.value) : [], u32(m.flags), u32(m.speed[0]), u32(m.speed[1]),
  v >= 3 ? [u32(0), u32(255)] : [], u32(m.colors), u32(m.colors), u32(m.speed[2]), v >= 3 ? u32(255) : [],
  u32(0), u32(m.colorMode), u16(m.colors), Array.from({ length: m.colors }, () => u32(0x0000ff)));

const zone = (z, v) => {
  const matrix = z.matrix ? cat(u32(z.matrix[0]), u32(z.matrix[1]), Array.from({ length: z.matrix[0] * z.matrix[1] }, (_, i) => u32(i))) : Buffer.alloc(0);
  return cat(
    str(z.name), u32(z.type), u32(z.min), u32(z.max), u32(z.leds), u16(matrix.length), matrix,
    v >= 4 ? [u16(z.segments.length), ...z.segments.map((s) => cat(str(s.name), u32(1), u32(s.start), u32(s.leds), v >= 6 ? [u16(0), u32(0)] : []))] : [],
    v >= 5 ? u32(z.resizable ? 0b111110 : 0) : [],
    v >= 6 ? [u32(z.active ?? -1), u16(z.modes.length), ...z.modes.map((m) => mode(m, v)), str(z.label || '')] : []);
};

const device = (d, v) => {
  const leds = d.zones.flatMap((z) => Array.from({ length: z.leds }, (_, i) => `${z.name}, LED ${i + 1}`));
  const body = cat(
    u32(d.type), str(d.name), v >= 1 ? str(d.vendor) : [], str(d.description), str(d.version), str('SERIAL-SECRET'), str('HID: PATH-SECRET'),
    u16(d.modes.length), u32(d.active), d.modes.map((m) => mode(m, v)),
    u16(d.zones.length), d.zones.map((z) => zone(z, v)),
    u16(leds.length), leds.map((n) => cat(str(n), v < 6 ? u32(0) : [])),
    u16(leds.length), leds.map(() => u32(0)),
    v >= 5 ? [u16(0), u32(1)] : [],
    v >= 6 ? [str(d.label || ''), u32(1), Buffer.from('\0')] : []);
  return cat(u32(body.length + 4), body);
};

// -------------------------------------------------------------- the devices
const M = (name, value, flags, colors = 0, colorMode = 0, speed = [0, 0, 0]) => ({ name, value, flags, colors, colorMode, speed });
const boardModes = [
  M('Direct', 0xffff, 0x30, 0, 1), M('Static', 1, 0x50, 1, 2), M('Breathing', 2, 0xd1, 1, 2, [0, 9, 4]),
  M('Color Cycle', 4, 0x11, 0, 0, [0, 9, 4]), M('Wave', 6, 0x11, 0, 0, [0, 9, 4]),
  M('Wave 1', 9, 0x411, 0, 0, [0, 9, 4])];            // 0x400: only for the whole board at once
const zoneModes = boardModes.filter((m) => !(m.flags & 0x400));
const header = (name, leds) => ({ name, type: 1, min: 0, max: 1024, leds, resizable: true, segments: leds ? [{ name: 'Fan 1', start: 0, leds }] : [], modes: zoneModes });
const onboard = (name) => ({ name, type: 0, min: 1, max: 1, leds: 1, resizable: false, segments: [], modes: zoneModes });
const board = {
  id: 7, type: 0, name: 'B550M GAMING X WIFI6', vendor: 'Gigabyte', description: 'IT5702-GIGABYTE V2.0.10.0', version: '0x00020A00',
  active: 1, modes: boardModes,
  zones: [header('D_LED1', scenario === 'sized' ? 60 : 0), header('D_LED2', 0), onboard('LED_C1'), onboard('LED_CPU'), onboard('LED_C2')],
};
const keyboard = {
  id: 12, type: 5, name: 'Test Keyboard', vendor: 'Example', description: 'Keyboard', version: '1', label: 'Tastatur ü',
  active: 0, modes: [M('Direct', 0, 0x20, 0, 1), M('Rainbow Wave', 3, 0x01, 0, 0, [1, 5, 3])],
  zones: [{ name: 'Keyboard', type: 2, min: 104, max: 104, leds: 104, matrix: [6, 21], resizable: false, segments: [], modes: [] }],
};
const devices = ['noboard', 'nochip'].includes(scenario) ? [keyboard] : [keyboard, board];
const chip = (vid, pid, page, usage, product) => cat(u16(vid), u16(pid), u16(0), u16(page), u16(usage), u32(0), str('SERIAL-SECRET'), str('Maker'), str(product), str('PATH-SECRET'));
const chips = [chip(0x1234, 0x0001, 1, 6, 'Test Keyboard')];
if (scenario !== 'nochip') chips.push(chip(0x048d, 0x5702, 0xff89, 0xcc, 'ITE Device'), chip(0x048d, 0x5702, 0xff89, 0x10, 'ITE Device'));

// --------------------------------------------------------------- the server
const server = net.createServer((sock) => {
  let buf = Buffer.alloc(0);
  let v = 0, local = false;
  const ignored = new Set();
  const send = (dev, id, data) => {
    const p = cat(Buffer.from('ORGB'), u32(dev), u32(id), u32(data.length), data);
    // in two writes, like the real server: a reader must not expect whole packets
    sock.write(p.subarray(0, 16 + (data.length >> 1)));
    sock.write(p.subarray(16 + (data.length >> 1)));
  };
  const ack = (dev, id, status = 0) => { if (v >= 6) send(dev, 10, cat(u32(id), u32(status))); };
  const find = (dev) => (v >= 6 ? devices.find((d) => d.id === dev) : devices[dev]);

  // The changes, checked the way 1.1 checks them. Returns a status: 0 is fine,
  // 4 an unknown device, 5 bad data.
  function change(dev, id, data, note) {
    const d = find(dev);
    if (!d) return 4;
    if (id === 1100) { d.active = 0; return 0; }
    if (id === 1000) {
      if (data.length !== 8) return 5;
      const z = d.zones[data.readInt32LE(0)], leds = data.readInt32LE(4);
      note(`${z.name} leds=${leds}`);
      // like 1.1: a fixed zone is left alone, and the answer is still "fine"
      if (z.resizable && scenario !== 'stubborn') { z.leds = leds; z.segments = []; }
      return 0;
    }
    if (data.readUInt32LE(0) !== data.length) return 5;
    const readMode = (at, modes, index) => {
      const n = data.readUInt16LE(at), name = data.toString('utf8', at + 2, at + 1 + n);
      // the whole description has to be what this server sent out
      return modes[index] && name === modes[index].name && data.subarray(at).equals(mode(modes[index], v));
    };
    if (id === 1101) {
      const i = data.readInt32LE(4);
      if (!readMode(8, d.modes, i)) return 5;
      d.active = i; note(`mode=${d.modes[i].name}`);
      return 0;
    }
    const z = d.zones[data.readInt32LE(4)];
    if (!z) return 5;
    if (id === 1103) {
      const i = data.readInt32LE(8);
      if (i >= 0 && !readMode(12, z.modes, i)) return 5;
      z.active = i; note(`${z.name} mode=${i < 0 ? 'board' : z.modes[i].name}`);
      return 0;
    }
    const n = data.readUInt16LE(8);
    if (n > z.leds || data.length !== 10 + n * 4) return 5;
    const colors = Array.from({ length: n }, (_, i) => data.readUInt32LE(10 + i * 4));
    note(`${z.name} n=${n} red=${colors.indexOf(0xff) + 1} blue=${colors.filter((c) => c === 0x400000).length}`);
    return 0;
  }

  function handle(dev, id, data) {
    if ([1000, 1051, 1100, 1101, 1103].includes(id)) {
      let what = '';
      const status = change(dev, id, data, (t) => { what = ' ' + t; });
      if (LOG) fs.appendFileSync(LOG, `${id}${what}${status ? ` REFUSED ${status}` : ''}\n`);
      return ack(dev, id, status);
    }
    if (LOG) fs.appendFileSync(LOG, id + '\n');
    if (id === 40) {
      v = Math.min(data.readUInt32LE(0), SERVER_PROTOCOL);
      send(0, 40, u32(SERVER_PROTOCOL));
      if (v >= 6) send(0, 51, Buffer.from('OpenRGB 1.1 (fake)\0'));
    } else if (id === 52) {
      local = Boolean(data.readUInt32LE(0) & (1 << 16));
      if (v >= 6) send(0, 53, u32(0x7f | (local ? 1 << 16 : 0)));
    } else if (id === 0) {
      if (v >= 6) send(0, 304, Buffer.from('a log line nobody asked for'));
      send(0, 0, v >= 6 ? cat(u32(devices.length), devices.map((d) => u32(d.id))) : u32(devices.length));
    } else if (id === 1) {
      if (scenario === 'lossy' && !ignored.has(dev)) { ignored.add(dev); return; }
      const d = find(dev);
      if (d) send(dev, 1, device(d, v >= 6 ? v : data.length === 4 ? data.readUInt32LE(0) : 0));
    } else if (id === 121) {
      if (!local) return ack(dev, id, 3);
      const body = cat(u16(chips.length), chips);
      send(0, 121, cat(u32(body.length + 4), body));
    }
    ack(dev, id);
  }

  sock.on('error', () => {});
  sock.on('data', (d) => {
    if (scenario === 'silent') return;
    if (scenario === 'garbage') { sock.write('HTTP/1.1 400 Bad Request\r\n\r\n'); return; }
    buf = Buffer.concat([buf, d]);
    while (buf.length >= 16) {
      if (buf.toString('latin1', 0, 4) !== 'ORGB') { sock.destroy(); return; }
      const size = buf.readUInt32LE(12);
      if (buf.length < 16 + size) return;
      const [dev, id, data] = [buf.readUInt32LE(4), buf.readUInt32LE(8), buf.subarray(16, 16 + size)];
      buf = buf.subarray(16 + size);
      handle(dev, id, data);
    }
  });
});
server.listen(PORT, '127.0.0.1', () => console.log(`fake OpenRGB (${scenario}, protocol ${SERVER_PROTOCOL}) on 127.0.0.1:${PORT}`));
