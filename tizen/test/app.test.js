/* Tries the whole app for Samsung TVs with a pretend TV and a pretend provider, whose channels are made up:
 *   tizen/build.sh && node tizen/test/app.test.js [--old=<chrome of Chromium 69>] [--shots=<folder>] [part of a test's name] */
'use strict';
const fs = require('fs');
const http = require('http');
const path = require('path');
const { modern, old } = require('./browsers');
const option = (name) => (process.argv.find((a) => a.startsWith('--' + name + '=')) || '').slice(name.length + 3);
const wanted = process.argv.slice(2).find((a) => !a.startsWith('--')) || '';
const app = path.resolve(__dirname, '../out/app');

// The provider

const seen = [];
let cores = 0; // how often a worker has fetched the core
let down = false, channels = 40;
const logo = '<svg xmlns="http://www.w3.org/2000/svg" width="120" height="70"><rect width="120" height="70" rx="12" fill="#4aa3df"/></svg>';
function time(t) { return new Date(t).toISOString().replace(/[-:T]/g, '').slice(0, 14) + ' +0000'; }
function playlist(port) {
  const all = ['#EXTM3U url-tvg="http://127.0.0.1:' + port + '/guide.xml"'];
  const add = (group, name, id, end) => all.push('#EXTINF:-1 tvg-id="' + id + '" tvg-logo="http://127.0.0.1:' + port + '/logo.svg" group-title="' + group + '",' + name, 'http://127.0.0.1:' + port + end);
  for (let n = 1; n <= channels; n++) add(n % 2 ? 'News' : 'Sport', 'Channel ' + n, 'c' + n, '/live/u/p/' + n + '.ts');
  for (let n = 1; n <= 30; n++) add('Films', 'Film ' + n + ' (20' + (10 + n % 10) + ')', '', '/movie/u/p/' + (100 + n) + '.mkv');
  for (let n = 1; n <= 12; n++) add('Series', 'The Harbour S0' + (1 + (n > 6)) + ' E0' + (n > 6 ? n - 6 : n), '', '/series/u/p/' + (200 + n) + '.mkv');
  return all.join('\n');
}
function guide() {
  const hour = Math.floor(Date.now() / 3600000) * 3600000;
  let all = '<tv>';
  for (let c = 1; c <= 40; c++) for (let h = -1; h < 5; h++) all += '<programme channel="c' + c + '" start="' + time(hour + h * 3600000) + '" stop="' + time(hour + (h + 1) * 3600000) + '"><title>Programme ' + (h + 1) + '</title><desc>What it is about.</desc></programme>';
  return all + '</tv>';
}
const types = { html: 'text/html', js: 'text/javascript', css: 'text/css', wasm: 'application/wasm', json: 'application/json', png: 'image/png' };
const server = http.createServer((q, a) => {
  const url = q.url.split('?')[0], port = server.address().port;
  const give = (type, body) => { a.writeHead(200, { 'Content-Type': type, 'Access-Control-Allow-Origin': '*', 'Cache-Control': 'no-store' }); a.end(body); };
  if (/^\/(list|guide|logo|live|movie|series)/.test(url)) {
    seen.push(url);
    if (down && !url.startsWith('/logo')) return q.socket.destroy();
    if (url === '/list.m3u') return give('text/plain', playlist(port));
    if (url === '/guide.xml') return give('text/xml', guide());
    if (url === '/logo.svg') return give('image/svg+xml', logo);
    a.writeHead(404); return a.end();
  }
  if (url === '/$WEBAPIS/webapis/webapis.js') return give(types.js, fs.readFileSync(path.join(__dirname, 'tv.js')));
  if (url === '/core.js') cores++;
  const file = path.join(app, url === '/' ? 'index.html' : path.normalize(url));
  if (!file.startsWith(app) || !fs.existsSync(file)) { a.writeHead(404); return a.end(); }
  give(types[file.split('.').pop()] || 'text/plain', fs.readFileSync(file));
});

// What a user does

const sleep = (ms) => new Promise((done) => setTimeout(done, ms));
const OK = 13, BACK = 10009, UP = 38, DOWN = 40, LEFT = 37, RIGHT = 39;
let page, base;
const tests = [];
const test = (name, body) => tests.push([name, body]);
const text = () => page.run('document.body.innerText');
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
async function keys(...all) { for (const k of all) await key(k); }
const chosen = () => page.run('(function(){var e=document.querySelector(".row.on.focus");return e?e.innerText.replace(/\\s+/g," ").trim():""})()');
async function on(what) {
  const end = Date.now() + 10000;
  while (!(await chosen()).includes(what)) { if (Date.now() > end) throw new Error('chosen is "' + await chosen() + '" and not "' + what + '"\n' + (await text()).slice(0, 600)); await sleep(100); }
}
async function shot(name) { if (option('shots')) { await sleep(500); await page.shot(path.join(option('shots'), name + '.png')); } }
async function open() { await page.run('location.href=' + JSON.stringify(base) + ';0'); await sleep(300); }
// Into the only field of what lies over the page.
async function typeOver(words) { await page.run('(function(){var i=document.querySelectorAll("input");i[i.length-1].value=' + JSON.stringify(words) + '})();0'); }
async function type(n, words) { await page.run('(function(){var i=document.querySelectorAll(".form input")[' + n + '];i.value=' + JSON.stringify(words) + '})();0'); }

test('begins with a page for the playlist, and opens it', async () => {
  await open();
  await see('Your playlist', 30);
  await shot('login');
  await type(0, base + 'nothing.m3u');
  await keys(DOWN, DOWN, DOWN, DOWN, OK);
  await see('refused the link (404)');
  await shot('login-wrong');
  await type(0, base + 'list.m3u');
  await page.run('0');
  await keys(DOWN, DOWN, OK);
  await see('Channel 1', 20);
  await on('Channel 1');
  await see('Programme 1', 20);
  // The page has loaded it as a script, then as a worker, and that one a third time to read the guide.
  if (cores < 3) throw new Error('the guide was read by the worker that answers the lists');
  await shot('live');
});

test('a channel plays, and Back leads to it', async () => {
  await keys(DOWN, DOWN);
  await on('Channel 3');
  await key(OK);
  await until('Player.isOpen');
  await until('played.length && /live\\/u\\/p\\/3.ts$/.test(played[played.length-1])');
  await sleep(1500);
  await key(BACK);
  if (await page.run('Player.isOpen')) await key(BACK);
  await until('!Player.isOpen');
  await on('Channel 3');
});

test('holding OK opens the menu, and makes a favourite', async () => {
  await key(OK, 800);
  await see('About this title');
  if (/\nRecord|Volume/.test(await text())) throw new Error('the menu offers what this TV can\'t do');
  await shot('menu');
  await keys(OK);
  await sleep(500);
  await key(LEFT);
  await keys(UP, UP, UP, UP, UP);
  await on('Favourites');
  await see('Channel 3');
  await keys(RIGHT);
  await on('Channel 3');
});

test('films have covers, and resume where they stopped', async () => {
  await keys(LEFT, LEFT, DOWN);
  await see('Film 1');
  await sleep(500);
  await keys(OK);
  await see('Film 1');
  await sleep(400);
  await shot('movies');
  if (!(await chosen()).includes('Film')) await key(RIGHT);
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

async function resumes() {
  // It opens at the place that was looked at last, which can be any.
  await see('Playlist updated', 30);
  await sleep(1000);
  await page.run('0');
  // To the films, wherever the app has opened.
  for (let n = 0; n < 6 && !(await page.run('document.querySelector("#lists").classList.contains("rails")')); n++) await key(LEFT);
  await keys(UP, UP, UP, UP, DOWN, DOWN);
  await on('Movies');
  await key(OK);
  await see('Film 1');
  await sleep(500);
  const part = await page.run('(function(){var p=document.querySelector(".cover .part i");return p?p.style.width:""})()');
  if (!(parseFloat(part) > 45 && parseFloat(part) < 60)) throw new Error('the film was left half way, but it shows "' + part + '"');
}

test('after a sudden end everything is still there', async () => {
  await sleep(300);
  await open();
  await resumes();
});

test('the TV loses the database, and the second copy brings all back', async () => {
  await page.run('Object.defineProperty(document,"hidden",{value:true,configurable:true});document.dispatchEvent(new Event("visibilitychange"));0');
  await page.run('location.href=' + JSON.stringify(base + 'version.json') + ';0');
  await sleep(500);
  await page.run('new Promise(function(d,b){var r=indexedDB.deleteDatabase("ipanatv");r.onsuccess=function(){d(1)};r.onerror=r.onblocked=function(){b("no")}})');
  await open();
  await see('brought back', 30);
  await resumes();
});

test('a copy that was cut off does not count', async () => {
  await page.run('location.href=' + JSON.stringify(base + 'version.json') + ';0');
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

test('the settings can be read and changed', async () => {
  for (let n = 0; n < 6 && !(await page.run('document.querySelector("#lists").classList.contains("rails")')); n++) await key(LEFT);
  await keys(DOWN, DOWN, DOWN, DOWN);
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
  for (const bad of ['Pause live TV', 'Controls', 'Skip intro', 'undefined', 'NaN', '[object']) if (all.includes(bad)) throw new Error('"' + bad + '" is in the settings');
});

test('a provider that is gone leaves the earlier list', async () => {
  down = true;
  await open();
  await resumes();
  down = false;
});

// The backup comes from the same code as in the phone app, built for this computer.
test('a new TV gets the playlist and the history from the phone', async () => {
  const file = path.join(require('os').tmpdir(), 'ipanatv-' + process.pid + '.backup');
  require('child_process').execFileSync('cargo', ['run', '-q', '--locked', '-p', 'ipanatv-core', '--example', 'backup', '--', base + 'list.m3u', 'movie/107', file], { cwd: path.resolve(__dirname, '../..'), stdio: 'inherit' });
  const bytes = fs.readFileSync(file);
  fs.unlinkSync(file);
  const phone = http.createServer((q, a) => {
    if (q.url !== '/4321/IPanaTV.backup') { a.writeHead(404); return a.end(); }
    a.writeHead(200, { 'Access-Control-Allow-Origin': '*' });
    a.end(bytes);
  });
  for (let port = 8080; !phone.listening; port++) await new Promise((done, no) => { phone.once('error', port < 8098 ? done : no); phone.listen(port, '127.0.0.1', done); });
  await page.run('location.href=' + JSON.stringify(base + 'version.json') + ';0');
  await sleep(500);
  await page.run('localStorage.clear();new Promise(function(d,b){var r=indexedDB.deleteDatabase("ipanatv");r.onsuccess=function(){d(1)};r.onerror=r.onblocked=function(){b("no")}})');
  await open();
  await see('Your playlist', 30);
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

(async () => {
  if (!fs.existsSync(app)) throw new Error('First run tizen/build.sh');
  await new Promise((done) => server.listen(0, '127.0.0.1', done));
  base = 'http://127.0.0.1:' + server.address().port + '/';
  if (option('shots')) fs.mkdirSync(option('shots'), { recursive: true });
  const browser = option('old') ? await old(option('old')) : await modern();
  console.log(browser.name);
  page = await browser.page();
  let wrong = 0;
  for (const [name, body] of tests.filter((t) => t[0].includes(wanted))) {
    try { await body(); console.log('ok    ' + name); } catch (e) { wrong++; console.log('WRONG ' + name + '\n      ' + String(e.message).split('\n').slice(0, 30).join('\n      ')); await shot('wrong-' + wrong); if (tests[0][0] === name) break; }
  }
  await browser.end();
  server.close();
  console.log(wrong ? wrong + ' wrong' : 'All is well');
  process.exit(wrong ? 1 : 0);
})();
