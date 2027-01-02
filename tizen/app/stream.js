/*
 * Reads a live channel (MPEG-TS) by itself, for what Samsung's player doesn't tell of: its subtitles.
 *
 * Plain script for Chromium 69 and later, like the others. One global, `Stream`:
 * - Reader(on): takes the stream apart. `on.tracks(list)`, `on.packet(track, { pts, dts, data })`.
 * - Picture(), Sound(): make pieces of MP4 out of H.264, MPEG sound and AAC, for the web engine's own player.
 * - Dvb(track), Teletext(track): make what is to be drawn out of subtitles: `take(packet)` returns a list of
 *   { pts, until, images } or { pts, lines }. Nothing in it means that the screen gets empty.
 * - watch(link, video, canvas): all of it together, over one connection.
 *
 * Times are those of the stream: 90,000 in a second, 33 bits.
 */
(function () {
  'use strict';

  const TURN = Math.pow(2, 33);
  /** How far `a` is after `b`. The clock of a stream begins anew after 26 hours. */
  function after(a, b) { let d = (a - b) % TURN; if (d > TURN / 2) d -= TURN; if (d < -TURN / 2) d += TURN; return d; }

  function join(parts) {
    let size = 0, at = 0;
    parts.forEach(function (p) { size += p.length; });
    const all = new Uint8Array(size);
    parts.forEach(function (p) { all.set(p, at); at += p.length; });
    return all;
  }

  // Taking it apart

  function letters(d, at) { return String.fromCharCode(d[at], d[at + 1], d[at + 2]).replace(/[^a-zA-Z]/g, '').toLowerCase(); }

  function Reader(on) {
    let rest = new Uint8Array(0), programme = -1, known = '', tracks = {};
    const parts = {}, tables = {};
    const self = { bytes: 0, lost: 0, tracks: [] };

    // A table that may reach over several packets.
    function table(pid, d, begins, then) {
      if (begins) { const skip = d[0] + 1; if (skip > d.length) return; tables[pid] = d.slice(skip); }
      else if (tables[pid]) tables[pid] = join([tables[pid], d]); else return;
      const t = tables[pid];
      if (t.length < 3) return;
      const size = 3 + ((t[1] & 15) << 8 | t[2]);
      if (t.length < size) return;
      delete tables[pid];
      then(t.subarray(0, size - 4));
    }

    function programmes(t) {
      if (t[0] !== 0) return;
      for (let i = 8; i + 4 <= t.length; i += 4) if (t[i] << 8 | t[i + 1]) { programme = (t[i + 2] & 31) << 8 | t[i + 3]; return; }
    }

    function streams(t) {
      if (t[0] !== 2) return;
      const text = String.fromCharCode.apply(null, t.subarray(8));
      if (text === known) return;
      known = text;
      const all = [], old = tracks;
      for (let i = 12 + ((t[10] & 15) << 8 | t[11]); i + 5 <= t.length;) {
        const type = t[i], pid = (t[i + 1] & 31) << 8 | t[i + 2], end = Math.min(t.length, i + 5 + ((t[i + 3] & 15) << 8 | t[i + 4]));
        const base = { pid: pid, type: type, kind: { 1: 'mpeg2', 2: 'mpeg2', 3: 'mpeg', 4: 'mpeg', 15: 'aac', 17: 'latm', 27: 'h264', 36: 'hevc', 129: 'ac3', 135: 'eac3' }[type] || '', language: '' };
        const made = [];
        for (let n = i + 5; n + 2 <= end; n += 2 + t[n + 1]) {
          const tag = t[n], to = Math.min(end, n + 2 + t[n + 1]);
          if (tag === 10 && to - n >= 5) base.language = letters(t, n + 2);
          if (tag === 0x6a) base.kind = 'ac3';
          if (tag === 0x7a) base.kind = 'eac3';
          if (tag === 0x59) for (let k = n + 2; k + 8 <= to; k += 8) made.push({ kind: 'dvb', language: letters(t, k), hard: t[k + 3] >= 0x20 && t[k + 3] < 0x30, page: t[k + 4] << 8 | t[k + 5], more: t[k + 6] << 8 | t[k + 7] });
          if (tag === 0x56) for (let k = n + 2; k + 5 <= to; k += 5) if (t[k + 3] >> 3 === 2 || t[k + 3] >> 3 === 5) made.push({ kind: 'teletext', language: letters(t, k), hard: t[k + 3] >> 3 === 5, page: ((t[k + 3] & 7) || 8) << 8 | t[k + 4] });
        }
        if (made.length) made.forEach(function (m) { all.push(Object.assign({ pid: pid, type: type }, m)); }); else all.push(base);
        i = end;
      }
      tracks = {};
      all.forEach(function (x) { (tracks[x.pid] = tracks[x.pid] || []).push(x); });
      Object.keys(old).forEach(function (pid) { if (!tracks[pid]) delete parts[pid]; });
      self.tracks = all;
      on.tracks(all);
    }

    function done(pid) {
      const p = parts[pid];
      delete parts[pid];
      if (!p || !p.size) return;
      const d = join(p.all);
      if (d.length < 9 || d[0] || d[1] || d[2] !== 1) return;
      const time = function (i) { return (d[i] & 14) * 536870912 + (d[i + 1] << 22 | (d[i + 2] & 254) << 14 | d[i + 3] << 7 | d[i + 4] >> 1); };
      const pts = d[7] & 128 && d.length >= 14 ? time(9) : -1, dts = (d[7] & 192) === 192 && d.length >= 19 ? time(14) : pts;
      const it = { pts: pts, dts: dts, data: d.subarray(9 + d[8]) };
      (tracks[pid] || []).forEach(function (t) { on.packet(t, it); });
    }

    function packet(d) {
      const pid = (d[1] & 31) << 8 | d[2], begins = !!(d[1] & 64), how = d[3] >> 4 & 3;
      if (d[1] & 128) { self.lost++; return; }
      if (!(how & 1) || pid === 8191) return;
      const from = how & 2 ? 5 + d[4] : 4;
      if (from >= 188) return;
      const body = d.subarray(from, 188);
      if (pid === 0) return table(pid, body, begins, programmes);
      if (pid === programme) return table(pid, body, begins, streams);
      if (!tracks[pid]) return;
      if (begins) {
        done(pid);
        parts[pid] = { all: [], size: 0, want: body.length >= 6 ? body[4] << 8 | body[5] : 0, next: d[3] & 15 };
        if (parts[pid].want) parts[pid].want += 6;
      }
      const p = parts[pid];
      if (!p) return;
      if ((d[3] & 15) !== p.next) {
        // The same one again is allowed. Otherwise something is missing, and this piece with it.
        if ((d[3] & 15) === (p.next + 15) % 16) return;
        self.lost++;
        delete parts[pid];
        return;
      }
      p.next = (p.next + 1) % 16;
      p.all.push(body);
      p.size += body.length;
      if (p.want && p.size >= p.want) done(pid);
    }

    self.push = function (chunk) {
      self.bytes += chunk.length;
      const d = rest.length ? join([rest, chunk]) : chunk;
      let at = 0;
      while (at + 188 <= d.length) {
        if (d[at] === 71 && (at + 188 >= d.length || d[at + 188] === 71)) { packet(d.subarray(at, at + 188)); at += 188; } else at++;
      }
      rest = d.slice(at);
    };
    return self;
  }

  // Bits

  function Bits(d, at) {
    let p = (at || 0) * 8;
    const self = {
      left: function () { return d.length * 8 - p; },
      get: function (n) { let v = 0; while (n--) { v = v * 2 + ((d[p >> 3] || 0) >> 7 - (p & 7) & 1); p++; } return v; },
      ue: function () { let n = 0; while (self.left() > 0 && !self.get(1)) n++; return Math.pow(2, n) - 1 + self.get(Math.min(n, 32)); },
      se: function () { const v = self.ue(); return v & 1 ? (v + 1) / 2 : -v / 2; },
      align: function () { p = p + 7 & ~7; },
      at: function () { return p >> 3; }
    };
    return self;
  }

  // H.264

  /** The pieces between the start codes. */
  function units(d) {
    const all = [];
    let from = -1;
    for (let i = 0; i + 2 < d.length; i++) {
      if (d[i + 2] > 1) { i += 2; continue; }
      if (d[i] || d[i + 1] || d[i + 2] !== 1) continue;
      if (from >= 0) all.push([from, i]);
      from = i + 3;
      i += 2;
    }
    if (from >= 0) all.push([from, d.length]);
    return all.map(function (u) { let end = u[1]; while (end > u[0] && !d[end - 1]) end--; return d.subarray(u[0], end); }).filter(function (u) { return u.length; });
  }

  function plain(d) {
    const out = [];
    for (let i = 0; i < d.length; i++) { if (i > 1 && d[i] === 3 && !d[i - 1] && !d[i - 2]) continue; out.push(d[i]); }
    return new Uint8Array(out);
  }

  function shapeOf(sps) {
    const b = Bits(plain(sps), 4), profile = sps[1];
    b.ue();
    let colour = 1;
    if ([100, 110, 122, 244, 44, 83, 86, 118, 128].indexOf(profile) >= 0) {
      colour = b.ue();
      if (colour === 3) b.get(1);
      b.ue(); b.ue(); b.get(1);
      if (b.get(1)) for (let i = 0; i < (colour === 3 ? 12 : 8); i++) if (b.get(1)) for (let n = 0, last = 8, next = 8; n < (i < 6 ? 16 : 64); n++) { if (next) next = (last + b.se() + 256) % 256; last = next || last; }
    }
    b.ue();
    const order = b.ue();
    if (order === 0) b.ue(); else if (order === 1) { b.get(1); b.se(); b.se(); for (let n = b.ue(); n > 0; n--) b.se(); }
    b.ue(); b.get(1);
    const wide = (b.ue() + 1) * 16, lines = b.ue() + 1, whole = b.get(1);
    if (!whole) b.get(1);
    b.get(1);
    let cut = [0, 0, 0, 0];
    if (b.get(1)) cut = [b.ue(), b.ue(), b.ue(), b.ue()];
    const across = colour === 1 || colour === 2 ? 2 : 1, down = (colour === 1 ? 2 : 1) * (whole ? 1 : 2);
    return { width: wide - (cut[0] + cut[1]) * across, height: lines * 16 * (whole ? 1 : 2) - (cut[2] + cut[3]) * down, interlaced: !whole };
  }

  // MP4

  function u32(n) { return [n >>> 24 & 255, n >>> 16 & 255, n >>> 8 & 255, n & 255]; }
  function u64(n) { return u32(Math.floor(n / 4294967296)).concat(u32(n % 4294967296)); }
  function u16(n) { return [n >> 8 & 255, n & 255]; }
  function zeros(n) { return new Uint8Array(n); }
  function box(name) {
    const body = join(Array.prototype.slice.call(arguments, 1).map(function (p) { return p instanceof Uint8Array ? p : new Uint8Array(p); }));
    return join([new Uint8Array(u32(body.length + 8)), new Uint8Array([0, 1, 2, 3].map(function (i) { return name.charCodeAt(i); })), body]);
  }

  const MATRIX = [].concat(u32(65536), u32(0), u32(0), u32(0), u32(65536), u32(0), u32(0), u32(0), u32(1073741824));
  function beginning(entry, shape) {
    const sound = !shape;
    return join([
      box('ftyp', [105, 115, 111, 53], u32(1), [105, 115, 111, 53, 97, 118, 99, 49]),
      box('moov',
        box('mvhd', zeros(12), u32(90000), u32(0), u32(65536), [1, 0], zeros(10), MATRIX, zeros(24), u32(2)),
        box('trak',
          box('tkhd', u32(7), zeros(8), u32(1), zeros(16), [0, 0], [0, 0], sound ? [1, 0] : [0, 0], [0, 0], MATRIX, u32(sound ? 0 : shape.width * 65536), u32(sound ? 0 : shape.height * 65536)),
          box('mdia',
            box('mdhd', zeros(12), u32(90000), u32(0), [85, 196, 0, 0]),
            box('hdlr', zeros(8), sound ? [115, 111, 117, 110] : [118, 105, 100, 101], zeros(13)),
            box('minf',
              sound ? box('smhd', zeros(8)) : box('vmhd', u32(1), zeros(8)),
              box('dinf', box('dref', zeros(4), u32(1), box('url ', u32(1)))),
              box('stbl', box('stsd', zeros(4), u32(1), entry), box('stts', zeros(8)), box('stsc', zeros(8)), box('stsz', zeros(12)), box('stco', zeros(8)))))),
        box('mvex', box('trex', zeros(4), u32(1), u32(1), zeros(12))))
    ]);
  }

  let pieces = 0;
  /** `samples`: { data, length, shift, key }. */
  function piece(from, samples) {
    const rows = [];
    samples.forEach(function (s) { rows.push.apply(rows, u32(s.length).concat(u32(s.data.length), u32(s.key ? 0x2000000 : 0x1010000), u32(s.shift))); });
    const head = function (to) {
      return box('moof', box('mfhd', zeros(4), u32(pieces)), box('traf', box('tfhd', u32(0x20000), u32(1)), box('tfdt', [1, 0, 0, 0], u64(from)), box('trun', [1, 0, 15, 1], u32(samples.length), u32(to), rows)));
    };
    pieces++;
    return join([head(head(0).length + 8), box('mdat', join(samples.map(function (s) { return s.data; })))]);
  }

  /** `take(packet, zero)` returns what is to be added, and sets `type`, `shape` and `start` once they are known. */
  function Picture() {
    let sps = null, pps = null, told = '', held = [], begun = null;
    const self = { type: '', shape: null, keys: 0, frames: 0, start: null, entry: null };
    self.take = function (p, zero) {
      const own = [];
      let key = false, slice = false;
      units(p.data).forEach(function (u) {
        const kind = u[0] & 31;
        if (kind === 7) sps = u.slice(); else if (kind === 8) pps = u.slice();
        if (kind === 7 || kind === 8 || kind === 9 || kind > 11) return;
        if (kind === 5) key = true;
        // Many channels never have a picture that is marked as a beginning. Those that need no other are as good.
        if (kind === 1 && !slice) { const b = Bits(u.subarray(0, 24), 1); b.ue(); if (b.ue() % 5 === 2 && sps) key = key || fresh(p.data); }
        if (kind === 1 || kind === 5) slice = true;
        own.push(new Uint8Array(u32(u.length)), u);
      });
      if (!sps || !pps || !slice || p.pts < 0 || begun === null && !key) return [];
      // Those that are shown before the first whole one need others that never came.
      if (begun === null) begun = p.pts; else if (begun >= 0 && !key) { if (after(p.pts, begun) < 0) return []; } else begun = -1;
      self.frames++;
      if (key) self.keys++;
      const out = [], now = sps.join() + ' ' + pps.join();
      if (key && now !== told) {
        if (told) { const l = flush(p, zero); if (l) out.push(l); }
        told = now;
        self.shape = shapeOf(sps);
        self.type = 'video/mp4; codecs="avc1.' + [1, 2, 3].map(function (i) { return (sps[i] < 16 ? '0' : '') + sps[i].toString(16); }).join('') + '"';
        const s = self.shape;
        out.push(beginning(box('avc1', zeros(6), [0, 1], zeros(16), u16(s.width), u16(s.height), u32(0x480000), u32(0x480000), zeros(4), [0, 1], zeros(32), [0, 24, 255, 255],
          box('avcC', [1, sps[1], sps[2], sps[3], 255, 225], u16(sps.length), sps, [1], u16(pps.length), pps)), s));
      } else if (held.length && (key || after(p.dts, held[0].dts) > 36000)) { const l = flush(p, zero); if (l) out.push(l); }
      held.push({ dts: p.dts, pts: p.pts, data: join(own), key: key });
      return out;
    };
    // A picture that needs no other comes with the description of the stream before it.
    function fresh(d) { for (let i = 0; i + 3 < Math.min(d.length, 400); i++) if (!d[i] && !d[i + 1] && d[i + 2] === 1 && (d[i + 3] & 31) === 7) return true; return false; }
    function flush(next, zero) {
      const first = held[0];
      if (!first) return null;
      const samples = held.map(function (s, i) {
        const length = after((held[i + 1] || next).dts, s.dts);
        // A jump of the clock is no long picture.
        return { data: s.data, key: s.key, length: length > 0 && length < 90000 ? length : 3600, shift: after(s.pts, s.dts) };
      });
      held = [];
      const from = after(first.dts, zero);
      if (self.start === null) self.start = from / 90000;
      return from < 0 ? null : piece(from, samples);
    }
    return self;
  }

  const RATES = [[11025, 12000, 8000], null, [22050, 24000, 16000], [44100, 48000, 32000]];
  const SPEEDS = { 11: [32, 64, 96, 128, 160, 192, 224, 256, 288, 320, 352, 384, 416, 448], 12: [32, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 384], 13: [32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320],
    21: [32, 48, 56, 64, 80, 96, 112, 128, 144, 160, 176, 192, 224, 256], 22: [8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160], 23: [8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160] };
  function mpegFrame(d, i) {
    if (d[i] !== 255 || (d[i + 1] & 224) !== 224) return null;
    const version = d[i + 1] >> 3 & 3, layer = 4 - (d[i + 1] >> 1 & 3), speed = d[i + 2] >> 4, rate = d[i + 2] >> 2 & 3;
    if (version === 1 || layer === 4 || !speed || speed === 15 || rate === 3) return null;
    const hz = RATES[version][rate], kbit = SPEEDS[(version === 3 ? 10 : 20) + layer][speed - 1], pad = d[i + 2] >> 1 & 1;
    const samples = layer === 1 ? 384 : layer === 3 && version !== 3 ? 576 : 1152;
    return { size: layer === 1 ? (Math.floor(12000 * kbit / hz) + pad) * 4 : Math.floor(samples * 125 * kbit / hz) + pad, samples: samples, hz: hz, channels: d[i + 3] >> 6 === 3 ? 1 : 2, layer: layer, head: 0 };
  }
  const HZ = [96000, 88200, 64000, 48000, 44100, 32000, 24000, 22050, 16000, 12000, 11025, 8000, 7350];
  function aacFrame(d, i) {
    if (d[i] !== 255 || (d[i + 1] & 246) !== 240 || i + 7 > d.length) return null;
    const rate = d[i + 2] >> 2 & 15, size = (d[i + 3] & 3) << 11 | d[i + 4] << 3 | d[i + 5] >> 5;
    if (!HZ[rate] || size < 8) return null;
    return { size: size, samples: 1024, hz: HZ[rate], rate: rate, object: (d[i + 2] >> 6) + 1, channels: (d[i + 2] & 1) << 2 | d[i + 3] >> 6, head: d[i + 1] & 1 ? 7 : 9 };
  }

  /** `way`: how it is handed over, one of those that `soundWays` tells. */
  function Sound(kind, way) {
    let rest = new Uint8Array(0), at = -1, held = [], told = false;
    const self = { info: null, frames: 0 };
    const read = kind === 'aac' ? aacFrame : mpegFrame;
    self.take = function (p, zero) {
      const d = rest.length ? join([rest, p.data]) : p.data, out = [], had = rest.length;
      let i = 0;
      if (at < 0 || p.pts >= 0 && Math.abs(after(p.pts, at)) > 9000) { if (p.pts < 0) return out; at = p.pts; if (held.length) out.push(flush(zero)); i = had; }
      for (; i + 9 < d.length;) {
        const f = read(d, i);
        if (!f) { i++; continue; }
        if (i + f.size > d.length) break;
        self.frames++;
        self.info = f;
        if (way === 'audio/mpeg') {
          if (after(at, zero) >= 0) { if (self.start === undefined) self.start = after(at, zero) / 90000; out.push(d.slice(i, i + f.size)); }
        } else {
          if (!told) { told = true; out.push(beginning(entry(f))); }
          held.push({ at: at, data: d.slice(i + f.head, i + f.size), length: Math.round(f.samples * 90000 / f.hz), shift: 0, key: true });
          if (held.length >= 16) { const l = flush(zero); if (l) out.push(l); }
        }
        at += f.samples * 90000 / f.hz;
        i += f.size;
      }
      rest = d.slice(i);
      if (rest.length > 20000) rest = new Uint8Array(0);
      return out.filter(Boolean);
    };
    function flush(zero) {
      const from = Math.round(after(held[0].at, zero)), all = held;
      held = [];
      return from < 0 ? null : piece(from, all);
    }
    function entry(f) {
      const aac = kind === 'aac' ? [5, 2, f.object << 3 | f.rate >> 1, (f.rate & 1) << 7 | f.channels << 3] : [];
      const inner = [4, 13 + aac.length, kind === 'aac' ? 64 : parseInt(way.slice(-3), 16), 21].concat([0, 0, 0], u32(0), u32(0), aac);
      return box('mp4a', zeros(6), [0, 1], zeros(8), u16(f.channels), [0, 16, 0, 0, 0, 0], u16(f.hz), [0, 0],
        box('esds', zeros(4), [3, 3 + inner.length + 3, 0, 1, 0], inner, [6, 1, 2]));
    }
    return self;
  }

  // DVB subtitles (EN 300 743)

  function Dvb(track) {
    let screen = { width: 720, height: 576, x: 0, y: 0 }, regions = {}, cluts = {}, objects = {}, page = null;
    const self = { sets: 0 };

    function colours(id) {
      if (cluts[id]) return cluts[id];
      const c = cluts[id] = { 2: [], 4: [], 8: [] };
      c[2] = [[0, 0, 0, 0], [255, 255, 255, 255], [0, 0, 0, 255], [127, 127, 127, 255]];
      for (let i = 0; i < 16; i++) { const v = i < 8 ? 255 : 127; c[4][i] = [i & 1 ? v : 0, i & 2 ? v : 0, i & 4 ? v : 0, i ? 255 : 0]; }
      for (let i = 0; i < 256; i++) c[8][i] = [(i & 1 ? 85 : 0) + (i & 16 ? 170 : 0), (i & 2 ? 85 : 0) + (i & 32 ? 170 : 0), (i & 4 ? 85 : 0) + (i & 64 ? 170 : 0), i ? (i & 136) === 8 ? 127 : 255 : 0];
      return c;
    }

    function clut(d) {
      const c = colours(d[0]);
      for (let i = 2; i + 4 <= d.length;) {
        const id = d[i], flags = d[i + 1];
        let y, cr, cb, t;
        if (flags & 1) { if (i + 6 > d.length) break; y = d[i + 2]; cr = d[i + 3]; cb = d[i + 4]; t = d[i + 5]; i += 6; } else {
          y = d[i + 2] & 252; cr = (d[i + 2] & 3) << 6 | (d[i + 3] >> 6) << 4; cb = (d[i + 3] >> 2 & 15) << 4; t = (d[i + 3] & 3) * 85; i += 4;
        }
        const l = 1.164 * (y - 16), fit = function (v) { return Math.max(0, Math.min(255, Math.round(v))); };
        const rgb = y ? [fit(l + 1.596 * (cr - 128)), fit(l - 0.813 * (cr - 128) - 0.391 * (cb - 128)), fit(l + 2.018 * (cb - 128)), 255 - t] : [0, 0, 0, 0];
        if (flags & 128 && id < 4) c[2][id] = rgb;
        if (flags & 64 && id < 16) c[4][id] = rgb;
        if (flags & 32) c[8][id] = rgb;
      }
    }

    // One field of an object, into all regions that have it.
    function lines(d, r, x0, y0, whole) {
      const maps = { 24: [0, 7, 8, 15], 28: [0, 119, 136, 255], 48: [] };
      for (let i = 0; i < 16; i++) maps[48][i] = i * 17;
      let x = x0, y = y0, b = Bits(d);
      const put = function (run, c, depth) {
        const v = depth < r.depth ? maps[depth * 10 + r.depth][c] : c;
        if (y >= 0 && y < r.height && !(whole && c === 1)) for (let n = Math.max(x, 0); n < Math.min(x + run, r.width); n++) r.pixels[y * r.width + n] = v;
        x += run;
      };
      while (b.left() >= 8) {
        const kind = b.get(8);
        if (kind === 0xf0) { x = x0; y += 2; continue; }
        if (kind === 0x20) { maps[24] = [0, 1, 2, 3].map(function () { return b.get(4); }); continue; }
        if (kind === 0x21) { maps[28] = [0, 1, 2, 3].map(function () { return b.get(8); }); continue; }
        if (kind === 0x22) { for (let i = 0; i < 16; i++) maps[48][i] = b.get(8); continue; }
        if (kind < 0x10 || kind > 0x12) return;
        const depth = kind === 0x10 ? 2 : kind === 0x11 ? 4 : 8;
        for (let end = false; !end && b.left() > 0;) {
          const c = b.get(depth);
          if (c) { put(1, c, depth); continue; }
          if (depth === 2) {
            if (b.get(1)) { const n = b.get(3) + 3; put(n, b.get(2), 2); } else if (b.get(1)) put(1, 0, 2); else {
              const s = b.get(2);
              if (s === 0) end = true; else if (s === 1) put(2, 0, 2); else { const n = s === 2 ? b.get(4) + 12 : b.get(8) + 29; put(n, b.get(2), 2); }
            }
          } else if (depth === 4) {
            if (!b.get(1)) { const n = b.get(3); if (n) put(n + 2, 0, 4); else end = true; } else if (!b.get(1)) { const n = b.get(2) + 4; put(n, b.get(4), 4); } else {
              const s = b.get(2);
              if (s < 2) put(s + 1, 0, 4); else { const n = s === 2 ? b.get(4) + 9 : b.get(8) + 25; put(n, b.get(4), 4); }
            }
          } else if (!b.get(1)) { const n = b.get(7); if (n) put(n, 0, 8); else end = true; } else { const n = b.get(7); put(n, b.get(8), 8); }
        }
        b.align();
      }
    }

    function object(d) {
      const id = d[0] << 8 | d[1], coding = d[2] >> 2 & 3, whole = !!(d[2] & 2);
      if (coding) return;
      const top = d[3] << 8 | d[4], low = d[5] << 8 | d[6];
      Object.keys(regions).forEach(function (k) {
        const r = regions[k];
        r.objects.filter(function (o) { return o.id === id; }).forEach(function (o) {
          lines(d.subarray(7, 7 + top), r, o.x, o.y, whole);
          // Without lines of its own, the second field has those of the first.
          lines(low ? d.subarray(7 + top, 7 + top + low) : d.subarray(7, 7 + top), r, o.x, o.y + 1, whole);
        });
      });
    }

    function region(d) {
      const id = d[0], wide = d[2] << 8 | d[3], high = d[4] << 8 | d[5], depth = [0, 2, 4, 8][d[6] >> 2 & 3] || 4;
      if (!wide || !high || wide > 1920 || high > 1088) return;
      let r = regions[id];
      if (!r || r.width !== wide || r.height !== high || r.depth !== depth) r = regions[id] = { width: wide, height: high, depth: depth, pixels: new Uint8Array(wide * high) };
      if (d[1] & 8) r.pixels.fill(depth === 8 ? d[8] : depth === 4 ? d[9] >> 4 : d[9] >> 2 & 3);
      r.clut = d[7];
      r.objects = [];
      for (let i = 10; i + 6 <= d.length;) {
        const kind = d[i + 2] >> 6;
        r.objects.push({ id: d[i] << 8 | d[i + 1], x: (d[i + 2] & 15) << 8 | d[i + 3], y: (d[i + 4] & 15) << 8 | d[i + 5] });
        i += kind === 1 || kind === 2 ? 8 : 6;
      }
    }

    function drawn(pts) {
      self.sets++;
      const images = page.regions.filter(function (p) { return regions[p.id]; }).map(function (p) {
        const r = regions[p.id], c = colours(r.clut)[r.depth], rgba = new Uint8ClampedArray(r.width * r.height * 4);
        let seen = false;
        for (let i = 0; i < r.pixels.length; i++) { const v = c[r.pixels[i]]; if (!v || !v[3]) continue; seen = true; rgba[i * 4] = v[0]; rgba[i * 4 + 1] = v[1]; rgba[i * 4 + 2] = v[2]; rgba[i * 4 + 3] = v[3]; }
        return seen ? { x: p.x + screen.x, y: p.y + screen.y, width: r.width, height: r.height, rgba: rgba } : null;
      }).filter(Boolean);
      return { pts: pts, until: pts + page.seconds * 90000, screen: { width: screen.width, height: screen.height }, images: images };
    }

    self.take = function (p) {
      const d = p.data, out = [];
      if (d[0] !== 0x20 || d[1] !== 0) return out;
      let fresh = false;
      for (let i = 2; i + 6 <= d.length && d[i] === 15;) {
        const kind = d[i + 1], of = d[i + 2] << 8 | d[i + 3], size = d[i + 4] << 8 | d[i + 5], b = d.subarray(i + 6, i + 6 + size);
        i += 6 + size;
        if (i > d.length) break;
        if (of !== track.page && of !== track.more) continue;
        if (kind === 0x10) {
          if (b[1] >> 2 & 3) { regions = {}; cluts = {}; }
          page = { seconds: b[0], regions: [] };
          for (let n = 2; n + 6 <= b.length; n += 6) page.regions.push({ id: b[n], x: b[n + 2] << 8 | b[n + 3], y: b[n + 4] << 8 | b[n + 5] });
          fresh = true;
        } else if (kind === 0x11) region(b); else if (kind === 0x12) clut(b); else if (kind === 0x13) object(b); else if (kind === 0x14) {
          screen = { width: (b[1] << 8 | b[2]) + 1, height: (b[3] << 8 | b[4]) + 1, x: 0, y: 0 };
          if (b[0] & 8) { screen.x = b[5] << 8 | b[6]; screen.y = b[9] << 8 | b[10]; }
        } else if (kind === 0x80 && fresh && page) { out.push(drawn(p.pts)); fresh = false; }
      }
      if (fresh && page) out.push(drawn(p.pts));
      return out;
    };
    return self;
  }

  // Teletext (EN 300 706), its subtitle pages

  const PLACES = [0x23, 0x24, 0x40, 0x5b, 0x5c, 0x5d, 0x5e, 0x5f, 0x60, 0x7b, 0x7c, 0x7d, 0x7e];
  const SETS = ['£$@←½→↑#—¼‖¾÷', 'éïàëêùî#èâôûç', '#¤ÉÄÖÅÜ_éäöåü', '#ůčťžýířéáěúš', '#$§ÄÖÜ^_°äöüß', 'ç$¡áéíóú¿üñèà', '£$é°ç→↑#ùàòèì'];
  const TINTS = ['#000000', '#ff5555', '#55ff55', '#ffff55', '#7777ff', '#ff55ff', '#55ffff', '#ffffff'];
  const TURNED = new Uint8Array(256), HAM = new Int8Array(256).fill(-1);
  for (let i = 0; i < 256; i++) { let v = 0; for (let b = 0; b < 8; b++) if (i >> b & 1) v |= 128 >> b; TURNED[i] = v; }
  [0x15, 0x02, 0x49, 0x5e, 0x64, 0x73, 0x38, 0x2f, 0xd0, 0xc7, 0x8c, 0x9b, 0xa1, 0xb6, 0xfd, 0xea].forEach(function (c, v) {
    HAM[c] = v;
    for (let b = 0; b < 8; b++) HAM[c ^ 1 << b] = v;
  });

  function Teletext(track) {
    const magazine = track.page >> 8 & 7, number = track.page & 255;
    let open = null, last = '';
    const self = { sets: 0 };

    function line(d, set) {
      const parts = [];
      let text = '', tint = 7, boxed = false, mosaic = false;
      const end = function () { if (text.trim()) parts.push({ text: text.replace(/\s+/g, ' '), tint: TINTS[tint] }); text = ''; };
      for (let i = 0; i < 40; i++) {
        const c = d[i] & 127;
        if (c < 8) { const kept = tint; if (c !== kept) end(); tint = c; mosaic = false; text += ' '; continue; }
        if (c === 11) { boxed = true; continue; }
        if (c === 10) { boxed = false; text += ' '; continue; }
        if (c >= 16 && c < 24) { mosaic = true; continue; }
        if (c < 32) { text += ' '; continue; }
        if (!boxed) continue;
        if (mosaic && (c < 64 || c > 95)) { text += ' '; continue; }
        const n = PLACES.indexOf(c);
        text += n >= 0 ? (SETS[set] || SETS[0]).charAt(n) : c === 127 ? '■' : String.fromCharCode(c);
      }
      end();
      return parts;
    }

    function finish(out) {
      if (!open) return;
      const o = open, lines = Object.keys(o.rows).map(Number).sort(function (a, b) { return a - b; }).map(function (n) { return { row: n, parts: line(o.rows[n], o.set) }; }).filter(function (l) { return l.parts.length; });
      open = null;
      const now = JSON.stringify(lines);
      if (now === last) return;
      last = now;
      self.sets++;
      out.push({ pts: o.pts, until: o.pts + 30 * 90000, lines: lines });
    }

    self.take = function (p) {
      const d = p.data, out = [];
      if (d[0] < 0x10 || d[0] > 0x1f) return out;
      for (let i = 1; i + 2 <= d.length; i += 2 + d[i + 1]) {
        if (d[i] !== 2 && d[i] !== 3 || d[i + 1] !== 44 || i + 46 > d.length) continue;
        const u = d.slice(i + 4, i + 46).map(function (v) { return TURNED[v]; }), a = HAM[u[0]], b = HAM[u[1]];
        if (a < 0 || b < 0) continue;
        const mag = a & 7, row = a >> 3 | b << 1;
        if (row === 0) {
          const page = HAM[u[3]] << 4 | HAM[u[2]], flags = HAM[u[9]], erase = HAM[u[5]] >> 3 & 1;
          if (HAM[u[2]] < 0 || HAM[u[3]] < 0) continue;
          if (open && (mag === magazine || flags & 1)) finish(out);
          if (mag === magazine && page === number) open = { pts: p.pts, set: flags >> 1 & 7, rows: {}, erase: erase };
        } else if (open && mag === magazine && row < 24) open.rows[row] = u.slice(2);
      }
      // Most send a page whole. What began is shown without waiting for the next one, which may be seconds away.
      if (open && Object.keys(open.rows).length) finish(out);
      return out;
    };
    return self;
  }

  // Drawing

  function draw(canvas, it) {
    const g = canvas.getContext('2d'), W = canvas.width, H = canvas.height;
    g.clearRect(0, 0, W, H);
    if (!it) return;
    if (it.images) {
      const x = W / it.screen.width, y = H / it.screen.height;
      it.images.forEach(function (i) {
        const c = document.createElement('canvas');
        c.width = i.width;
        c.height = i.height;
        c.getContext('2d').putImageData(new ImageData(i.rgba, i.width, i.height), 0, 0);
        g.drawImage(c, i.x * x, i.y * y, i.width * x, i.height * y);
      });
      return;
    }
    const high = Math.round(H / 19);
    g.font = '600 ' + Math.round(high * 0.78) + 'px sans-serif';
    g.textBaseline = 'middle';
    // Together at the bottom, or at the top if that is where they belong.
    const top = it.lines.length && it.lines[it.lines.length - 1].row < 12;
    it.lines.forEach(function (l, n) {
      const y = top ? H * 0.05 + high * (n + 0.5) : H * 0.94 - high * (it.lines.length - n - 0.5);
      const wide = l.parts.reduce(function (w, p) { return w + g.measureText(p.text).width; }, 0);
      let x = (W - wide) / 2;
      g.fillStyle = 'rgba(0,0,0,.7)';
      g.fillRect(x - high * 0.3, y - high / 2, wide + high * 0.6, high);
      l.parts.forEach(function (p) { g.fillStyle = p.tint; g.fillText(p.text, x, y); x += g.measureText(p.text).width; });
    });
  }

  // All together

  function can(type) { try { return !!window.MediaSource && MediaSource.isTypeSupported(type); } catch (e) { return false; } }
  function soundWays(kind) {
    return (kind === 'aac' ? ['audio/mp4; codecs="mp4a.40.2"'] : kind === 'mpeg' ? ['audio/mp4; codecs="mp4a.6B"', 'audio/mp4; codecs="mp4a.69"', 'audio/mpeg'] : []).filter(can);
  }

  /** What the web engine says it can play, in few words. */
  function engine() {
    const ask = [['H.264', 'video/mp4; codecs="avc1.640028"'], ['HEVC', 'video/mp4; codecs="hvc1.1.6.L120.90"'], ['whole streams', 'video/mp2t; codecs="avc1.640028,mp4a.40.2"'], ['AAC', 'audio/mp4; codecs="mp4a.40.2"'], ['mp4a.6B', 'audio/mp4; codecs="mp4a.6B"'],
      ['mp4a.69', 'audio/mp4; codecs="mp4a.69"'], ['audio/mpeg', 'audio/mpeg'], ['AC-3', 'audio/mp4; codecs="ac-3"'], ['E-AC-3', 'audio/mp4; codecs="ec-3"']];
    return { yes: ask.filter(function (a) { return can(a[1]); }).map(function (a) { return a[0]; }), no: ask.filter(function (a) { return !can(a[1]); }).map(function (a) { return a[0]; }) };
  }

  /**
   * Plays a channel in `video` and draws its subtitles on `canvas`. What happens is in `state`, which the caller
   * reads when it likes. `choose(n)`: the nth of `state.subtitles`, or -1. `stop()` ends the connection.
   */
  function watch(link, video, canvas) {
    const begun = performance.now();
    const state = { status: '', problem: '', tracks: [], subtitles: [], chosen: -1, bytes: 0, lost: 0, work: 0, ways: [], sound: null, shape: null, first: 0, stalls: 0, keys: 0, kind: '', shown: null, drawn: 0, ended: false };
    let stopped = false, source = null, picture = null, sound = null, buffers = null, zero = null, going = null, tried = [], wayAt = 0, readers = [], on = null, drop = null, moved = 0, lastTime = 0;
    const time = function () { return (performance.now() - begun) / 1000; };

    const reader = Reader({
      tracks: function (all) {
        state.tracks = all;
        state.subtitles = all.filter(function (t) { return t.kind === 'dvb' || t.kind === 'teletext'; });
        readers = state.subtitles.map(function (t) { return { track: t, packets: 0, cues: [], by: t.kind === 'dvb' ? Dvb(t) : Teletext(t) }; });
        if (state.chosen < 0 && readers.length) state.chosen = 0;
        on = { video: all.filter(function (t) { return /^(h264|hevc|mpeg2)$/.test(t.kind); })[0], audio: all.filter(function (t) { return /^(mpeg|aac)$/.test(t.kind); })[0] };
        tried = on.audio ? soundWays(on.audio.kind).concat('') : [''];
        wayAt = 0;
        state.kind = on.video ? on.video.kind : '';
        set();
      },
      packet: function (track, p) {
        if (on && track === on.video) {
          if (zero === null && p.dts >= 0) zero = p.dts;
          if (track.kind === 'h264' && source && source.readyState === 'open') give('video', picture.take(p, zero));
        } else if (on && track === on.audio) {
          if (zero !== null && sound && buffers && buffers.video) give('audio', sound.take(p, zero));
        } else {
          const r = readers.filter(function (r) { return r.track === track; })[0];
          if (!r) return;
          r.packets++;
          const made = r.by.take(p);
          // All of them are kept, so that another one is there at once when it is chosen.
          if (made.length) r.cues = r.cues.concat(made.map(function (c) { c.came = time(); return c; })).slice(-50);
        }
      }
    });

    /** Begins the web engine's player, with the next way of handing over the sound. */
    function set() {
      zero = null;
      buffers = null;
      picture = Picture();
      const way = tried[wayAt];
      sound = way && on.audio ? Sound(on.audio.kind, way) : null;
      state.way = way;
      moved = time();
      lastTime = 0;
      going = null;
      if (!window.MediaSource) { state.problem = 'The web engine has no Media Source Extensions'; return; }
      source = new MediaSource();
      video.src = URL.createObjectURL(source);
    }

    /** What has gone wrong with this way of the sound. The connection stays. */
    function next(why) {
      if (state.over) return;
      state.ways.push((tried[wayAt] || 'without sound') + ': ' + why);
      if (wayAt < tried.length - 1) { wayAt++; set(); } else { state.over = true; buffers = source = null; state.problem = state.problem || why; }
    }

    function give(what, all) {
      if (!all.length) return;
      if (what === 'video' && !buffers) {
        if (!picture.type) return;
        state.shape = picture.shape;
        state.codec = picture.type;
        try {
          const made = { video: { b: source.addSourceBuffer(picture.type), q: [] } };
          if (sound) {
            made.audio = { b: source.addSourceBuffer(state.way), q: [] };
            if (state.way === 'audio/mpeg') try { made.audio.b.mode = 'sequence'; } catch (e) { /* It is that already. */ }
          }
          buffers = made;
        } catch (e) { const g = source; next('refused, ' + e.name); if (g === source) source = null; return; }
        ['video', 'audio'].forEach(function (k) { if (buffers[k]) { const mine = buffers[k]; mine.b.addEventListener('updateend', function () { mine.busy = 0; pump(mine); }); } });
      }
      const to = buffers[what];
      if (!to) return;
      if (what === 'audio') {
        state.sound = sound.info;
        if (state.way === 'audio/mpeg' && !to.placed && sound.start !== undefined) { to.placed = true; try { to.b.timestampOffset = sound.start; } catch (e) { /* Only from where it begins. */ } }
      }
      state.keys = picture.keys;
      to.q.push.apply(to.q, all);
      pump(to);
    }

    function pump(to) {
      if (!buffers || to !== buffers.video && to !== buffers.audio || to.busy || to.b.updating || !to.q.length || video.error) return;
      try {
        const have = to.b.buffered;
        if (have.length && video.currentTime - have.start(0) > 40) { to.busy = 1; to.b.remove(0, video.currentTime - 20); return; }
        const all = join(to.q);
        to.q = [];
        to.busy = 1;
        to.b.appendBuffer(all);
      } catch (e) { to.busy = 0; if (e.name !== 'QuotaExceededError') next('stopped taking, ' + e.name); }
    }

    function ahead() {
      const b = video.buffered;
      for (let i = 0; i < b.length; i++) if (video.currentTime >= b.start(i) - 0.3 && video.currentTime < b.end(i)) return b.end(i) - video.currentTime;
      return 0;
    }

    function tick() {
      if (stopped) return;
      const t = time();
      state.bytes = reader.bytes;
      state.lost = reader.lost;
      const b = video.buffered;
      if (video.error) { const e = video.error; next('failed, ' + e.code + ' ' + String(e.message || '').slice(0, 90)); } else if (b.length && source) {
        if (!going && b.end(b.length - 1) - b.start(0) > 2) {
          going = t;
          video.currentTime = b.start(0);
          const done = video.play();
          if (done && done.catch) done.catch(function (e) { state.refused = e.name; });
        }
        if (video.currentTime > lastTime + 0.05) {
          if (!state.first && video.currentTime > b.start(0) + 0.1) state.first = t;
          lastTime = video.currentTime;
          moved = t;
        } else if (going) {
          // Over a gap, or to the next way if nothing ever moved.
          if (t - moved > 2 && b.length > 1) for (let i = 0; i < b.length; i++) if (b.start(i) > video.currentTime) { video.currentTime = b.start(i) + 0.05; state.stalls++; moved = t; break; }
          if (t - moved > 9 && ahead() > 1.5) next('the picture stands still');
        }
      } else if (!b.length && state.kind === 'h264' && t - moved > 12 && state.bytes > 2000000) next('nothing could be read');
      // The subtitles belong to what is seen now. Without a picture they are shown as they come.
      const clock = zero !== null && going && !video.error && b.length ? zero + video.currentTime * 90000 : null;
      let now = state.shown;
      const cues = (readers[state.chosen] || { cues: [] }).cues;
      // While the picture is still on its way, they wait for it.
      while ((clock !== null || !source) && cues.length && (clock === null ? true : after(cues[0].pts, clock) <= 0)) { now = cues.shift(); state.drawn++; }
      // Of the others, what was passed by.
      if (clock !== null) readers.forEach(function (r) { while (r.cues.length > 1 && after(r.cues[1].pts, clock) <= 0) r.cues.shift(); });
      if (now && (clock === null ? t - now.came > 8 : after(clock, now.pts) > (now.until - now.pts))) now = null;
      if (now !== state.shown) { state.shown = now; draw(canvas, now); }
      const q = video.getVideoPlaybackQuality && video.getVideoPlaybackQuality();
      state.frames = q ? [q.totalVideoFrames, q.droppedVideoFrames] : null;
      state.heard = video.webkitAudioDecodedByteCount;
      state.zero = zero;
      state.ahead = ahead();
      state.at = going ? video.currentTime : 0;
      state.readers = readers.map(function (r) { return [r.packets, r.by.sets]; });
    }

    const timer = setInterval(tick, 100);
    state.status = 'connecting';
    const control = window.AbortController ? new AbortController() : null;
    fetch(link, control ? { signal: control.signal, cache: 'no-store' } : {}).then(function (r) {
      state.status = 'answer ' + r.status + ', ' + (r.headers.get('Content-Type') || 'no type');
      if (!r.ok || !r.body) { state.problem = r.ok ? 'The web engine can’t read while it comes' : 'The provider refused it'; return; }
      const from = r.body.getReader();
      drop = function () { from.cancel().catch(function () {}); };
      let looked = false;
      return (function more() {
        return from.read().then(function (x) {
          if (stopped) return;
          if (x.done) { state.ended = true; state.problem = state.problem || 'The provider ended the stream'; return; }
          if (!looked) { looked = true; state.answered = time(); if (x.value[0] === 35 && x.value[1] === 69) { state.problem = 'This channel comes as HLS, which the trial can’t read'; drop(); return; } }
          const t = performance.now();
          reader.push(x.value);
          state.work += performance.now() - t;
          return more();
        });
      })();
    }).catch(function (e) { if (!stopped) state.problem = state.problem || 'Reading failed, ' + e.name; });

    return {
      state: state,
      time: time,
      choose: function (n) { state.chosen = n; state.shown = null; draw(canvas, null); },
      stop: function () {
        stopped = true;
        clearInterval(timer);
        if (control) control.abort();
        if (drop) drop();
        try { video.pause(); video.removeAttribute('src'); video.load(); } catch (e) { /* It is gone anyway. */ }
        draw(canvas, null);
      }
    };
  }

  window.Stream = { Reader: Reader, Picture: Picture, Sound: Sound, Dvb: Dvb, Teletext: Teletext, draw: draw, watch: watch, engine: engine };
})();
