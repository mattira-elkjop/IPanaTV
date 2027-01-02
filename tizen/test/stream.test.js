/*
 * Tests of stream.js, which reads a channel by itself, with the made-up channel of live.py.
 *
 *   node tizen/test/stream.test.js [--old=<chrome of Chromium 69>] [--shots=<folder>] [part of a test's name]
 */
'use strict';
const fs = require('fs');
const http = require('http');
const path = require('path');
const { modern, old } = require('./browsers');
const option = (name) => (process.argv.find((a) => a.startsWith('--' + name + '=')) || '').slice(name.length + 3);
const wanted = process.argv.slice(2).filter((a) => !a.startsWith('--')).join(' ');
const live = fs.readFileSync(path.join(__dirname, 'live.ts'));
const tests = [];
const test = (name, body, plays) => tests.push([name, body, plays]);
let open = 0;

// The channel in 14 seconds or faster, in pieces that end anywhere.
const server = http.createServer((q, a) => {
  if (q.url === '/') { a.writeHead(200, { 'Content-Type': 'text/html' }); return a.end('<!DOCTYPE html><meta charset="utf-8"><body style="margin:0;background:#345"><script>' + fs.readFileSync(path.join(__dirname, '../app/stream.js')) + '</script>'); }
  if (q.url === '/gone') { a.writeHead(403); return a.end(); }
  if (q.url === '/hls') { a.writeHead(200, {}); return a.end('#EXTM3U\n#EXTINF:6,\na.ts'); }
  open++;
  a.writeHead(200, { 'Content-Type': 'video/mp2t', 'Cache-Control': 'no-store' });
  // Bad sound in the first half tells whether the picture goes on.
  let at = 1000;
  const timer = setInterval(() => { a.write(live.subarray(at, at += 7001)); if (at >= live.length && !/stay/.test(q.url)) a.end(); }, 40);
  a.on('close', () => { clearInterval(timer); open--; });
});

const tools = () => {
  window.ok = (yes, what) => { if (!yes) throw new Error(what || 'not so'); };
  window.same = (is, want, what) => { const [a, b] = [JSON.stringify(is), JSON.stringify(want)]; if (a !== b) throw new Error((what ? what + ': ' : '') + a + ' instead of ' + b); };
  window.sleep = (ms) => new Promise((done) => setTimeout(done, ms));
  window.until = async (what, s, why) => { for (const end = Date.now() + s * 1000; !what();) { if (Date.now() > end) throw new Error('waited in vain' + (why ? ': ' + why() : '')); await sleep(50); } };
  window.all = async () => new Uint8Array(await (await fetch('/live')).arrayBuffer());
  window.begin = (link) => {
    const video = document.createElement('video'), canvas = document.createElement('canvas');
    video.style.cssText = canvas.style.cssText = 'position:absolute;left:0;top:0;width:1280px;height:720px';
    canvas.width = 1280; canvas.height = 720;
    video.muted = true;
    document.body.append(video, canvas);
    window.it = Stream.watch(link, video, canvas);
    window.video = video;
    window.pixel = (x, y) => [].slice.call(canvas.getContext('2d').getImageData(x, y, 1, 1).data);
    window.told = () => JSON.stringify([it.state.problem, it.state.ways, it.state.status, video.currentTime, it.state.frames]);
  };
};

test('the tracks of a channel are told, with their languages', async () => {
  const d = await all();
  let tracks;
  const r = Stream.Reader({ tracks: (t) => { tracks = t; }, packet: () => {} });
  for (let i = 0; i < d.length; i += 777) r.push(d.subarray(i, i + 777));
  same(tracks.map((t) => [t.kind, t.language]), [['h264', ''], ['mpeg', 'swe'], ['dvb', 'fin'], ['teletext', 'swe']]);
  same(tracks[3].page, 0x199);
  same(r.lost, 0);
});

test('both kinds of subtitles are read, whatever size the pieces have', async () => {
  const d = await all();
  for (const size of [1, 188, 5000, d.length]) {
    const made = { dvb: [], teletext: [] }, by = {};
    let zero = null;
    const r = Stream.Reader({
      tracks: (t) => t.forEach((x) => { if (x.kind === 'dvb') by.dvb = Stream.Dvb(x); if (x.kind === 'teletext') by.teletext = Stream.Teletext(x); }),
      packet: (t, p) => { if (t.kind === 'h264' && zero === null) zero = p.dts; if (by[t.kind]) made[t.kind].push(...by[t.kind].take(p)); }
    });
    const part = size === 1 ? d.subarray(0, 200000) : d;
    for (let i = 0; i < part.length; i += size) r.push(part.subarray(i, i + size));
    if (size === 1) { ok(made.teletext.length > 1); continue; }
    same(made.dvb.map((s) => [Math.round((s.pts - zero) / 90000), s.images.length]), [[3, 1], [6, 0], [8, 1], [11, 0]]);
    const i = made.dvb[0].images[0], at = (x, y) => [].slice.call(i.rgba, (y * i.width + x) * 4, (y * i.width + x) * 4 + 4);
    same([i.x, i.y, i.height, made.dvb[0].screen], [260, 500, 40, { width: 720, height: 576 }]);
    ok(at(10, 5)[0] > 240 && at(10, 5)[2] > 240, 'white: ' + at(10, 5));
    ok(at(100, 20)[0] > 200 && at(100, 20)[1] < 40, 'red: ' + at(100, 20));
    ok(at(190, 39)[0] < 20 && at(190, 39)[3] === 255, 'black: ' + at(190, 39));
    same(made.teletext.map((s) => s.lines.map((l) => l.parts.map((p) => p.text.trim() + p.tint).join()).join(' / ')),
      ['', 'Välkommen till kvällens#ffffff / nyheter från Åre#ffff55', '', 'Vädret: sol och snö#55ffff', '']);
  }
});

test('a damaged stream throws nothing', async () => {
  const d = await all();
  let seed = 7;
  const any = () => (seed = (seed * 16807) % 2147483647);
  for (let round = 0; round < 12; round++) {
    const bad = d.slice();
    for (let n = 0; n < 3000; n++) bad[any() % bad.length] = any() & 255;
    const by = {}, picture = Stream.Picture(), sound = Stream.Sound('mpeg', 'audio/mp4; codecs="mp4a.6B"');
    const r = Stream.Reader({
      tracks: (t) => t.forEach((x) => { by[x.kind] = x.kind === 'dvb' ? Stream.Dvb(x) : x.kind === 'teletext' ? Stream.Teletext(x) : null; }),
      packet: (t, p) => { if (by[t.kind]) by[t.kind].take(p); else if (t.kind === 'h264') picture.take(p, 0); else if (t.kind === 'mpeg') sound.take(p, 0); }
    });
    for (let i = 0; i < bad.length; i += 9000) r.push(bad.subarray(i, i + 9000));
    ok(r.lost > 0);
  }
});

test('the channel plays with its subtitles at the right moment', async () => {
  begin('/live?stay');
  await until(() => it.state.first, 12, told);
  same([it.state.shape.width, it.state.shape.height, it.state.shape.interlaced], [480, 272, true]);
  await until(() => it.state.shown && it.state.shown.images && it.state.shown.images.length, 12, told);
  // In the file the subtitle stands at 4.48 seconds, and the picture tells its own time.
  const shown = it.state.zero / 90000 + video.currentTime;
  ok(shown > 4.4 && shown < 4.9, 'shown at ' + shown);
  if (window.stopHere) { video.pause(); return; }
  await sleep(200);
  ok(pixel(640, 650)[0] > 200 && pixel(640, 650)[1] < 40, 'the picture is not there: ' + pixel(640, 650));
  await until(() => it.state.shown && !it.state.shown.images.length, 6, told);
  same(pixel(640, 650)[3], 0);
  it.choose(1);
  await until(() => it.state.shown && it.state.shown.lines && it.state.shown.lines.length, 9, told);
  ok(/sol och snö/.test(JSON.stringify(it.state.shown.lines)));
  ok(it.state.frames[0] > 100 && it.state.keys > 5, told());
  ok(it.state.heard > 1000, 'no sound: ' + it.state.heard + ' ' + told());
  same(it.state.problem, '');
  it.stop();
}, true);

test('without a picture that the engine can play, the subtitles are shown all the same', async () => {
  const can = MediaSource.isTypeSupported;
  MediaSource.prototype.addSourceBuffer = () => { throw new DOMException('no', 'NotSupportedError'); };
  begin('/live?stay');
  await until(() => it.state.shown && it.state.shown.images && it.state.shown.images.length, 12, told);
  ok(it.state.ways.length && /NotSupported/.test(it.state.ways[0]), told());
  it.stop();
});

test('what the provider refuses or sends otherwise is told', async () => {
  begin('/gone');
  await until(() => it.state.problem, 5, told);
  same([it.state.problem, it.state.status.slice(0, 10)], ['The provider refused it', 'answer 403']);
  it.stop();
  begin('/hls');
  await until(() => it.state.problem, 5, told);
  ok(/HLS/.test(it.state.problem));
  it.stop();
});

(async () => {
  await new Promise((done) => server.listen(0, '127.0.0.1', done));
  const base = 'http://127.0.0.1:' + server.address().port + '/';
  const browser = option('old') ? await old(option('old')) : await modern();
  console.log(browser.name);
  const results = await Promise.all(tests.filter((t) => t[0].includes(wanted)).map(async ([name, body, plays]) => {
    const page = await browser.page();
    try {
      await page.go(base);
      await page.run('(' + tools + ')();0');
      if (plays && !await page.run('!!window.MediaSource && MediaSource.isTypeSupported(\'video/mp4; codecs="avc1.640028"\') && MediaSource.isTypeSupported("audio/mpeg")')) { console.log('left out, this browser can\'t play it: ' + name); return 0; }
      await page.run('(' + body + ')().then(function () { return 0; })');
      await new Promise((done) => setTimeout(done, 300));
      console.log('ok    ' + name);
      return 0;
    } catch (e) {
      console.log('WRONG ' + name + '\n      ' + String(e.message).split('\n').slice(0, 6).join('\n      '));
      return 1;
    } finally { if (option('shots')) await page.shot(path.join(option('shots'), 'stream-' + name.replace(/\W+/g, '-') + '.png')); await page.close(); }
  }));
  await browser.end();
  const wrong = results.reduce((a, b) => a + b, 0) + (open ? 1 : 0);
  if (open) console.log('WRONG ' + open + ' connections were left open');
  console.log(wrong ? wrong + ' wrong' : 'All is well');
  process.exit(wrong ? 1 : 0);
})().catch((e) => { console.error(e); process.exit(1); });
