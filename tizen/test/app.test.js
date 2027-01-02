/* Tries the whole app for Samsung TVs with a pretend TV and a pretend provider, whose channels are made up:
 *   tizen/build.sh && node tizen/test/app.test.js [--old=<chrome of Chromium 69>] [--shots=<folder>] [part of the names of tests, or a pattern]
 * `app`, `quick` or `updates` instead of a name runs that part, so that all can run at the same time. */
'use strict';
const fs = require('fs');
const http = require('http');
const path = require('path');
const crypto = require('crypto');
const { modern, old } = require('./browsers');
const { pack, read } = require('../pack');
const option = (name) => (process.argv.find((a) => a.startsWith('--' + name + '=')) || '').slice(name.length + 3);
const wanted = process.argv.slice(2).find((a) => !a.startsWith('--')) || '';
const app = path.resolve(__dirname, '../out/app');

// The provider

const seen = [];
let moved = false, asking = false, wiki = 0; // how often a public database was asked
let cores = 0; // how often a worker has fetched the core
const apis = []; // what the provider's own lists were asked
let down = false, channels = 40;
let drag = 0; // so many milliseconds a public database takes
let shut = false; // whether the database of the TV refuses everything
const logo = '<svg xmlns="http://www.w3.org/2000/svg" width="120" height="70"><rect width="120" height="70" rx="12" fill="#4aa3df"/></svg>';
function time(t) { return new Date(t).toISOString().replace(/[-:T]/g, '').slice(0, 14) + ' +0000'; }
function playlist(port) {
  const all = ['#EXTM3U url-tvg="http://127.0.0.1:' + port + '/guide.xml"'];
  const add = (group, name, id, end) => all.push('#EXTINF:-1 tvg-id="' + id + '" tvg-logo="http://127.0.0.1:' + port + '/logo.svg" group-title="' + group + '",' + name, 'http://127.0.0.1:' + port + end);
  for (let n = 1; n <= channels; n++) add(n % 2 ? 'News' : 'Sport', 'Channel ' + n, 'c' + n, '/live/u/p/' + n + '.ts');
  for (let n = 1; n <= 30; n++) add('Films', 'Film ' + n + ' (20' + (10 + n % 10) + ')', '', '/movie/u/p/' + (100 + n) + '.mkv');
  // Without covers of their own.
  for (let n = 1; n <= 3; n++) all.push('#EXTINF:-1 group-title="Lone",Lone ' + n + ' (201' + n + ')', 'http://127.0.0.1:' + port + '/movie/u/p/' + (300 + n) + '.mkv');
  for (let n = 1; n <= 12; n++) add('Series', 'The Harbour S0' + (1 + (n > 6)) + ' E0' + (n > 6 ? n - 6 : n), '', '/series/u/p/' + (200 + n) + '.mkv');
  // The name of their series is only in the provider's own lists.
  for (let n = 1; n <= 2; n++) add('Series', 'EP0' + n + ' - Part ' + n, '', '/series/u/p/' + (220 + n) + '.mkv');
  if (late) add('Fresh', 'Fresh film (2026)', '', '/movie/u/p/400.mkv');
  return all.join('\n');
}
// What the provider's own lists tell.
function lists(action) {
  if (action === 'get_series_categories') return [{ category_id: '1', category_name: 'Series' }];
  if (action === 'get_series') return [{ name: 'The Harbour', series_id: 6, category_id: '1' }, { name: 'The Lighthouse', series_id: 7, category_id: '1' }];
  if (action === 'get_series_info') return { info: { name: 'The Lighthouse' }, episodes: { 1: [221, 222].map((id, n) => ({ id: String(id), episode_num: n + 1, season: 1, title: 'Part ' + (n + 1) })) } };
  return [];
}
function guide() {
  const hour = Math.floor(Date.now() / 3600000) * 3600000;
  let all = '<tv>';
  for (let c = 1; c <= 40; c++) for (let h = -1; h < 5; h++) all += '<programme channel="c' + c + '" start="' + time(hour + h * 3600000) + '" stop="' + time(hour + (h + 1) * 3600000) + '"><title>Programme ' + (h + 1) + '</title><desc>What it is about.</desc></programme>';
  return all + '</tv>';
}
const types = { html: 'text/html', js: 'text/javascript', css: 'text/css', wasm: 'application/wasm', json: 'application/json', png: 'image/png' };
const asks = [];
let cloud = null;
const server = http.createServer((q, a) => {
  const url = q.url.split('?')[0], port = server.address().port;
  const give = (type, body) => { a.writeHead(200, { 'Content-Type': type, 'Access-Control-Allow-Origin': '*', 'Cache-Control': 'no-store' }); a.end(body); };
  if (url === '/player_api.php') {
    const action = (/action=(\w+)/.exec(q.url) || [])[1] || '';
    apis.push(action);
    // The first time it is slow, so that something plays before it ends.
    if (action === 'get_series_info' && apis.filter((a) => a === action).length === 1) return setTimeout(() => give(types.json, JSON.stringify(lists(action))), 20000);
    return give(types.json, JSON.stringify(lists(action)));
  }
  if (/^\/(playlist|guide|logo|live|movie|series)/.test(url)) {
    seen.push(url);
    if (down && !url.startsWith('/logo')) return q.socket.destroy();
    if (url === '/playlist/u/p/m3u_plus') return setTimeout(() => { given++; give('text/plain', playlist(port)); }, late);
    if (url === '/guide.xml') return give('text/xml', guide());
    if (url === '/logo.svg') return give('image/svg+xml', logo);
    a.writeHead(404); return a.end();
  }
  if (url === '/$WEBAPIS/webapis/webapis.js') return give(types.js, fs.readFileSync(path.join(__dirname, 'tv.js')));
  if (url.startsWith('/wiki/')) {
    const film = +(decodeURIComponent(q.url).match(/Lone[ +](\d)/) || [])[1];
    // The first is asked for its text too, because it is the chosen one.
    if (film > 1 || !asking) wiki++;
    // The second has none, and the address of the third is gone at first.
    const found = JSON.stringify({ query: { pages: film === 2 ? [] : [{ index: 1, title: 'Lone ' + film, description: '201' + film + ' film', thumbnail: { source: base + (film === 3 && !moved ? 'gone' : 'logo') + '.svg?' + film }, extract: 'About it.' }] } });
    return void setTimeout(() => give(types.json, found), drag);
  }
  // A made-up Google: the code is allowed once it was asked for twice. `cloud` is the shared file, if there is one.
  if (url.startsWith('/google/')) {
    let body = '';
    q.on('data', (d) => body += d);
    return q.on('end', () => {
      asks.push(q.method + ' ' + url.slice(7));
      if (url.endsWith('/device/code')) return give(types.json, JSON.stringify({ device_code: 'd', user_code: 'ABCD-EFGH', verification_url: 'https://www.google.com/device', expires_in: 600, interval: 1 }));
      if (url.endsWith('/token') && /device_code=d/.test(body)) return give(types.json, asks.filter((u) => u.endsWith('/token')).length < 2 ? '{"error":"authorization_pending"}' : '{"refresh_token":"lasting"}');
      if (url.endsWith('/token')) return give(types.json, '{"access_token":"for-now"}');
      if (q.method === 'GET' && /alt=media/.test(q.url)) return give('application/octet-stream', cloud);
      if (q.method === 'GET') return give(types.json, JSON.stringify({ files: cloud ? [{ id: 'one' }] : [] }));
      give(types.json, '{}');
    });
  }
  if (url === '/latest.json') { if (newest) return give(types.json, JSON.stringify(newest)); a.writeHead(404); return a.end(); }
  if (url === '/update.bin') {
    got++;
    if (cut) { a.writeHead(200, { 'Content-Length': update.length }); a.write(update.subarray(0, cut)); return setTimeout(() => q.socket.destroy(), 100); }
    if (!slow) return give('application/octet-stream', update);
    a.writeHead(200, { 'Content-Length': update.length });
    let at = 0;
    const timer = setInterval(() => { a.write(update.subarray(at, at += 20000)); }, 100);
    slow = { gone: false };
    return a.on('close', () => { clearInterval(timer); slow.gone = true; });
  }
  if (url === '/core.js') cores++;
  const file = path.join(app, url === '/' ? 'index.html' : path.normalize(url));
  if (!file.startsWith(app) || !fs.existsSync(file)) { a.writeHead(404); return a.end(); }
  give(types[file.split('.').pop()] || 'text/plain', served(path.basename(file), fs.readFileSync(file)));
});

// Newer versions, signed with a key made for these tests

const pair = () => crypto.generateKeyPairSync('rsa', { modulusLength: 2048 });
const { publicKey, privateKey } = pair();
// How long the provider takes for the playlist, and how often it was fetched.
let late = 0, given = 0;
let installed = '', newest = null, update = null, slow = false, cut = 0, got = 0, patience = 60;
// The same app with another number, and with what `change` does to its files.
function make(version, change, key, needs) {
  const it = read(app);
  const files = {};
  for (const name of Object.keys(it.files)) files[name] = served(name, it.files[name]);
  if (change) change(files);
  return pack(version, it.run, files, key || privateKey, needs);
}
const swap = (name, from, to) => (files) => {
  const s = files[name].toString();
  if (!s.includes(from)) throw new Error('"' + from + '" is not in ' + name);
  files[name] = Buffer.from(s.replace(from, to));
};
function offer(version, bytes, more) {
  update = bytes;
  newest = { version, link: base + 'IPanaTV.wgt', update: Object.assign({ link: base + 'update.bin', sha256: crypto.createHash('sha256').update(bytes).digest('hex'), size: bytes.length, needs: 1 }, more) };
}
function swapped(s, from, to) {
  if (!s.includes(from)) throw new Error('"' + from + '" is not there');
  return s.replace(from, to);
}
// The app as the tests need it: it looks for updates here, and when it is told to.
function served(name, bytes) {
  if (!/^(index.html|starter.js|app.js|core.js)$/.test(name)) return bytes;
  let s = bytes.toString();
  if (name === 'index.html' && installed) s = s.replace(/data-version=".*?"/, 'data-version="' + installed + '"');
  if (name === 'starter.js') s = s.replace(/KEY = '.*?'/, "KEY = '" + publicKey.export({ format: 'der', type: 'spki' }).toString('base64') + "'").replace('waited >= 60', 'waited >= ' + patience);
  if (name === 'core.js' && shut) s = swapped(s, 't.oncomplete = then;', 't.abort();');
  // The public databases are made up too.
  if (name === 'core.js') s = s.replace('x.open(how, url, !waits);', 'x.open(how, url.replace("https://en.wikipedia.org", "' + base + 'wiki").replace(/^https:..(oauth2|www).googleapis.com/, "' + base + 'google"), !waits);');
  if (name === 'app.js') s = s.replace('https://raw.githubusercontent.com/mattira-elkjop/IPanaTV/main/tizen/latest.json', '/latest.json').replace('var due = 0', 'window.look = function () { due = 0; lookForUpdate(); }; var due = 0').replace('    lookForUpdate();\n    // Told once.', '').replace('}, 15000);\n', '}, 1000);\n');
  return Buffer.from(s);
}

// What a user does

const sleep = (ms) => new Promise((done) => setTimeout(done, ms));
const OK = 13, BACK = 10009, UP = 38, DOWN = 40, LEFT = 37, RIGHT = 39;
// The channel keys turn pages and stop at the ends of a list, where up and down go round.
const TOP = 427, END = 428;
let page, base;
const tests = [];
let half = 'app';
const test = (name, body) => tests.push([name, body, half]);
const text = () => page.run('document.body?document.body.innerText:""');
async function see(what, seconds) {
  const end = Date.now() + (seconds || 15) * 1000;
  for (;;) {
    const t = await text();
    if (what instanceof RegExp ? what.test(t) : t.includes(what)) return t;
    if (Date.now() > end) throw new Error('"' + what + '" is not on the screen, but:\n' + t.slice(0, 900));
    await sleep(100);
  }
}
async function until(what, seconds) {
  const end = Date.now() + (seconds || 15) * 1000;
  while (!await page.run(what)) { if (Date.now() > end) throw new Error('not so: ' + what); await sleep(100); }
}
async function key(code, hold) {
  await page.run('(function(){function k(t){var e=new Event(t,{bubbles:true,cancelable:true});e.keyCode=' + code + ';(document.activeElement||document.body).dispatchEvent(e)}k("keydown");setTimeout(function(){k("keyup")},' + (hold || 0) + ')})();0');
  await sleep((hold || 0) + 120);
}
// Up to the first line of a list. Once more would lead to the field above it.
async function top(name) { for (let n = 0; n < 12 && !(await chosen()).includes(name); n++) await key(UP); await on(name); }
async function keys(...all) { for (const k of all) await key(k); }
// In the guide that is the channel and the programme.
const chosen = () => page.run('(function(){var e=document.querySelector(".row.on.focus,.cell.on.focus"),c=e&&e.classList.contains("cell")&&document.querySelector("#guide .channel.on");return e?((c?c.innerText+" ":"")+e.innerText).replace(/\\s+/g," ").trim():""})()');
async function on(what) {
  const end = Date.now() + 10000;
  while (!(await chosen()).includes(what)) { if (Date.now() > end) throw new Error('chosen is "' + await chosen() + '" and not "' + what + '"\n' + (await text()).slice(0, 600)); await sleep(100); }
}
async function shot(name) { if (option('shots')) { await sleep(500); await page.shot(path.join(option('shots'), name + '.png')); } }
async function open() { await page.go(base); }
// Away from the app, to a page of the same place.
const away = () => page.go(base + 'licences.txt');
// Into the only field of what lies over the page.
async function typeOver(words) { await page.run('(function(){var i=document.querySelectorAll("input");i[i.length-1].value=' + JSON.stringify(words) + '})();0'); }
async function type(n, words) { await page.run('(function(){var i=document.querySelectorAll(".form input")[' + n + '];i.value=' + JSON.stringify(words) + '})();0'); }

// Two of the same name take each other's place without a word, and then something else goes wrong.
for (const name of fs.readdirSync(app).filter((n) => n.endsWith('.js'))) {
  let names = [];
  const twice = [];
  for (const line of fs.readFileSync(path.join(app, name), 'utf8').split('\n')) {
    const f = /^  function (\w+)/.exec(line), v = /^  (?:var|let|const) (.*)/.exec(line);
    if (/^}/.test(line)) names = [];
    const add = (n) => (names.includes(n) ? twice : names).push(n);
    if (f) add(f[1]);
    // Without what is inside of brackets and strings, where commas mean something else.
    if (v) {
      let s = v[1].replace(/\/\/.*/, '').replace(/'(\\.|[^'\\])*'/g, '0');
      for (let was = ''; was !== s;) { was = s; s = s.replace(/\([^()]*\)|\[[^[\]]*\]|\{[^{}]*\}/g, '0'); }
      s.split(/[({[]/)[0].split(',').forEach((d) => { const n = /^\s*(\w+)\s*(=|;|$)/.exec(d); if (n) add(n[1]); });
    }
  }
  if (twice.length) throw new Error(name + ' has two of: ' + twice);
}

test('begins with a page for the playlist, and opens it', async () => {
  await open();
  await see('Your playlist', 30);
  await shot('login');
  await type(0, base + 'nothing.m3u');
  await keys(DOWN, DOWN, DOWN, DOWN, OK);
  await see('refused the link (404)');
  await shot('login-wrong');
  await type(0, base + 'playlist/u/p/m3u_plus');
  await page.run('0');
  await keys(DOWN, DOWN, OK);
  await see('Channel 1', 20);
  await on('Channel 1');
  await see('Programme 1', 20);
  // The page has loaded it as a script, then as a worker, and that one a third time to read the guide.
  if (cores < 3) throw new Error('the guide was read by the worker that answers the lists');
  await shot('live');
});

const small = 'Player.isOpen && Player.small';
test('the guide goes along the time, and a channel plays beside it', async () => {
  await see('Today');
  await keys(DOWN, DOWN);
  await until('document.querySelectorAll("#guide .channel")[2].className.indexOf("on") > 0');
  await on('Programme 1');
  await key(OK);
  await until(small);
  await until('played.length && /live\\/u\\/p\\/3.ts$/.test(played[played.length-1])');
  await sleep(700);
  await shot('guide-small');
  // Once more gives it the whole screen, without another connection.
  await key(OK);
  await until('Player.isOpen && !Player.small');
  await key(BACK);
  if (await page.run('Player.isOpen && !Player.small')) await key(BACK);
  await until(small);
  if (await page.run('played.length') !== 1) throw new Error('it was opened again');
  // To what comes later, which plays nothing but can be reminded of.
  await key(RIGHT);
  await on('Programme 2');
  await see('What it is about');
  await keys(RIGHT, RIGHT, RIGHT);
  await on('Programme 5');
  await shot('guide-later');
  await key(OK);
  await see('Remind me when it starts');
  if (/\nRecord/.test(await text())) throw new Error('it offers to record');
  await keys(OK);
  await sleep(500);
  // Back leads to what plays, then back again, then to now, and out of the guide.
  await key(BACK);
  await until('!Player.small');
  await sleep(300);
  await key(BACK);
  if (await page.run('!Player.small')) await key(BACK);
  await until(small);
  await on('Programme 1');
  await key(413);
  await until('!Player.isOpen');
  await on('Programme 1');
});

test('a number leads to its channel, and over the picture to the next one', async () => {
  await keys(49, 50);
  await see('12   Channel 12');
  await sleep(2000);
  await until('document.querySelector("#guide .channel.on").innerText.indexOf("Channel 12") >= 0');
  await keys(OK, OK);
  await until('Player.isOpen && !Player.small');
  await key(51);
  await see('3   Channel 3');
  await key(OK);
  await until('/\\/3.ts$/.test(played[played.length-1])');
  await until('!Player.small');
  await key(OK, 800);
  const tile = () => page.run('(function(){var e=document.querySelector(".pv-button.pv-on .pv-button-name");return e&&e.offsetHeight?e.innerText:""})()');
  const line = () => page.run('(document.querySelector("#over .menu .on")||document.querySelector(".pv-entry.pv-on")||{}).innerText||""');
  await see('Sleep timer');
  await see('Favourite');
  await shot('menu-playing');
  // To a button, and its choices above it. Left and Back lead back to the buttons, and only then out of them.
  for (let n = 0; n < 8 && await tile() !== 'Sleep timer'; n++) await key(RIGHT);
  for (const way of [LEFT, BACK]) {
    await key(OK);
    await see('After 15 minutes');
    await key(way);
    await until('!document.querySelector(".pv-panel").offsetHeight');
    if (await tile() !== 'Sleep timer') throw new Error('another button is chosen');
  }
  // One press makes a favourite, and the button tells it.
  for (let n = 0; n < 8 && await tile() !== 'Favourite'; n++) await key(LEFT);
  for (const now of ['On', 'Off']) { await key(OK); await until('document.querySelector(".pv-button.pv-on .pv-button-state").innerText==="' + now + '"'); }
  // Everything else is in few lines behind the last one, which is also to the left of the first.
  for (let n = 0; n < 8 && await tile() !== 'More'; n++) await key(LEFT);
  await key(OK);
  await see('Stop playing');
  await shot('menu-more');
  for (let n = 0; n < 12 && !(await line()).includes('Go to'); n++) await key(DOWN);
  await key(RIGHT);
  await see('Movies');
  await key(LEFT);
  await see('Stop playing');
  if (!(await line()).includes('Go to')) throw new Error('another line is chosen');
  await key(BACK);
  await until('!document.querySelector("#over .menu")');
  if (await tile() !== 'More') throw new Error('the buttons are gone');
  await key(BACK);
  if (await tile()) throw new Error('the buttons are still there');
  // Left leads to the guide, and the channel goes on beside it.
  const before = await page.run('played.length');
  await key(LEFT);
  await until(small);
  await on('Channel 3');
  if (await page.run('played.length') !== before) throw new Error('it was opened again');
  await key(413);
  await until('!Player.isOpen');
});

test('holding OK opens the menu, and makes a favourite', async () => {
  await on('Channel 3');
  await key(OK, 800);
  await see('About this programme');
  if (/\nRecord|Volume/.test(await text())) throw new Error('the menu offers what this TV can\'t do');
  await shot('menu');
  await keys(OK);
  await sleep(500);
  await key(LEFT);
  await top('Favourites');
  await see('Channel 3');
  await keys(RIGHT);
  await on('Channel 3');
});

test('right opens what has an arrow in the menu, and left goes back', async () => {
  await key(OK, 800);
  await see('About this programme');
  const line = () => page.run('(function(){var e=document.querySelector("#over .menu .on");return e?e.innerText:""})()');
  for (let n = 0; n < 12 && !(await page.run('!!document.querySelector("#over .menu .on .more")')); n++) await key(DOWN);
  const into = await line();
  await key(RIGHT);
  await sleep(500);
  if (await page.run('!document.querySelector("#over .menu")') || /About this programme/.test(await text())) throw new Error('"' + into + '" did not open');
  await key(LEFT);
  await see('About this programme');
  if (await line() !== into) throw new Error('back at "' + await line() + '" and not "' + into + '"');
  await key(RIGHT);
  await sleep(500);
  await key(BACK);
  await see('About this programme');
  await key(UP);
  await key(BACK);
  await on('Channel 3');
});

half = 'both';
test('films have covers, and resume where they stopped', async () => {
  // The channel in the small picture ends where the channels are left.
  if (!(await page.run('Player.isOpen'))) await key(OK);
  await until(small);
  await keys(LEFT, LEFT);
  if (!(await page.run(small))) throw new Error('it ended before the channels were left');
  await key(DOWN);
  await see('Film 1');
  await until('!Player.isOpen');
  await sleep(500);
  await keys(OK);
  await see('Film 1');
  await sleep(400);
  await shot('movies');
  if (!(await chosen()).includes('Film')) await key(RIGHT);
  // Covers that quick keys pass by are not fetched. Those that stay on the screen are, soon after.
  const without = '[].filter.call(document.querySelectorAll("#list .picture img"), function (i) { return !i.src; }).length';
  const quick = await page.run('(function(){for(var i=0;i<3;i++){var e=new Event("keydown",{bubbles:true,cancelable:true});e.keyCode=40;document.body.dispatchEvent(e)}return ' + without + '})()');
  if (!quick) throw new Error('covers are fetched between quick keys');
  await until('document.querySelectorAll("#list .picture img").length > 5 && ' + without + ' === 0');
  await keys(UP, UP, UP);
  const film = await chosen();
  await key(OK);
  await until('Player.isOpen && webapis.avplay.getState()==="PLAYING"');
  await page.run('webapis.avplay.seekTo(300000);0');
  await sleep(7000);
  await key(BACK);
  if (await page.run('Player.isOpen')) await key(BACK);
  await until('!Player.isOpen');
  await sleep(500);
  if (film !== '') await on(film.split(' (')[0].split(' 20')[0]);
});

half = 'app';
test('up from the titles and the categories leads to a search that begins there', async () => {
  const box = () => page.run('(function(){var e=document.querySelector(".ask.focus,.tick.focus,input.focus");return e?e.innerText||e.id:""})()');
  const at = async (what) => { const end = Date.now() + 8000; while (!(await box()).includes(what)) { if (Date.now() > end) throw new Error('at "' + await box() + '" and not "' + what + '"'); await sleep(100); } };
  const write = (words) => page.run('(function(){var i=document.getElementById("search");i.value=' + JSON.stringify(words) + ';i.dispatchEvent(new Event("input"))})();0');
  // From the chosen film to the category of all films.
  for (let n = 0; n < 9 && !(await chosen()).includes('All movies'); n++) await key(LEFT);
  await keys(DOWN);
  await on('Films');
  await key(RIGHT);
  await on('Film');
  await key(RIGHT);
  const film = await chosen();
  // A key that is held stops at the first line.
  await page.run('(function(){var e=new Event("keydown",{bubbles:true,cancelable:true});e.keyCode=38;e.repeat=true;document.body.dispatchEvent(e)})();0');
  await on(film);
  await key(UP);
  await at('Search Films');
  await shot('search-field');
  await key(OK);
  await see('Search in Movies');
  await see('Only in Films');
  await at('search');
  await shot('search-empty');
  await write('film 30');
  await see('1 movie');
  await keys(DOWN);
  await at('Titles');
  await keys(DOWN);
  await on('Film 30');
  await shot('search-titles');
  // Everywhere, and the categories too.
  await write('s');
  await key(UP);
  await keys(RIGHT, OK);
  await see(/Films\s+30/);
  await keys(RIGHT, RIGHT);
  await at('Live TV and series too');
  await key(OK);
  await see('Sport');
  await keys(DOWN);
  await shot('search-all');
  await write('sport');
  await sleep(800);
  await on('Sport');
  await key(OK);
  await see('Live TV');
  await on('Channel 2');
  await key(BACK);
  await see('Search in Movies');
  await on('Sport');
  // Everything is as it was.
  await key(BACK);
  await at('Search Films');
  await key(DOWN);
  await on(film);
  // And from the categories.
  await key(LEFT);
  await on('Film');
  await key(LEFT);
  await on('Films');
  await keys(TOP, UP);
  await at('Search categories');
  await key(OK);
  await see('Search in Movies');
  await write('lon');
  await see('Lone');
  await key(BACK);
  await at('Search categories');
  await key(DOWN);
});

test('a locked category has a closed lock, and an open one once the PIN was entered', async () => {
  const lock = () => page.run('(function(){var e=[].filter.call(document.querySelectorAll("#side .entry"),function(x){return x.querySelector(".one").textContent==="Lone"})[0];var s=e&&e.querySelector("svg");return e.innerText.replace(/\\s+/g," ").trim()+"|"+(s?s.getAttribute("class"):"none")})()');
  const is = async (what) => { const end = Date.now() + 8000; while (await lock() !== what) { if (Date.now() > end) throw new Error('"' + await lock() + '" and not "' + what + '"'); await sleep(100); } };
  const pick = async (what) => { await key(OK, 900); await see(what); for (let n = 0; n < 15 && !(await chosen()).includes(what); n++) await key(DOWN); await on(what); await key(OK); };
  const pin = async (n) => { await see('PIN'); await typeOver(n); await keys(DOWN, OK); };
  for (let n = 0; n < 9 && !(await chosen()).includes('Lone'); n++) await key(DOWN);
  await on('Lone');
  await is('Lone 3|none');
  await pick('Lock with a PIN');
  await pin('2468');
  await is('Lone 3|lockOpen');
  await shot('lock-open');
  await pick('Lock now');
  await is('Lone|lock');
  // Its titles were on the screen, so all movies are there now.
  await on('All movies');
  await keys(DOWN, DOWN);
  await on('Lone');
  await see('This category is locked');
  await shot('lock-closed');
  await key(OK);
  await pin('2468');
  await is('Lone 3|lockOpen');
  await see('Lone 1');
  // Leaving the app shuts it again.
  const away = (yes) => page.run('Object.defineProperty(document,"hidden",{value:' + yes + ',configurable:true});document.dispatchEvent(new Event("visibilitychange"));0');
  await away(true);
  await away(false);
  await is('Lone|lock');
  if (/Lone 1/.test(await text())) throw new Error('its titles are still there');
  for (let n = 0; n < 3 && !(await page.run('!!document.querySelector("#side .on.focus")')); n++) await key(LEFT);
  for (let n = 0; n < 9 && !(await chosen()).includes('Lone'); n++) await key(DOWN);
  await key(OK);
  await pin('2468');
  await see('Lone 1');
  for (let n = 0; n < 3 && !(await page.run('!!document.querySelector("#side .on.focus")')); n++) await key(LEFT);
  await pick('Remove PIN lock');
  await is('Lone 3|none');
  await key(UP);
  await on('Films');
  await see('Film 1');
});

test('a series without a name gets it from the provider, also if something played meanwhile', async () => {
  await key(LEFT);
  await key(LEFT);
  await key(DOWN);
  await on('Series');
  await key(OK);
  await see('The Lighthouse', 30);
  const t = await text();
  if (/no series name/.test(t)) throw new Error('one is without a name: ' + t.slice(0, 500));
  await shot('series');
  const times = apis.filter((a) => a === 'get_series_categories').length;
  if (times !== 2) throw new Error('asked ' + times + ' times: ' + apis);
});

test('without the guide the channels come over the picture, with what is on next', async () => {
  for (let n = 0; n < 6 && !(await page.run('document.querySelector("#lists").classList.contains("rails")')); n++) await key(LEFT);
  await key(TOP);
  await on('Search');
  await key(OK);
  await sleep(500);
  await page.run('(function(){var i=document.querySelector("input#search,#search input,input");i.value="channel";i.dispatchEvent(new Event("input",{bubbles:true}))})();0');
  await see('Channel 2');
  await sleep(500);
  await key(DOWN);
  await on('Channel 1');
  await key(OK);
  await until('Player.isOpen && !Player.small');
  await until('webapis.avplay.getState()==="PLAYING"');
  await sleep(6000);
  await key(LEFT);
  await see('Right goes there');
  await see('Programme 3');
  await on('Channel 1');
  await key(DOWN);
  await sleep(700);
  await shot('channels-playing');
  if (/undefined|NaN/.test(await text())) throw new Error(await text());
  await key(RIGHT);
  await keys(DOWN, DOWN, OK);
  await see('Remind me when it starts');
  await key(BACK);
  if (!await page.run('Player.isOpen && !Player.small')) throw new Error('it stopped');
  await key(LEFT);
  await keys(DOWN, OK);
  await until('/\\/2.ts$/.test(played[played.length-1])');
  await key(413);
  await until('!Player.isOpen');
});

async function resumes() {
  // It opens at the place that was looked at last, which can be any.
  await see('Playlist updated', 30);
  await sleep(1000);
  await page.run('0');
  // To the films, wherever the app has opened.
  for (let n = 0; n < 6 && !(await page.run('document.querySelector("#lists").classList.contains("rails")')); n++) await key(LEFT);
  await keys(TOP, DOWN, DOWN);
  await on('Movies');
  await key(OK);
  await see('Film 1');
  await sleep(500);
  const part = await page.run('(function(){var p=document.querySelector(".cover .part i");return p?p.style.width:""})()');
  if (!(parseFloat(part) > 45 && parseFloat(part) < 60)) throw new Error('the film was left half way, but it shows "' + part + '"');
}

half = 'app';
test('after a sudden end everything is still there', async () => {
  await sleep(300);
  await open();
  await resumes();
});

test('the TV loses the database, and the second copy brings all back', async () => {
  await page.run('Object.defineProperty(document,"hidden",{value:true,configurable:true});document.dispatchEvent(new Event("visibilitychange"));0');
  await away();
  await sleep(500);
  await page.run('new Promise(function(d,b){var r=indexedDB.deleteDatabase("ipanatv");r.onsuccess=function(){d(1)};r.onerror=r.onblocked=function(){b("no")}})');
  await open();
  await see('brought back', 30);
  await resumes();
});

test('what the database refuses is in the second copy, which then counts', async () => {
  shut = true;
  await open();
  // It fails a few times first, and only then the user hears of it.
  await see('Playlist updated', 30);
  if (/could not save/.test(await text())) throw new Error('it complains at once');
  await see('A second copy has it', 40);
  await resumes();
  await setting('Playback', 'Autoplay next');
  const was = await chosen();
  await key(OK);
  await sleep(500);
  const now = await chosen();
  if (now === was) throw new Error('the setting stays "' + was + '"');
  await page.run('Object.defineProperty(document,"hidden",{value:true,configurable:true});document.dispatchEvent(new Event("visibilitychange"));0');
  await away();
  shut = false;
  await open();
  await see('brought back', 30);
  await resumes();
  await setting('Playback', 'Autoplay next');
  if (await chosen() !== now) throw new Error('it is "' + await chosen() + '" again and not "' + now + '"');
  // From the database again, which has it now.
  await sleep(1000);
  await open();
  await resumes();
  await sleep(3000);
  if (/brought back/.test(await text())) throw new Error('the database does not have it');
  await key(OK);
  await sleep(300);
  await key(BACK);
});

test('a copy that was cut off does not count', async () => {
  await away();
  await sleep(500);
  await page.run('new Promise(function(d,b){var r=indexedDB.deleteDatabase("ipanatv");r.onsuccess=function(){d(1)};r.onerror=r.onblocked=function(){b("no")}})');
  // The newer of the two is damaged half way, as when the power goes while it is written.
  await page.run('(function(){var a=JSON.parse(localStorage.getItem("tv-files")),n=Object.keys(a).filter(function(k){return /copy-/.test(k)}).sort(function(x,y){return JSON.parse(atob(a[y]).split("\\n")[0]).count-JSON.parse(atob(a[x]).split("\\n")[0]).count});if(n.length<2)throw new Error("only "+n);a[n[0]]=btoa(atob(a[n[0]]).slice(0,-200));localStorage.setItem("tv-files",JSON.stringify(a))})();0');
  await open();
  await see('brought back', 30);
  await see(/Channel|Film|playlist/);
});

test('without its key the app stops and touches nothing', async () => {
  await page.run('localStorage.setItem("tv-shut","1");var a=JSON.parse(localStorage.getItem("tv-files"));window.was=localStorage.getItem("tv-files");delete a["wgt-private/key"];localStorage.setItem("tv-files",JSON.stringify(a));0');
  await open();
  await see('IPanaTV had to stop');
  await page.run('localStorage.removeItem("tv-shut");0');
  await open();
  await resumes();
});

test('a TV without workers runs it beside the screen, with the same data', async () => {
  await page.run('localStorage.setItem("no-workers","1");0');
  await open();
  await resumes();
  if (await page.run('localStorage.getItem("engine")') !== 'here') throw new Error('it still uses a worker');
  await page.run('localStorage.removeItem("no-workers");localStorage.removeItem("engine");0');
  await open();
  await resumes();
});

half = 'quick';
test('the lists go round at their ends, and quick keys reach the settings', async () => {
  const rails = async () => { for (let n = 0; n < 6 && !(await page.run('document.querySelector("#lists").classList.contains("rails")')); n++) await key(LEFT); };
  await rails();
  await key(TOP);
  await on('Search');
  await key(UP);
  await on('Settings');
  await key(DOWN);
  await on('Search');
  await key(DOWN);
  await on('Live');
  await sleep(1000);
  // Past movies and series in one go, as by a quick thumb. What was passed must not take the choice back.
  await page.run('(function(){for(var n=0;n<3;n++)["keydown","keyup"].forEach(function(t){var e=new Event(t,{bubbles:true,cancelable:true});e.keyCode=40;document.body.dispatchEvent(e)})})();0');
  await sleep(1500);
  await on('Settings');
  // The field above the channels comes first, and above it is the last channel.
  await keys(TOP, DOWN, OK);
  await sleep(1000);
  await keys(TOP, TOP);
  const first = await chosen();
  await key(UP);
  const field = await page.run('[].filter.call(document.querySelectorAll("#askTitles.focus"),function(e){return e.clientWidth}).length');
  if (field !== 1) throw new Error('not at the field above the channels');
  await key(UP);
  await sleep(500);
  const last = await chosen();
  if (!first || !last || last === first) throw new Error('"' + first + '" and then "' + last + '"');
  await key(DOWN);
  await sleep(300);
  if (await chosen() !== first) throw new Error('at "' + await chosen() + '" and not "' + first + '"');
  await rails();
});

half = 'app';
test('the settings can be read and changed', async () => {
  for (let n = 0; n < 6 && !(await page.run('document.querySelector("#lists").classList.contains("rails")')); n++) await key(LEFT);
  await key(END);
  await on('Settings');
  await key(OK);
  await see('Playlists');
  await sleep(500);
  await shot('settings');
  const pages = await page.run('Array.prototype.map.call(document.querySelectorAll("#side .row"),function(e){return e.innerText}).join(", ")');
  if (/Recordings/.test(pages)) throw new Error('recordings can\'t be made here: ' + pages);
  let all = '';
  for (let n = 0; n < pages.split(', ').length; n++) {
    all += await text();
    await shot('settings-' + n);
    await key(DOWN);
  }
  if (!/Opened in [\d.]+ s: app [\d.]+, saved data [\d.]+, core [\d.]+, playlist [\d.]+/.test(all)) throw new Error('About does not tell how long it took to open');
  for (const bad of ['Pause live TV', 'Controls', 'Skip intro', 'undefined', 'NaN', '[object']) if (all.includes(bad)) throw new Error('"' + bad + '" is in the settings');
});

// To a line of the settings.
async function setting(side, name) {
  for (let n = 0; n < 6 && !(await page.run('document.querySelector("#lists").classList.contains("rails")')); n++) await key(LEFT);
  for (let n = 0; n < 9 && !(await chosen()).includes('Settings'); n++) await key(DOWN);
  await key(OK);
  await see('Playlists');
  await sleep(300);
  await keys(TOP, TOP);
  for (let n = 0; n < 12 && !(await chosen()).includes(side); n++) await key(DOWN);
  await on(side);
  await key(RIGHT);
  for (let n = 0; n < 20 && !(await chosen()).includes(name); n++) await key(DOWN);
  await on(name);
}

test('a sync password can be suggested, and a short one is refused', async () => {
  await open();
  await see('Playlist updated', 30);
  await sleep(500);
  await setting('Backup and sync', '');
  const all = await text();
  // Without an ID for Google in the build there is no sync.
  if (/Not available in this version/.test(all)) return;
  for (let n = 0; n < 12 && !(await chosen()).includes('Google Drive'); n++) await key(DOWN);
  await key(OK);
  await see('At least 8 characters');
  await typeOver('short');
  await keys(DOWN, DOWN, OK);
  await see('needs at least 8 characters');
  await keys(UP, OK);
  await until('/^[a-z]+ [a-z]+ [a-z]+ [a-z]+$/.test(document.querySelector(".card input").value)');
  if (await page.run('document.querySelector(".card .focus").innerText') !== 'OK') throw new Error('OK is not chosen');
  await shot('suggested');
  await key(BACK);
});

async function group(name) {
  for (let n = 0; n < 6 && !(await page.run('document.querySelector("#lists").classList.contains("rails")')); n++) await key(LEFT);
  await key(RIGHT);
  await keys(TOP, TOP);
  for (let n = 0; n < 9 && !(await chosen()).includes(name); n++) await key(DOWN);
  await on(name);
  await see(name === 'Lone' ? 'Lone 3' : 'Film 3');
}
// It may open there already, if the title was looked at for long.
async function lone() {
  await open();
  await see('Playlist updated');
  await sleep(500);
  await group('Lone');
}
const pictures = () => page.run('Array.prototype.map.call(document.querySelectorAll("#list .picture"),function(e){return e.classList.contains("has")?1:0}).join("")');

test('missing covers are found elsewhere, and their addresses are kept', async () => {
  await open();
  await resumes();
  if (wiki) throw new Error('a public database was asked without leave');
  await setting('Covers', 'Find missing covers');
  await key(OK);
  await sleep(500);
  wiki = 0;
  asking = true;
  drag = 4000;
  await lone();
  await sleep(1000);
  // Whatever a server takes, the menu is there.
  const begun = Date.now();
  await key(OK, 800);
  await until('!!document.querySelector("#over .menu")', 3);
  if (Date.now() - begun > 2500) throw new Error('the menu took ' + (Date.now() - begun) + ' ms');
  await key(BACK);
  for (let n = 0; n < 200 && await pictures() !== '100'; n++) await sleep(100);
  if (await pictures() !== '100') throw new Error('covers: ' + await pictures());
  await shot('covers-found');
  await sleep(drag * 2);
  drag = 0;
  // The third is asked for twice, because its picture is gone.
  if (wiki !== 3) throw new Error('asked ' + wiki + ' times');
  moved = true;
  await lone();
  for (let n = 0; n < 50 && await pictures() !== '101'; n++) await sleep(100);
  if (await pictures() !== '101') throw new Error('covers after the start: ' + await pictures());
  if (wiki !== 4) throw new Error('asked again: ' + wiki);
  await lone();
  await sleep(1500);
  if (await pictures() !== '101' || wiki !== 4) throw new Error('the third time: ' + await pictures() + ', asked ' + wiki);
  // As the other tests want to find it.
  await group('Films');
  await key(RIGHT);
  await sleep(5500);
});

test('a provider that is gone leaves the earlier list', async () => {
  down = true;
  await open();
  await resumes();
  down = false;
});

// The backup comes from the same code as in the phone app, built for this computer.
// What another device has saved with its logins, encrypted. A backup and the shared file are the same.
function shared() {
  const file = path.join(require('os').tmpdir(), 'ipanatv-' + process.pid + '.backup');
  require('child_process').execFileSync('cargo', ['run', '-q', '--locked', '-p', 'ipanatv-core', '--example', 'backup', '--', base + 'playlist/u/p/m3u_plus', 'movie/107', file], { cwd: path.resolve(__dirname, '../..'), stdio: 'inherit' });
  const bytes = fs.readFileSync(file);
  fs.unlinkSync(file);
  return bytes;
}
// As on a TV where the app was just installed.
async function anew() {
  await away();
  await sleep(500);
  await page.run('localStorage.clear();new Promise(function(d,b){var r=indexedDB.deleteDatabase("ipanatv");r.onsuccess=function(){d(1)};r.onerror=r.onblocked=function(){b("no")}})');
  await open();
  await see('Your playlist', 30);
}

test('a new TV gets the playlist and the history from the phone', async () => {
  const bytes = shared();
  const phone = http.createServer((q, a) => {
    if (q.url !== '/4321/IPanaTV.backup') { a.writeHead(404); return a.end(); }
    a.writeHead(200, { 'Access-Control-Allow-Origin': '*' });
    a.end(bytes);
  });
  for (let port = 8080; !phone.listening; port++) await new Promise((done, no) => { phone.once('error', port < 8098 ? done : no); phone.listen(port, '127.0.0.1', done); });
  await anew();
  await keys(DOWN, DOWN, DOWN, DOWN, DOWN);
  await key(OK);
  await see('Then enter the number');
  await typeOver('14321');
  await shot('from-phone');
  await keys(DOWN, OK);
  await see('Backup password', 20);
  await typeOver('a wrong password');
  await keys(DOWN, OK);
  phone.close();
  await see('Wrong password', 20);
  await shot('from-phone-password');
  await typeOver('a good password');
  await keys(DOWN, OK);
  await resumes();
});

test('a new TV gets the playlist and the history from Google Drive', async () => {
  const bytes = shared();
  await anew();
  await keys(DOWN, DOWN, DOWN, DOWN, DOWN, DOWN);
  await shot('from-drive');
  // There is no sync in that account, and it says so.
  await key(OK);
  await see('ABCD-EFGH');
  await shot('from-drive-code');
  await see('There is no IPanaTV sync', 20);
  if (asks.some((a) => /^(PATCH|DELETE)|upload/.test(a))) throw new Error('something was written: ' + asks);
  await shot('from-drive-nothing');
  cloud = bytes;
  asks.length = 0;
  await key(OK);
  await see('Your sync password', 20);
  await typeOver('a wrong password');
  await keys(DOWN, OK);
  await see('Wrong password', 20);
  await shot('from-drive-password');
  await typeOver('a good password');
  await keys(DOWN, OK);
  await resumes();
});

// Updating itself

half = 'quick';
test('quick keys at any moment break nothing, and each answers at once', async () => {
  for (let n = 0; n < 20 && !(await page.run('document.querySelector("#lists").classList.contains("rails")')); n++) await key(n % 4 === 3 ? BACK : LEFT);
  await page.run(`window.quick = { wrong: [], took: [] };
    window.addEventListener('error', function (e) { quick.wrong.push(String(e.message)); });
    window.addEventListener('unhandledrejection', function (e) { quick.wrong.push(String(e.reason && e.reason.stack || e.reason)); });
    quick.seed = 11;
    quick.next = function (n) { quick.seed = (quick.seed * 1103515245 + 12345) % 2147483648; return Math.floor(quick.seed / 65536) % n; };
    quick.send = function (type, code) {
      var e = new Event(type, { bubbles: true, cancelable: true }), from = performance.now();
      e.keyCode = code;
      document.body.dispatchEvent(e);
      quick.took.push([Math.round(performance.now() - from), code]);
    };
    // OK changes something only outside of menus and settings.
    quick.burst = function (left) {
      if (!left) { quick.done = true; return; }
      var all = [37, 37, 38, 38, 38, 39, 39, 40, 40, 40, 40, 427, 428, 13, 10009], code = all[quick.next(all.length)];
      var quiet = document.querySelector('.menu') || /Settings/.test(document.getElementById('heading').innerText) || document.activeElement && document.activeElement.tagName === 'INPUT';
      if (code === 13 && quiet) code = 40;
      quick.send('keydown', code);
      quick.send('keyup', code);
      setTimeout(function () { quick.burst(left - 1); }, quick.next(3) ? quick.next(40) : quick.next(400));
    };0`);
  for (let n = 0; n < 12; n++) {
    await page.run('quick.done=false;quick.burst(50);0');
    await until('quick.done', 30);
    await sleep(1200);
    const wrong = await page.run('JSON.stringify(quick.wrong)');
    if (wrong !== '[]') throw new Error(wrong);
    // What is chosen in the main menu is what is open, unless the settings wait to be entered.
    const [place, heading, seen] = JSON.parse(await page.run('JSON.stringify([(document.querySelector("#rail .on")||{}).innerText||"",document.querySelector("#heading").innerText,document.body.innerText.length])'));
    if (!seen) throw new Error('the screen is empty');
    if (place.trim() !== 'Settings' && !heading.includes(place.trim()) && !/Seasons/.test(heading)) throw new Error('"' + place + '" is chosen and "' + heading + '" is open');
  }
  const took = JSON.parse(await page.run('JSON.stringify(quick.took.sort(function(a,b){return b[0]-a[0]}))'));
  console.log('the slowest keys, in ms: ' + took.slice(0, 5).map((t) => t[0] + ' (' + t[1] + ')').join(', ') + ', one in the middle: ' + took[took.length >> 1][0]);
  if (took[took.length / 20 | 0][0] > 50) throw new Error('keys are slow');
  // It can still be used as before.
  for (let n = 0; n < 20 && !(await page.run('document.querySelector("#lists").classList.contains("rails")')); n++) await key(n % 4 === 3 ? BACK : LEFT);
  await keys(TOP, DOWN, DOWN);
  await on('Movies');
  await key(OK);
  await see('All movies');
});

test('grey texts can be made clearer, and the background stays', async () => {
  const look = async () => JSON.parse(await page.run('(function(){var s=document.documentElement.style;return JSON.stringify(["--bg","--muted","--line","--soft","--size"].map(function(n){return s.getPropertyValue(n)}))})()'));
  await setting('Appearance', 'Text contrast');
  const usual = await look();
  const choose = async (name) => {
    await key(OK);
    await sleep(600);
    for (let n = 0; n < 4 && !(await chosen()).includes(name); n++) await key(DOWN);
    await key(OK);
    await sleep(900);
  };
  await shot('contrast-normal');
  await choose('Strongest');
  await on('Text contrast');
  await shot('contrast-strongest');
  const clear = await look();
  if (clear[0] !== usual[0] || clear[4] !== usual[4] || [1, 2, 3].some((n) => clear[n] === usual[n])) throw new Error(usual + ' became ' + clear);
  await keys(LEFT, LEFT, LEFT, TOP, OK);
  await sleep(1500);
  await shot('contrast-channels');
  await setting('Appearance', 'Text contrast');
  await choose('Normal');
  if (String(await look()) !== String(usual)) throw new Error('it did not go back');
  // Out of the settings, which would otherwise open again where they were left.
  await keys(LEFT, LEFT, LEFT, TOP, DOWN, DOWN);
  await on('Movies');
  await key(OK);
  await see('All movies');
});

test('everything can be used while the playlist is refreshed, and an open menu stays', async () => {
  await setting('Playlists', 'Refresh playlist');
  late = 9000;
  const before = given;
  await key(OK);
  await see('Refreshing the playlist');
  await keys(LEFT, LEFT, LEFT, TOP, DOWN, DOWN);
  await on('Movies');
  await key(OK);
  await see('All movies');
  await group('Films');
  await keys(RIGHT, DOWN, DOWN);
  await on('Film');
  await key(OK, 800);
  await until('!!document.querySelector("#over .menu")', 3);
  if (given !== before) throw new Error('the playlist came too early for this test');
  for (let n = 0; n < 150 && given === before; n++) await sleep(100);
  await sleep(4000);
  const open = () => page.run('!!document.querySelector("#over .menu")');
  if (!(await open())) throw new Error('the menu was closed');
  await key(DOWN);
  await key(BACK);
  if (await open()) throw new Error('the menu did not close');
  await see('Fresh', 15);
  await on('Film');
  late = 0;
});

test('the saved guide is there while the playlist is refreshed at the start', async () => {
  await setting('Playlists', 'Refresh automatically');
  await key(OK);
  await until('!!document.querySelector("#over .menu")', 3);
  await key(TOP);
  await on('Every time');
  await key(OK);
  await sleep(300);
  await keys(LEFT, LEFT, LEFT, TOP, DOWN);
  await on('Live');
  await key(OK);
  await see('Channel 1');
  await sleep(800);
  late = 9000;
  const before = given;
  await open();
  await see('Refreshing the playlist', 30);
  await until('document.querySelector("#lists").classList.contains("guiding")', 4);
  if (given !== before) throw new Error('the playlist came too early for this test');
  await see('Programme');
  late = 0;
});

half = 'updates';

const running = () => page.run('Starter.version');
const look = () => page.run('look();0');
async function runs(version) {
  await until('window.Starter&&Starter.version===' + JSON.stringify(version), 20);
  await resumes();
}
// What the TV keeps: the names in the database of versions.
const kept = () => page.run('new Promise(function(d){var r=indexedDB.open("ipanatv-app",1);r.onsuccess=function(){var q=r.result.transaction("all").objectStore("all").getAllKeys();q.onsuccess=function(){r.result.close();d(q.result.filter(function(k){return /^app/.test(k)}).join(","))}}})');
async function refused(why, version, bytes, more) {
  const before = got;
  offer(version, bytes, more);
  await look();
  for (let n = 0; got === before && n < 50; n++) await sleep(100);
  if (got === before) throw new Error(why + ': it was not fetched');
  await sleep(1000);
  if (await kept()) throw new Error(why + ': it was kept, ' + await kept());
}

test('what is cut off, damaged, older or not signed by the project is not kept', async () => {
  await open();
  await resumes();
  const good = make('9.0.0');
  cut = 1e6;
  await refused('cut off', '9.0.0', good);
  cut = 0;
  await refused('another file', '9.0.0', good, { sha256: '00' + '0'.repeat(62) });
  await refused('another size', '9.0.0', good, { size: good.length + 1 });
  await refused('another key', '9.0.0', make('9.0.0', null, pair().privateKey));
  const changed = Buffer.from(good);
  changed[changed.length - 9] ^= 1;
  await refused('a changed byte', '9.0.0', changed);
  await refused('an older one under a new name', '9.0.0', make('0.9.0'));
  await refused('one that needs another starter', '9.0.0', make('9.0.0', null, null, 2));
  await open();
  await resumes();
});

test('one that needs a new installation sends to the phone', async () => {
  offer('9.0.0', make('9.0.0', null, null, 2), { needs: 2 });
  await look();
  await see('Install it with IPanaTV on your phone');
});

test('a stream stops the download, and it goes on afterwards', async () => {
  offer('9.0.0', make('9.0.0', swap('page.js', "'use strict';", "'use strict';window.newer=true;")));
  slow = true;
  await open();
  await resumes();
  await look();
  for (let n = 0; slow === true && n < 50; n++) await sleep(100);
  if (slow === true) throw new Error('it was not fetched');
  await key(OK);
  await until('webapis.avplay.getState()==="PLAYING"');
  if (!slow.gone) throw new Error('it is still being fetched');
  slow = false;
  const before = got;
  await look();
  await sleep(1000);
  if (got !== before) throw new Error('it is fetched while a film plays');
  await keys(BACK, BACK);
  await until('webapis.avplay.getState()==="NONE"');
  if (await kept()) throw new Error('kept: ' + await kept());
});

test('a newer version comes by itself, waits for the next start, and has the history', async () => {
  await open();
  await resumes();
  await look();
  await see('IPanaTV 9.0.0 is ready');
  await shot('update-ready');
  if (await page.run('window.newer')) throw new Error('it was changed while it ran');
  cores = 0;
  await open();
  await runs('9.0.0');
  if (!await page.run('window.newer')) throw new Error('its files are not the new ones');
  if (cores) throw new Error('the installed core was used');
  if (await page.run('localStorage.getItem("engine")')) throw new Error('its core has no thread of its own');
  const before = got;
  await look();
  await sleep(500);
  if (got !== before) throw new Error('it was fetched again');
});

test('the next one is offered in the settings, and the one before is kept', async () => {
  offer('9.1.0', make('9.1.0'));
  await look();
  await see('IPanaTV 9.1.0 is ready');
  if (await kept() !== 'app 9.0.0,app 9.1.0') throw new Error('kept: ' + await kept());
  for (let n = 0; n < 6 && !(await page.run('document.querySelector("#lists").classList.contains("rails")')); n++) await key(LEFT);
  for (let n = 0; n < 9 && !(await chosen()).includes('Settings'); n++) await key(DOWN);
  if (!(await chosen()).includes('Settings')) throw new Error('at ' + await chosen() + ' / ' + await page.run('document.querySelector("#lists").className+" "+document.querySelector("#rail").innerText'));
  await key(OK);
  await see('Playlists');
  for (let n = 0; n < 12 && !(await chosen()).includes('About'); n++) await key(DOWN);
  await see('Update to IPanaTV 9.1.0');
  await shot('update-settings');
  await key(RIGHT);
  for (let n = 0; n < 9 && !(await chosen()).includes('Update to'); n++) await key(DOWN);
  await key(OK);
  await sleep(1500);
  await runs('9.1.0');
});

test('one that can\'t run gives way at once, and is not fetched again', async () => {
  offer('9.2.0', make('9.2.0', swap('app.js', "'use strict';", "'use strict';nothing.like.this();")));
  await look();
  await see('IPanaTV 9.2.0 is ready');
  await open();
  await see('IPanaTV 9.2.0 did not start on this TV', 20);
  await shot('update-refused');
  await runs('9.1.0');
  const before = got;
  await look();
  await sleep(1000);
  if (got !== before) throw new Error('it was fetched again');
});

test('one whose core breaks gives way too', async () => {
  offer('9.3.0', make('9.3.0', (files) => { files['core.wasm'] = files['core.wasm'].subarray(0, 100000); }));
  await look();
  await see('IPanaTV 9.3.0 is ready');
  await open();
  await sleep(1500);
  await runs('9.1.0');
});

test('one that hangs gives way after a while, or with the third start', async () => {
  const hangs = swap('app.js', "message('Opening…');\n  Core.start();", "message('Opening…');");
  offer('9.4.0', make('9.4.0', hangs));
  await look();
  await see('IPanaTV 9.4.0 is ready');
  for (let n = 0; n < 2; n++) {
    await open();
    await until('window.Starter&&Starter.version==="9.4.0"');
    await sleep(500);
  }
  await open();
  await runs('9.1.0');
  offer('9.5.0', make('9.5.0', hangs));
  await look();
  await see('IPanaTV 9.5.0 is ready');
  patience = 3;
  await open();
  await until('window.Starter&&Starter.version==="9.5.0"');
  await sleep(4000);
  await runs('9.1.0');
  patience = 60;
});

test('one that has worked is not given up for a few short visits', async () => {
  for (let n = 0; n < 4; n++) { await open(); await until('window.Starter&&Starter.version==="9.1.0"'); await until('document.querySelectorAll(".row").length', 20); await sleep(100); }
  await runs('9.1.0');
});

test('one that was damaged on the TV gives way to the installed one, and comes again', async () => {
  await away();
  await page.run('new Promise(function(d){var r=indexedDB.open("ipanatv-app",1);r.onsuccess=function(){var t=r.result.transaction("all","readwrite"),s=t.objectStore("all");s.get("app 9.1.0").onsuccess=function(e){var b=e.target.result;b[b.length>>1]^=1;s.put(b,"app 9.1.0")};t.oncomplete=function(){r.result.close();d(1)}}})');
  offer('9.1.0', make('9.1.0'));
  const plain = read(app).version;
  await open();
  await runs(plain);
  await look();
  await see('IPanaTV 9.1.0 is ready');
  await open();
  await runs('9.1.0');
});

test('without the database of versions the installed one starts', async () => {
  await away();
  await page.run('localStorage.setItem("no-versions","1");0');
  await open();
  await runs(read(app).version);
  await look();
  await see('Install it with IPanaTV on your phone');
  await page.run('localStorage.removeItem("no-versions");0');
});

test('a newer installation from the phone goes before what was fetched', async () => {
  installed = '9.6.0';
  await open();
  await runs('9.6.0');
  if (await kept()) throw new Error('still kept: ' + await kept());
  installed = '';
});

(async () => {
  if (!fs.existsSync(app)) throw new Error('First run tizen/build.sh');
  await new Promise((done) => server.listen(0, '127.0.0.1', done));
  base = 'http://127.0.0.1:' + server.address().port + '/';
  if (option('shots')) fs.mkdirSync(option('shots'), { recursive: true });
  const browser = option('old') ? await old(option('old')) : await modern();
  console.log(browser.name);
  page = await browser.page();
  let wrong = 0;
  for (const [name, body] of tests.filter((t, n) => !n || new RegExp(wanted).test(t[0]) || t[2] === wanted || t[2] === 'both')) {
    try { await body(); console.log('ok    ' + name); } catch (e) { wrong++; console.log('WRONG ' + name + '\n      ' + String(e.message).split('\n').slice(0, 30).join('\n      ')); await shot('wrong-' + wrong); if (tests[0][0] === name) break; }
  }
  await browser.end();
  server.close();
  console.log(wrong ? wrong + ' wrong' : 'All is well');
  process.exit(wrong ? 1 : 0);
})();
