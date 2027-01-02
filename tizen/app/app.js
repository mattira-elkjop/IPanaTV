// What a Samsung TV shows, and what its remote control does. What is in the lists and what a press means is
// decided in `core/src/tv.rs`; this only draws it. The look is that of the Android app (`MainActivity.kt`).
'use strict';
(function () {
  var OK = 13, BACK = 10009, UP = 38, DOWN = 40, LEFT = 37, RIGHT = 39, MENU = 18, TOOLS = 10135, STOP = 413;
  var SEARCH = 0, LIVE = 1, SETTINGS = 5;

  // Small helpers

  function by(id) { return document.getElementById(id); }
  // Text only ever goes in as text, never as HTML: names come from anywhere.
  function el(tag, kind, text) {
    var e = document.createElement(tag);
    if (kind) e.className = kind;
    if (text) e.textContent = text;
    for (var n = 3; n < arguments.length; n++) if (arguments[n]) e.appendChild(arguments[n]);
    return e;
  }
  function fields(s) { return s.split('\x1f'); }
  function entries(s) { return s ? s.split('\x1e') : []; }
  function empty(e) { while (e.firstChild) e.removeChild(e.firstChild); return e; }
  function two(n) { return (n < 10 ? '0' : '') + n; }
  function clock(t) { var d = t ? new Date(t * 1000) : new Date(); return two(d.getHours()) + ':' + two(d.getMinutes()); }

  // The PC app's own icons, on a field of 24 by 24, as in `Look.kt`.
  var SHAPES = {
    search: 'O 11 11 6.5; L 16 16 20.5 20.5', live: 'B 3 5 18 12 2; L 8 21 16 21',
    movies: 'B 3 4 18 16 2; L 8 4 8 20; L 16 4 16 20; L 3 9.3 8 9.3; L 3 14.7 8 14.7; L 16 9.3 21 9.3; L 16 14.7 21 14.7',
    series: 'B 3 9 18 11 2; L 5.5 6 18.5 6; L 8 3 16 3', recordings: 'O 12 12 7.5; O 12 12 3.5',
    settings: 'L 4 7 13.5 7; O 16 7 2.5; L 18.5 7 20 7; L 4 17 5.5 17; O 8 17 2.5; L 10.5 17 20 17',
    star: 'C 12 3.5 14.6 8.9 20.5 9.7 16.2 13.8 17.2 19.7 12 16.9 6.8 19.7 7.8 13.8 3.5 9.7 9.4 8.9',
    starFull: 'F 12 3.5 14.6 8.9 20.5 9.7 16.2 13.8 17.2 19.7 12 16.9 6.8 19.7 7.8 13.8 3.5 9.7 9.4 8.9',
    tick: 'L 7.5 12.3 10.7 15.6 16.6 8.8', right: 'L 10 7 15 12 10 17',
    lock: 'B 5 11 14 9.5 2; L 8 11 8 8 8.5 6 10 4.5 12 4 14 4.5 15.5 6 16 8 16 11',
    subtitles: 'B 3 5 18 14 2.5; L 7 12 11 12; L 14 12 17 12; L 7 15.5 9 15.5; L 12 15.5 17 15.5',
    sound: 'C 3.5 9.5 7 9.5 11.5 5.5 11.5 18.5 7 14.5 3.5 14.5; L 15 9 16.2 10.4 16.5 12 16.2 13.6 15 15; L 18 6.5 20 9.2 20.5 12 20 14.8 18 17.5',
    speed: 'L 5.6 18 4 15.5 3.5 13 4.2 9.8 6 7 8.8 5.1 12 4.5 15.2 5.1 18 7 19.8 9.8 20.5 13 20 15.5 18.4 18; L 12 13 15.8 9.2',
    shape: 'B 3 5 18 14 2.5; L 7 11 7 9 9 9; L 17 13 17 15 15 15',
    sleep: 'C 20 14.2 17.4 15 14.6 14.8 12 13.4 10.2 11.2 9.4 8.4 9.7 5.6 10.8 3.5 7.5 5 5 8 4.2 12 5.2 16 8 19 12 20.2 16 19.2 19 16.8',
    others: 'F 4.5 10.5 7.5 10.5 7.5 13.5 4.5 13.5; F 10.5 10.5 13.5 10.5 13.5 13.5 10.5 13.5; F 16.5 10.5 19.5 10.5 19.5 13.5 16.5 13.5',
    start: 'L 5 5 5 9.5 9.5 9.5; L 5 9.5 7 6.8 10 5.2 13.5 5 16.8 6.5 19 9.4 19.5 13 18.2 16.3 15.5 18.6 12 19.3 8.5 18.3 6 15.8',
    previous: 'L 18 6 9 12 18 18 18 6; L 6 6 6 18', next: 'L 6 6 15 12 6 18 6 6; L 18 6 18 18',
    lockOpen: 'B 2 11 14 9.5 2; L 13 11 13 8 13.5 6 15 4.5 17 4 19 4.5 20.5 6 21 8 21 10',
    again: 'L 4 12 4.4 9.5 5.5 7.3 7.3 5.5 9.5 4.4 12 4 14.5 4.4 16.7 5.5 18.5 7.3 19.6 9.5 20 12 19.6 14.5 18.5 16.7 16.7 18.5 14.5 19.6 12 20 9.5 19.6 7.3 18.5 5.5 16.7; L 1.5 9.5 4 12.5 6.8 9.8; L 12 7.5 12 12 15 14',
  };
  function icon(name, kind, color) {
    var NS = 'http://www.w3.org/2000/svg', svg = document.createElementNS(NS, 'svg'), full = SHAPES[name][0] === 'F';
    svg.setAttribute('viewBox', '0 0 24 24');
    if (kind) svg.setAttribute('class', kind);
    if (color) svg.style.color = color;
    SHAPES[name].split('; ').forEach(function (part) {
      var n = part.slice(2).split(' ').map(Number), shape;
      if (part[0] === 'B') {
        shape = document.createElementNS(NS, 'rect');
        ['x', 'y', 'width', 'height', 'rx'].forEach(function (a, i) { shape.setAttribute(a, n[i]); });
      } else if (part[0] === 'O') {
        shape = document.createElementNS(NS, 'circle');
        ['cx', 'cy', 'r'].forEach(function (a, i) { shape.setAttribute(a, n[i]); });
      } else {
        shape = document.createElementNS(NS, part[0] === 'L' ? 'polyline' : 'polygon');
        shape.setAttribute('points', n.join(' '));
      }
      shape.setAttribute('fill', full ? 'currentColor' : 'none');
      shape.setAttribute('stroke', full ? 'none' : 'currentColor');
      shape.setAttribute('stroke-width', '1.75');
      shape.setAttribute('stroke-linecap', 'round');
      shape.setAttribute('stroke-linejoin', 'round');
      svg.appendChild(shape);
    });
    return svg;
  }

  // The core

  var Core = (function () {
    var worker, waits = {}, next = 1, wasm = null, here = false, tries = 0, begun = false, instead = false;
    var core = { ask: ask, start: start, ready: function () {}, news: function () {}, broken: function () {}, lost: '', longest: ['', 0] };
    function post(m) { if (worker) worker.postMessage(m); }

    // Asks for something by its name, with what goes with it.
    function ask() {
      var words = Array.prototype.map.call(arguments, function (w) { return w === true ? '1' : w === false || w === undefined || w === null ? '' : String(w).replace(/[\x1e\x1f]/g, ' '); });
      return new Promise(function (then) {
        waits[next] = { then: then, words: words };
        post({ id: next++, ask: words });
      });
    }

    function heard(m) {
      if (m.keep) return Safe.keep(m.keep);
      if (m.ready) {
        begun = true;
        if (instead) localStorage.setItem('engine', 'here');
        core.took = m.took;
        return core.ready(m.restored);
      }
      if (m.news) return core.news();
      if (m.unsaved) return core.unsaved(m.unsaved);
      if (m.lost) core.lost = m.lost;
      if (m.id) core.waited = m.waited;
      if (m.ran > core.longest[1]) core.longest = [m.what, m.ran];
      if (m.id) {
        var w = waits[m.id];
        delete waits[m.id];
        return w && w.then(m.answer);
      }
      if (m.broken) {
        // Everything saved is still there. It begins again, but not for ever.
        waits = {};
        if (worker && worker.terminate) worker.terminate();
        worker = null;
        // A TV whose workers can't run it at all, or have no database.
        if (!begun && !here) { instead = true; return start(); }
        core.broken(m.broken, ++tries < 3 && !m.files, !m.files);
      }
    }

    function run(key) {
      here = instead || localStorage.getItem('engine') === 'here';
      if (here) {
        // Some TVs may not let a worker ask other servers. Then the core runs beside the screen, which waits for it.
        var engine = Engine(function (m) { setTimeout(function () { heard(m); }, 0); });
        worker = { postMessage: function (m) { setTimeout(function () { engine.take(m); }, 0); } };
      } else {
        try { worker = Starter.worker(); } catch (e) { return heard({ broken: String(e) }); }
        worker.onmessage = function (e) { heard(e.data); };
        worker.onerror = function (e) { heard({ broken: String(e.message || 'The worker ended') }); };
      }
      post({ start: true, wasm: wasm, key: key, copy: Safe.copy() });
    }

    function start() {
      Safe.key(function (key) {
        if (!key) return core.broken('The TV does not give the key of the saved data now.', false);
        if (wasm) return run(key);
        Starter.file('core.wasm', function (bytes) {
          if (!bytes) return core.broken('A file of the app is missing.', false);
          wasm = bytes.buffer.byteLength === bytes.length ? bytes.buffer : bytes.slice().buffer;
          run(key);
        });
      });
    }

    // After a server could not be reached: whether it is only the worker that can't. True if it was changed.
    core.elsewhere = function (then) {
      if (here || !core.lost) return then(false);
      var x = new XMLHttpRequest(), link = core.lost;
      core.lost = '';
      try {
        x.open('GET', link);
        x.timeout = 15000;
        x.onprogress = x.onload = function () {
          x.onprogress = x.onload = x.onerror = null;
          x.abort();
          localStorage.setItem('engine', 'here');
          then(true);
        };
        x.onerror = x.ontimeout = function () { then(false); };
        x.send();
      } catch (e) { then(false); }
    };
    core.again = function () { if (worker && worker.terminate) worker.terminate(); worker = null; waits = {}; start(); };
    core.where = function () { return here ? 'on the screen\'s thread' : 'on a thread of its own'; };
    return core;
  })();

  // The key that is down was already down before.
  var repeats = false;

  // A list: only the rows that are on the screen exist. `o` has draw(n, on, focus) and what the keys do.

  function List(box, o) {
    var count = 0, at = 0, top = 0, columns = 1, high = 80, gap = 4, list;
    // The rows that are drawn. With `same`, which tells what a row shows, one stays as long as that does:
    // making them all anew with each key is slow on a TV.
    var drawn = {};
    function room() { return box.clientHeight; }
    function lines() { return Math.max(1, Math.floor((room() + gap) / (high + gap))); }
    function skip(n) { return o.skip ? o.skip(n) : false; }

    function draw() {
      // Read before anything changes: each time after a change lays out the whole page anew.
      var old = drawn, across = count ? box.clientWidth : 0, most = count ? lines() : 1;
      drawn = {};
      if (!o.same || !count) empty(box);
      if (!count) return;
      var line = Math.floor(at / columns), all = Math.ceil(count / columns);
      if (line < top) top = line;
      if (line >= top + most) top = line - most + 1;
      // A heading above the first row is seen too.
      if (top > 0 && top === line && columns === 1 && skip(top - 1)) top--;
      top = Math.max(0, Math.min(top, all - most));
      var wide = (across - (columns > 1 ? 28 : 0) * (columns - 1)) / columns, to = Math.min(count, (top + most + 1) * columns);
      var focus = focused === list;
      if (o.need) o.need(top * columns, to);
      for (var n = top * columns; n < to; n++) {
        var what = o.same ? o.same(n) + '\x1d' + wide + ' ' + high : '', was = old[n], stays = o.same && was && was.what === what;
        var e = stays ? was.e : o.draw(n, n === at, focus && n === at);
        if (!e) continue;
        if (stays) delete old[n]; else e.classList.add('row');
        e.classList.toggle('on', n === at);
        e.classList.toggle('focus', focus && n === at);
        var y = (Math.floor(n / columns) - top) * (high + gap);
        if (!stays || was.y !== y) e.style.top = y + 'px';
        if (!stays) inOrder(box, e, n, old, drawn);
        drawn[n] = { e: e, what: what, y: y };
        if (stays) continue;
        e.style.left = (n % columns) * (wide + 28) + 'px';
        e.style.width = wide + 'px';
        e.style.height = high + 'px';
        e.setAttribute('data-row', n);
      }
      if (o.same) for (var gone in old) if (old[gone].e.parentNode === box) box.removeChild(old[gone].e);
    }

    // The next one in this direction that can be chosen, or -1.
    function from(n, by) {
      n += by;
      while (n >= 0 && n < count && skip(n)) n += by;
      return n >= 0 && n < count ? n : -1;
    }
    function to(n) {
      if (n === at) return;
      at = n;
      draw();
      if (o.moved) o.moved(n);
    }

    // To the last line, or to the first one, in the same column.
    function end(last) {
      var n = at % columns;
      if (last) n = Math.min(Math.floor((count - 1) / columns) * columns + n, count - 1);
      if (count && skip(n)) n = from(n, last ? -1 : 1);
      if (count && n >= 0) to(n);
    }

    list = {
      end: end,
      draw: draw,
      fill: function (many, row, across, height, space) {
        count = many;
        columns = across || 1;
        high = height || high;
        gap = space === undefined ? gap : space;
        at = Math.max(0, Math.min(row, count - 1));
        if (count && skip(at)) at = Math.max(from(at, 1), from(at, -1), 0);
        draw();
      },
      choose: function (n) { if (n >= 0 && n < count) { at = n; draw(); } },
      key: function (code) {
        if (list.carry) {
          if (code === UP) list.carry(-1);
          else if (code === DOWN) list.carry(1);
          else list.carry(0);
          return true;
        }
        var n;
        if (code === UP) {
          n = columns > 1 ? at - columns : from(at, -1);
          // A key that is still held stops at the end. Pressed anew, it goes on at the other one.
          if (n >= 0) to(n); else if (!repeats && !(o.above && o.above())) end(true);
        } else if (code === DOWN) {
          n = columns > 1 ? (Math.floor(at / columns) < Math.floor((count - 1) / columns) ? Math.min(at + columns, count - 1) : -1) : from(at, 1);
          if (n >= 0) to(n); else if (!repeats && !(o.below && o.below())) end(false);
        } else if (code === LEFT) {
          if (columns > 1 && at % columns > 0) to(at - 1); else if (o.edge) o.edge(-1);
        } else if (code === RIGHT) {
          if (columns > 1 && at % columns < columns - 1 && at < count - 1) to(at + 1); else if (o.edge) o.edge(1);
        } else if (code === 427 || code === 428) {
          // The channel keys turn pages.
          n = Math.max(0, Math.min(count - 1, at + (code === 427 ? -1 : 1) * lines() * columns));
          if (skip(n)) n = Math.max(from(n, code === 427 ? -1 : 1), from(n, code === 427 ? 1 : -1));
          to(n);
        } else return false;
        return true;
      },
      press: function () { if (count && o.press) o.press(at); },
      hold: function () { if (o.hold) o.hold(at); },
      shown: function () { return [top * columns, Math.min(count, (top + lines()) * columns)]; },
    };
    Object.defineProperty(list, 'at', { get: function () { return at; } });
    Object.defineProperty(list, 'count', { get: function () { return count; } });
    return list;
  }

  // What has the focus: a list, or something else with key(), press(), hold().

  var focused = null;
  function focus(what) {
    var before = focused;
    focused = what;
    if (before && before !== what) { if (before.blur) before.blur(); if (before.draw) before.draw(); }
    by('lists').classList.toggle('rails', what === rail);
    if (before !== what && (before === rail || what === rail) && built) shown().draw();
    if (what && what.draw) what.draw();
    if (built && settings) hinted();
  }

  // State

  var built = false, places = [], sides = [], rows = {}, series = '', covers = false, heads = {}, said = ['', '', '', '', '2000', '', ''];
  var settings = null, pages = [], page = 0, fetching = '', refreshing = false, stale = false, fresh = true, size = 1, colours = '', version = Starter.version, until = 0, newer = '', ready = '';
  var PLACES = [['search', 'Search'], ['live', 'Live'], ['movies', 'Movies'], ['series', 'Series'], ['recordings', 'Recordings'], ['settings', 'Settings']];

  // The channels are shown with their programmes along the time, so the guide stands where the list is otherwise.
  var timed = false, many = 0;
  function guiding() { return timed && !settings; }
  function shown() { return guiding() ? guide : list; }
  function here() { return shown().at; }
  function keyHere() { var r = !settings && rows[here()]; return r ? r.key : ''; }
  function shut() { return said[6] !== ''; }
  function playing() { return Player.isOpen; }
  // The player has the screen, and is not in the corner.
  function watching() { return Player.isOpen && !Player.small; }

  function row(s) {
    var f = fields(s);
    return { raw: s, key: f[0], number: f[1], title: f[2], beside: f[3], end: f[4], text: f[5], part: f[6] === '' ? -1 : f[6] / 1000, star: f[7] !== '', isNew: f[8] !== '', framed: f[9] !== '', logo: f[10].split('\n')[0], seek: f[10].split('\n')[1] || '', done: f[11] !== '', badge: f[12], keeps: f[13] !== '' };
  }

  // Rows are asked for in blocks, and drawn when they are there.
  var asking = {}, round = 0;
  var aged = {}; // those that are shown until they have come again
  // What a row shows, with the picture that was found for it: only the row that gets one is made anew.
  function sameRow(n) { var r = rows[n]; return settings ? 'setting' + Math.random() : (r ? r.raw + '\x1d' + (r.logo || r.seek ? pictureOf(r) : '') + (covers ? 'c' + coverWide : '') : '') + (heads[n] ? 'h' : ''); }
  function need(from, to) {
    if (settings) return;
    var first = -1, last = -1;
    for (var n = Math.max(0, from - 4); n < Math.min(many, to + 12); n++) if ((!rows[n] || aged[n]) && !asking[n]) { if (first < 0) first = n; last = n; }
    if (first < 0) return;
    for (n = first; n <= last; n++) asking[n] = true;
    var mine = round;
    Core.ask('rows', first, last + 1).then(function (s) {
      if (mine !== round) return;
      entries(s).forEach(function (r, i) { delete asking[first + i]; delete aged[first + i]; if (r) rows[first + i] = row(r); });
      if (!settings) shown().draw();
      if (first <= here() && here() <= last && built) moved(here(), true);
    });
  }
  function forget() { rows = {}; aged = {}; asking = {}; round++; }

  // Drawing

  var images = {};
  // `dead`: addresses that no longer have a picture. They are looked for once more.
  var pictured = {}, dead = {}, wants = [], looking = false;
  // Covers that the playlist lacks are looked for one at a time, those on the screen first.
  function seek() {
    if (looking || watching()) return;
    var what = wants.pop();
    if (!what) return;
    looking = true;
    if (wants.length > 40) wants.splice(0, wants.length - 40);
    Core.ask('find', what).then(function (link) {
      pictured[what] = link || '0';
      if (link === dead[what]) pictured[what] = '0';
      if (/^https?:/.test(link)) redraw();
      setTimeout(function () { looking = false; seek(); }, 150);
    });
  }
  // What was found in the last month is known at once.
  function lookUp(what) {
    pictured[what] = '0';
    Core.ask('found', what).then(function (link) {
      if (!link) { wants.push(what); setTimeout(seek, 300); return; }
      pictured[what] = link;
      if (link !== '0') redraw();
    });
  }
  var drawing = null;
  function redraw() { if (!drawing) drawing = setTimeout(function () { drawing = null; if (!settings && !watching()) shown().draw(); }, 30); }
  // Its own, unless that is gone, or else what was found elsewhere.
  function pictureOf(r) {
    if (r.logo && images[r.logo] !== 'no') return r.logo;
    var found = r.seek && pictured[r.seek];
    return found && found !== '0' && images[found] !== 'no' ? found : '';
  }
  // Pictures that a quick user passes by are not fetched: reading them is the slowest work there is for a TV.
  var keyAt = 0, later = [], laterTimer = null;
  function calm() {
    laterTimer = null;
    var left = keyAt + 180 - performance.now();
    if (left > 0) { laterTimer = setTimeout(calm, left + 5); return; }
    later.splice(0).forEach(function (i) { if (document.contains(i[0])) i[0].src = i[1]; });
  }
  function fetchPicture(i, link) {
    i.decoding = 'async';
    if (performance.now() - keyAt > 180) { i.src = link; return; }
    later.push([i, link]);
    if (later.length > 200) later = later.filter(function (l) { return document.contains(l[0]); });
    if (!laterTimer) laterTimer = setTimeout(calm, 185);
  }
  function picture(r) {
    var link = pictureOf(r), what = '';
    if (r.seek && (!r.logo || images[r.logo] === 'no')) {
      what = r.seek;
      if (!pictured[what]) lookUp(what);
    }
    var e = el('div', 'picture'), letter = (r.title.match(/[A-Za-z0-9\u00c0-\uffff]/) || [''])[0].toUpperCase();
    e.appendChild(el('span', '', letter));
    if (link) {
      var i = el('img');
      i.onload = function () { images[link] = 'yes'; e.classList.add('has'); e.firstChild.textContent = ''; };
      i.onerror = function () {
        images[link] = 'no';
        if (i.parentNode) e.removeChild(i);
        if (!what) { if (r.seek) redraw(); } else if (!dead[what]) { dead[what] = link; wants.push(what); setTimeout(seek, 300); }
      };
      // Those that were there before don't show the letter first.
      if (images[link] === 'yes') { e.classList.add('has'); e.firstChild.textContent = ''; }
      fetchPicture(i, link);
      e.appendChild(i);
    }
    return e;
  }
  function part(p) { var b = el('div', 'part'), i = el('i'); i.style.width = Math.max(0, Math.min(1, p)) * 100 + '%'; b.appendChild(i); return b; }

  function drawRow(n) {
    if (settings) return drawSetting(settings[n]);
    var r = rows[n], e;
    if (!r) return covers ? el('div', 'cover') : el('div', 'title');
    if (heads[n]) return el('div', 'head', '', el('span', '', r.title));
    if (covers) return drawCover(r);
    e = el('div', 'title');
    if (r.number || !r.framed) e.appendChild(el('span', 'number', r.number));
    if (r.framed) e.appendChild(picture(r));
    var first = el('div', 'first', '', el('b', '', r.title), r.beside ? el('i', '', r.beside) : el('i')), texts = el('div', 'texts', '', first);
    if (r.end) first.appendChild(el('u', r.isNew ? 'new' : '', r.end));
    if (r.text) texts.appendChild(el('div', 'below one', r.text));
    if (r.part >= 0) texts.appendChild(part(r.part));
    e.appendChild(texts);
    if (r.done) e.appendChild(icon('tick', 'done'));
    if (r.keeps) e.appendChild(icon('again', '', 'var(--muted)'));
    if (r.star) e.appendChild(icon('starFull', '', 'var(--accentLine)'));
    return e;
  }

  function drawCover(r) {
    var e = el('div', 'cover'), p = picture(r), high = Math.round(coverWide * 1.5);
    p.style.height = high + 'px';
    e.appendChild(p);
    if (r.star) e.appendChild(icon('starFull', 'star', 'var(--accentLine)'));
    if (r.done) e.appendChild(icon('tick', 'done')); else if (r.badge) e.appendChild(el('span', 'badge' + (r.isNew ? ' new' : ''), r.badge));
    if (r.part >= 0) { var b = part(r.part); b.style.top = high + 2 + 'px'; e.appendChild(b); }
    // The year stands below the title, unless there is something more important to say.
    var year = r.title.match(/\s*[\(\[](\d{4})[\)\]].*$/), name = year && year.index > 0 ? r.title.slice(0, year.index) : r.title;
    var says = r.end || (year ? year[1] : '');
    e.appendChild(el('div', 'name one', name));
    e.appendChild(el('div', 'says one' + (r.isNew ? ' new' : ''), [r.beside, says].filter(Boolean).join('  ·  ')));
    return e;
  }

  function drawSetting(s) {
    if (!s.name) return el('div', 'setting says', '', el('span', 'one', s.value));
    return el('div', 'setting', '', el('b', '', s.name), s.value ? el('i', '', s.value) : null);
  }

  // The lists on the screen

  var rail = List(by('rail'), {
    draw: function (n, on) {
      var e = el('div', 'place' + (rail.off(n) ? ' off' : ''), '', icon(PLACES[n][0]), el('span', '', PLACES[n][1]));
      if (n === SETTINGS && (newer || ready || ending())) e.appendChild(el('span', 'dot'));
      return e;
    },
    skip: function (n) { return rail.off(n); },
    moved: function (n) { if (n === SETTINGS) drop(); else soon(function () { go(n, false); }); },
    press: function (n) { go(n, true); },
    hold: function () { openMenu(null, -1); },
    edge: function (way) { if (way > 0) { if (rail.at === SETTINGS && !settings) go(SETTINGS, true); else now(function () { focus(places[0] === SEARCH && !settings && !list.count ? search : side); }); } },
  });
  // Recordings need what a web app on a TV can't do.
  rail.off = function (n) { return n === 4 || n < SETTINGS && places[n + 1] === 0; };

  var side = List(by('side'), {
    same: function (n) { return sides[n].raw || 'setting' + Math.random(); },
    draw: function (n) {
      var s = sides[n], e = el('div', 'entry', '', el('span', 'one', s.name));
      ends(e, s);
      if (s.news) e.appendChild(el('span', 'dot'));
      return e;
    },
    moved: function (n) { if (settings) openPage(n); else soon(function () { chooseSide(n, false); }, series ? 0 : 250); },
    press: function (n) { if (settings) focus(list); else chooseSide(n, true); },
    hold: function (n) { openMenu(null, settings ? -1 : n); },
    edge: function (way) { if (way < 0) focus(rail); else now(into); },
    // `above` and `below` are true if something is there.
    above: function () { if (asks) focus(askGroups); return !!asks; },
  });

  var list = List(by('list'), {
    draw: drawRow,
    same: sameRow,
    need: need,
    skip: function (n) { return settings ? !settings[n] || !settings[n].press : !!heads[n]; },
    press: function (n) {
      if (settings) return settings[n] && settings[n].press && settings[n].press();
      if (rows[n]) Core.ask('press', n, rows[n].key).then(act);
    },
    hold: function (n) {
      if (!settings) return openMenu(rows[n], -1);
      if (settings[n] && settings[n].more) hint(settings[n].more, 60000); else openMenu(null, -1);
    },
    edge: function (way) { if (way < 0) { if (!seeking) focus(side); } else if (!settings) tellAll(); },
    above: function () {
      if (seeking) focus(groups.count ? groups : ticks); else if (asks) focus(askTitles); else if (places[0] === SEARCH && !settings && !series) focus(search); else return false;
      return true;
    },
    moved: moved,
  });

  // The channels with their programmes along the time.
  var strayed = false;
  var guide = Timeline(by('guide'), {
    coming: function () { return fetching === 'TV guide'; },
    size: function () { return size; },
    focus: function () { return focused === guide; },
    ask: function (from, to, first, last) {
      need(first, last);
      return Core.ask('programmes', first, last, from, to).then(function (s) {
        return s.split('\x1e').map(function (row) {
          var f = row ? row.split('\x1f') : [], all = [];
          all.raw = row;
          for (var n = 0; n + 2 < f.length; n += 3) all.push({ title: f[n], start: +f[n + 1], stop: +f[n + 2] });
          return all;
        });
      });
    },
    title: function (n) { return rows[n] ? rows[n].title : ''; },
    same: sameRow,
    name: function (n) {
      var r = rows[n], e = el('div');
      if (!r) return e;
      if (r.number) e.appendChild(el('span', 'number', r.number));
      if (r.framed) e.appendChild(picture(r));
      e.appendChild(el('b', '', r.title));
      if (r.star) e.appendChild(icon('starFull', '', 'var(--accentLine)'));
      return e;
    },
    press: function (n, start) {
      var r = rows[n];
      if (!r) return;
      // What plays in the corner already gets the whole screen.
      if (Player.small && Player.play.key === r.key && start <= Date.now() / 1000) return toFront();
      if (start) Core.ask('pressProgramme', n, start).then(act); else Core.ask('press', n, r.key).then(act);
    },
    hold: function (n, start) { if (rows[n]) openMenu(rows[n], -1, start); },
    moved: function () { strayed = Player.small; picked = true; moved(guide.at, true); },
    edge: function () { focus(side); },
    held: function () { return repeats; },
    above: function () { if (asks) focus(askTitles); return !!asks; },
  });

  // The search that begins with what is open. `seeking` is what it shows, or null, and `asks` the name of the field
  // that opens it from the titles. `sought`: the open category was found by it, so Back leads to what it has found.
  var seeking = null, asks = '', sought = false, asker = null, foundFor = '';
  function ask(box, kind, keys) {
    var a = {
      draw: function () { box.classList.toggle('focus', focused === a); },
      press: function () { seekFrom(kind); },
      hold: function () { openMenu(null, -1); },
      key: function (code) { if (code !== UP && !(code in keys)) return false; if (!repeats && keys[code]) keys[code](); return true; },
    };
    return a;
  }
  var keysOfGroups = {}, keysOfTitles = {};
  keysOfGroups[DOWN] = function () { focus(side); };
  keysOfGroups[LEFT] = function () { focus(rail); };
  keysOfGroups[RIGHT] = function () { now(function () { if (asks) focus(askTitles); }); };
  // Above them is the other end of the list.
  keysOfGroups[UP] = function () { side.end(true); focus(side); };
  keysOfTitles[UP] = function () { shown().end(true); into(); };
  keysOfTitles[DOWN] = function () { into(); };
  keysOfTitles[LEFT] = function () { focus(askGroups); };
  keysOfTitles[RIGHT] = function () { if (many) tellAll(); };
  var askGroups = ask(by('askGroups'), true, keysOfGroups), askTitles = ask(by('askTitles'), false, keysOfTitles);

  var ticks = {
    at: 0,
    draw: function () {
      var e = empty(by('ticks')), where = false;
      if (!seeking) return;
      seeking.ticks.forEach(function (t, n) {
        if (!n) e.appendChild(el('i', '', 'Look for'));
        if (t.place && !where) { where = true; e.appendChild(el('i', '', 'Where')); }
        var box = el('div', 'box');
        if (t.on) box.appendChild(icon('tick'));
        e.appendChild(el('div', 'tick' + (t.on ? ' ticked' : '') + (focused === ticks && n === ticks.at ? ' focus' : ''), '', box, el('span', 'one', t.name)));
      });
    },
    key: function (code) {
      if (code === LEFT) ticks.at = Math.max(0, ticks.at - 1);
      else if (code === RIGHT) ticks.at = Math.min(seeking.ticks.length - 1, ticks.at + 1);
      else if (code === UP) { if (!repeats) focus(search); } else if (code === DOWN) { if (!repeats) now(toFound); } else return false;
      if (focused === ticks) ticks.draw();
      return true;
    },
    press: function () { var n = ticks.at; now(function () { update(function () { return Core.ask('seekTick', n).then(function () { return 0; }); }); }); },
  };
  var groups = List(by('groups'), {
    draw: function (n) {
      var g = seeking && seeking.groups[n], e = el('div', 'entry', '', el('span', 'one', g ? g.name : ''));
      if (g) ends(e, g);
      return e;
    },
    press: function (n) { update(function () { return Core.ask('seekOpen', n); }, into); },
    above: function () { focus(ticks); return true; },
    below: function () { if (list.count) focus(list); return !!list.count; },
  });
  function toFound() { focus(groups.count ? groups : list.count ? list : ticks); }

  // Opens it, from the categories or from the titles.
  function seekFrom(kind) {
    asker = focused;
    now(function () {
      rest();
      if (Player.isOpen && places[0] !== LIVE) Player.close();
      var at = here(), key = keyHere();
      update(function () { return Core.ask('seekFrom', kind, at, key).then(function () { return at; }); }, function () { ticks.at = 0; if (seeking) focus(search); });
    });
  }
  function endSeek() {
    drop();
    var to = asker === askGroups || asker === askTitles || asker === side ? asker : null;
    update(function () { return Core.ask('seekEnd'); }, function () { if (to) focus(to); else if (many) focus(shown()); else focus(side); });
  }
  function seekInfo(s) {
    var all = entries(s), f = fields(all[0] || ''), n = +f[5];
    asks = f[0];
    sought = !!f[1];
    var was = seeking;
    seeking = f.length < 3 ? null : {
      name: f[2], words: f[3], heading: f[4],
      ticks: all.slice(1, 1 + n).map(function (t) { var p = fields(t); return { name: p[0], on: !!p[1], place: !!p[2] }; }),
      groups: all.slice(1 + n).map(aside),
    };
    // What is being typed right now is newer than what the core has looked for.
    if (seeking && !was) search.input.value = seeking.words;
  }
  function showSeek() {
    var c = by('lists').classList, s = seeking, one = by('askTitles');
    c.toggle('asks', !!asks);
    c.toggle('seeks', !!s);
    c.toggle('founds', !!s && s.groups.length > 0);
    c.toggle('heads', !!s && !!s.heading);
    if (asks && !one.firstChild) { one.appendChild(icon('search')); one.appendChild(el('span', 'one')); by('askGroups').appendChild(icon('search')); by('askGroups').appendChild(el('span', 'one', 'Search categories')); }
    if (asks) one.lastChild.textContent = asks;
    search.input.placeholder = s ? 'Press OK to type or speak' : 'Search channels, movies and series';
    if (!s) return groups.fill(0, 0);
    by('title').textContent = '‹  ' + s.name;
    by('titlesHead').textContent = s.heading;
    ticks.draw();
    by('groups').style.height = Math.min(Math.ceil(s.groups.length / 4), s.heading ? 2 : 6) * 84 + 'px';
    groups.fill(s.groups.length, foundFor === s.words ? groups.at : 0, 4, 76, 8);
    foundFor = s.words;
  }

  // A field to type in. The TV's own keyboard opens with it.
  function field(input, o) {
    var typing = false;
    var f = {
      input: input,
      draw: function () { input.classList.toggle('focus', focused === f); },
      blur: function () { typing = false; input.blur(); },
      press: function () { typing = true; input.focus(); },
      hold: function () { if (o.hold) o.hold(); },
      key: function (code) {
        if (typing) {
          // Done or cancelled on the TV's keyboard.
          if (code === 65376 || code === 65385) { f.blur(); if (code === 65376 && o.done) o.done(); return true; }
          return code !== UP && code !== DOWN ? 'let' : (f.blur(), f.key(code));
        }
        return o.key ? o.key(code) : false;
      },
      enter: function () { if (!typing) return false; f.blur(); if (o.done) o.done(); return true; },
      typing: function () { return typing; },
    };
    input.addEventListener('focus', function () { typing = true; if (focused !== f) focus(f); });
    if (o.typed) input.addEventListener('input', function () { o.typed(input.value); });
    return f;
  }
  var finding = null;
  var search = field(by('search'), {
    typed: function (text) { clearTimeout(finding); finding = setTimeout(function () { find(text); }, 300); },
    // What was typed last is looked for before it goes on.
    done: function () { if (seeking) { clearTimeout(finding); update(function () { return Core.ask('seekWords', search.input.value).then(function () { return 0; }); }, toFound); } else if (list.count) focus(list); },
    key: function (code) {
      if (code === DOWN) { if (seeking) focus(ticks); else if (list.count) focus(list); } else if (code === LEFT) { if (!seeking) focus(side.count ? side : rail); } else return false;
      return true;
    },
  });
  function find(text) { if (places[0] !== SEARCH && !seeking) return; Core.ask(seeking ? 'seekWords' : 'search', text).then(function () { update(function () { return 0; }); }); }

  function hinted() {
    var s = focused === list && settings && settings[list.at];
    by('purpose').textContent = s ? s.help : '';
  }

  var waiting = null, looks = null, stays = null;
  function soon(what, ms) { clearTimeout(waiting && waiting.timer); waiting = { what: what, timer: setTimeout(function () { waiting = null; what(); }, ms === undefined ? 250 : ms) }; }
  function drop() { if (waiting) clearTimeout(waiting.timer); waiting = null; }
  // What waits is done first, so that the list is the one that was meant.
  function now(then) {
    var w = waiting;
    drop();
    if (!w) return then();
    w.what();
    Core.ask('now').then(function () { setTimeout(then, 0); });
  }

  function moved(n, same) {
    if (settings) return hinted();
    if (!same) picked = true;
    if (series && !same) Core.ask('sideAt', n).then(function (at) { if (+at >= 0 && series) side.choose(+at); });
    about(0);
    clearTimeout(looks);
    looks = setTimeout(function () {
      if (!built || !series || watching() || menu || !sides.some(function (s) { return s.news; })) return;
      var shown = list.shown();
      Core.ask('saw', shown[0], shown[1]);
      Core.ask('side').then(function (s) { if (!settings) { sides = entries(s).map(aside); side.draw(); } });
    }, 1500);
    clearTimeout(stays);
    stays = setTimeout(rest, 5000);
  }

  // An opened series tells about itself until another episode is chosen.
  var told = 0, picked = false;
  function tellAll() { var n = here(), r = rows[n]; if (r && !heads[n]) openAbout(series && !picked ? -1 : n, r.key, 0, null, guiding() ? guide.start : 0); }
  function about(times) {
    var n = here(), r = rows[n], mine = ++told, start = guiding() ? guide.start : 0;
    if (settings || seeking || !built || !r || said[2] === undefined || watching()) { if (!r || settings || seeking) empty(by('about')); return; }
    setTimeout(function () {
      if (mine !== told) return;
      (start ? Core.ask('programme', n, start) : Core.ask('about', series && !picked ? -1 : n, r.key)).then(function (s) {
        if (mine !== told || settings || seeking) return;
        var a = fields(s), e = empty(by('about'));
        if (fetching === 'TV guide' && /^The TV guide lists nothing/.test(a[2])) a[2] = 'A newer TV guide is on its way.';
        // The right arrow leads to all of it.
        e.appendChild(el('h1', '', '', a[2] ? el('small', '', 'More  ›') : null, el('span', '', a[0])));
        e.appendChild(el('div', 'facts', a[1]));
        if (a[4] !== '') e.appendChild(part(a[4] / 1000));
        if (a[2]) e.appendChild(el('p', '', a[2]));
        // It is fetched from the provider now.
        if (a[3] && times < 20) setTimeout(function () { if (mine === told) about(times + 1); }, 400);
      });
    }, times ? 0 : 120);
  }

  function aside(s) { var f = fields(s); return { raw: s, name: f[0], note: f[1], news: !!f[2], lock: ['', 'lock', 'lockOpen'][+f[3] || 0] }; }
  // What stands at the right end of a category: its number, and its lock if it has one.
  function ends(e, s) {
    if (s.note) e.appendChild(el('small', '', s.note));
    if (s.lock) e.appendChild(icon(s.lock, s.lock));
  }

  // Has the core do something, and shows the lists as they are then. `job` returns the chosen row, or a promise of it.
  function update(job, then) {
    return Promise.resolve(job()).then(function (at) {
      at = Math.max(0, +at || 0);
      return Promise.all([Core.ask('places'), Core.ask('side'), Core.ask('list', at), Core.ask('status'), Core.ask('seek')]).then(function (all) {
        if (!built) return;
        places = fields(all[0]).map(Number);
        said = fields(all[3]);
        if (said[5]) return locked(build);
        clearTimeout(quiet);
        if (said[1]) quiet = setTimeout(function () { said[1] = ''; status(); }, 12000);
        if (settings) return status();
        forget();
        sides = entries(all[1]).map(aside);
        var l = fields(all[2]);
        covers = !!l[1];
        if (series !== l[3]) picked = false;
        series = l[3];
        heads = {};
        if (l[4]) l[4].split(',').forEach(function (n) { heads[n] = true; });
        timed = !!l[5];
        seekInfo(all[4]);
        show(+l[0], at, +l[2]);
        if (then) then();
      });
    });
  }
  var quiet = null, coverWide = 200;

  function show(count, at, beside) {
    var finds = places[0] === SEARCH && !series;
    by('lists').classList.toggle('finds', finds);
    if (places[0] !== SEARCH && !seeking) search.input.value = '';
    by('heading').textContent = series ? 'Seasons' : '‹  ' + (places[0] === LIVE ? 'Live TV' : PLACES[places[0]][1]);
    by('title').textContent = series;
    showSeek();
    var name = (sides[beside] || {}).name, blank = !search.input.value.trim();
    by('empty').textContent = count ? '' :
      seeking ? (blank || seeking.groups.length ? '' : 'Nothing found. Tick more above to look further.') :
      shut() ? 'This category is locked. Press OK on its name and enter the PIN.' :
      finds ? (blank ? 'Press OK to type or speak.' : 'Nothing found.') :
      places[0] === LIVE ? (name === 'Favourites' ? 'No favourites yet. Hold OK on a channel to add it.' : 'No channels here.') :
      name === 'Favourites' ? 'No favourites yet. Hold OK on a title to add it.' :
      name === 'Continue' ? 'What you watch appears here.' :
      name === 'Watch next' ? 'Nothing here yet. Hold OK on a movie or an episode to add it.' : 'Nothing here.';
    if (!count || seeking) empty(by('about')); else if (!by('about').firstChild) by('about').appendChild(el('h1', '', '\u00a0'));
    by('purpose').textContent = '';
    // Whoever is on the way to another place or category goes on from there.
    rail.fill(PLACES.length, focused === rail && (waiting || rail.at === SETTINGS) ? rail.at : places[0], 1, 106 + 8, 8);
    side.fill(sides.length, waiting && focused === side ? side.at : beside, 1, Math.round(80 * size), 4);
    fillList(count, at);
    status();
    about(0);
  }

  function fillList(count, at) {
    many = count;
    // Whoever was in one of the two is in the other now.
    var one = guiding() ? list : guide;
    if (focused === one) focused = shown();
    if (before === one) before = shown();
    by('lists').classList.toggle('guiding', guiding());
    if (guiding()) { list.fill(0, 0); return guide.fill(count, at, guide.count === count); }
    guide.fill(0, 0);
    var room = by('list').clientWidth, columns = covers ? Math.max(2, Math.floor((room + 28) / (236 * size + 28))) : 1;
    coverWide = (room - 28 * (columns - 1)) / columns;
    // Somewhat smaller, if two rows with their names then fit below the field.
    if (covers && asks) for (var c = columns; c <= columns + 2; c++) {
      var w = (room - 28 * (c - 1)) / c;
      if (2 * (w * 1.5 + 96 * size + 8) <= by('list').clientHeight + 12) { columns = c; coverWide = w; break; }
    }
    list.fill(count, at, columns, covers ? Math.round(coverWide * 1.5 + 96 * size) : Math.round((series ? 96 : 112) * size), covers ? 8 : 4);
  }

  function status() {
    by('count').textContent = settings ? '' : said[0];
    by('note').textContent = says || said[1] || (fetching ? 'Refreshing the ' + fetching + '…' : '');
    by('state').textContent = said[2];
    by('clock').textContent = clock();
  }

  function into() {
    if (guiding() && !shut() && guide.count) return focus(guide);
    if (settings) return focus(list);
    if (shut()) return Core.ask('askPin').then(function () { question(here()); });
    if (seeking) return toFound();
    if (list.count) focus(list); else if (places[0] === SEARCH) focus(search);
  }

  function rest() {
    var key = keyHere();
    if (built && !settings && key) Core.ask('rest', here(), key);
  }

  function go(place, enter) {
    drop();
    rest();
    // Only the channels have the picture beside them.
    if (playing() && place !== LIVE) Player.close();
    if (place === SETTINGS) return openSettings();
    settings = null;
    update(function () { return Core.ask('go', place); }, function () { if (enter) into(); });
  }

  function chooseSide(n, enter) {
    drop();
    if (series) return Core.ask('chooseSide', n).then(function (at) { list.choose(+at); moved(+at, true); if (enter) focus(list); });
    update(function () { return Core.ask('chooseSide', n); }, function () { if (enter && (shut() || many)) into(); });
  }

  // Does what the core says is next: what, and with which row.
  function act(s) {
    if (!built) return;
    var f = fields(s), what = f[0], n = +f[1];
    // Another page takes the place of the picture.
    if (Player.isOpen && (what === 'opened' || what === 'settings' || what === 'anew' || what === 'signin')) Player.close();
    if (what === 'lists' || what === 'settings') share(5000);
    if (what === 'shut' && playing()) Player.close();
    if (what === 'lists' || what === 'shut') update(function () { return n; });
    else if (what === 'play' || what === 'begin') Core.ask('play', n, what === 'begin').then(function (s) { play(s, true); });
    else if (what === 'opened') update(function () { return n; }, function () { focus(list); if (!list.count) askEpisodes(); });
    else if (what === 'settings') { var at = list.at; colour().then(function () { openSettings(at); }); }
    else if (what === 'anew') begin();
    else if (what === 'carry') carry(n);
    else if (what === 'ask') question(n > 0 ? n : here());
    else if (what === 'menu') more(guiding() && guide.title || (rows[here()] || {}).text || 'Found', here());
    else if (what === 'ready') Core.ask('ready').then(function (s) { play(s); });
    else if (what === 'signin') signIn();
    else if (what) hint('Not available on this TV yet.', 5000);
  }

  function askEpisodes() {
    Core.ask('unknown').then(function (needed) {
      if (!needed || !built) return;
      by('empty').textContent = 'Loading the episodes…';
      var at = here();
      Core.ask('episodes').then(function (n) { if (built && !settings && !playing()) update(function () { return +n < 0 ? at : n; }, function () { focus(list); }); });
    });
  }

  function carry(from) {
    var at = from;
    update(here, function () {
      focus(side);
      side.choose(at);
      hint('Move it up or down, then press OK.', 60000);
      side.carry = function (way) {
        if (!way) {
          side.carry = null;
          unhint();
          return chooseSide(at, false);
        }
        Core.ask('carry', at, way > 0).then(function (n) { at = +n; return Core.ask('side'); }).then(function (s) { sides = entries(s).map(aside); side.fill(sides.length, at); });
      };
    });
  }

  // The menu that opens when OK is held

  var menu = null, before = null;
  function close() {
    if (!menu) return;
    var b = before;
    menu = before = null;
    by('over').className = '';
    empty(by('over'));
    focus(b || shown());
  }
  function over(what, content) {
    var b = menu ? before : focused;
    if (menu) { menu = null; empty(by('over')); }
    before = b;
    menu = what;
    by('over').appendChild(content);
    by('over').className = 'shown';
  }

  // `again` opens this menu once more, at a line of it. `from` is the one that led to the next menu, while a
  // line of it is carried out.
  var from = null;
  function showMenu(name, offers, ways, line, again) {
    var back = from, side = watching() ? Player.chosen(offers.some(function (o) { return o.name.length > 37; }) ? 1280 : 720) : -1;
    var all = [{ name: name }].concat(offers, offers.length && ways.length ? [{ name: '' }] : [], ways), box = el('div');
    var lines = List(box, {
      draw: function (n) {
        var o = all[n], e;
        if (!o.press) return el('div', o.name ? 'entry name' : 'rule', '', o.name ? el('span', 'one', o.name) : null);
        e = el('div', 'entry' + (o.on ? ' lit' : ''));
        if (o.icon) e.appendChild(icon(o.icon));
        e.appendChild(el('span', 'one', o.on && !o.icon ? '✓  ' + o.name : o.name));
        if (o.more) e.appendChild(icon('right', 'more'));
        return e;
      },
      skip: function (n) { return !all[n].press; },
      press: function (n) {
        close();
        from = again ? function () { again(n); } : back;
        all[n].press(from);
        from = null;
      },
      // Right goes where the arrow points, and left goes back.
      edge: function (way) {
        if (way > 0) { if (all[lines.at].more) lines.press(lines.at); else if (side < 0) close(); } else if (back) lines.behind(); else if (side >= 0) close();
      },
    });
    if (back) lines.behind = function () { close(); back(); };
    var e = el('div', 'menu' + (all.some(function (o) { return o.name.length > 37; }) ? ' wide' : ''), '', box);
    over(lines, e);
    // What is chosen from the buttons below the picture opens above the button, and the picture stays as it is.
    if (side >= 0) {
      e.classList.add('above');
      e.style.left = side + 'px';
      box.style.height = Math.min(780, all.length * 80) + 'px';
      by('over').className = 'shown clear';
    }
    var lit = -1;
    if (!offers.length || !ways.length) all.forEach(function (o, n) { if (lit < 0 && (o.on && o.icon !== 'starFull' || /^✓/.test(o.name))) lit = n; });
    lines.fill(all.length, line > 0 && line < all.length ? line : lit > 0 ? lit : 1, 1, 78, 2);
    focus(lines);
  }

  function offerEntries(s, at) {
    return entries(s).map(function (o, n) {
      var f = fields(o), whole = f[0], shape = whole[0] === '☆' ? 'star' : whole[0] === '★' ? 'starFull' : '', name = shape ? whole.slice(1).trim() : whole;
      return { name: name, icon: shape, on: shape === 'starFull', more: !!f[1], button: f[2], press: function () {
        var back = from;
        Core.ask('choose', n, at).then(function (then) {
          if (fields(then)[0] === 'menu') more(/^[+✓]  /.test(whole) ? 'Follow events like this' : name || 'Found', at, /^[+✓]  /.test(whole) ? n + 1 : 0, back);
          else act(then);
        });
      } };
    });
  }
  function more(name, at, line, back) {
    Core.ask('more').then(function (s) {
      from = back || null;
      showMenu(name, offerEntries(s, at), [], line || (/(^|\x1e)\+  /.test(s) ? 2 : 0));
      from = null;
    });
  }

  // `start` is that of a programme in the guide, and `p` what plays over the whole screen.
  function openMenu(r, sideRow, start, p, line) {
    if (menu) return;
    var at = here(), none = !r;
    (none && sideRow < 0 ? Promise.resolve('') : Core.ask('menu', none ? -1 : at, r ? r.key : '', sideRow >= 0 ? sideRow : '', start || '', !!p)).then(function (s) {
      var ways = [];
      PLACES.forEach(function (p, n) {
        if (!rail.off(n)) ways.push({ name: p[1], icon: p[0], on: settings ? n === SETTINGS : n === places[0], press: function () { if (playing() && (n || p)) Player.close(); rail.choose(n); go(n, true); } });
      });
      var also = none ? [] : [{ name: start ? 'About this programme' : 'About this title', press: function () { openAbout(at, r.key, 0, null, start); } }];
      if (!p && asks && !settings && (r || sideRow >= 0)) also.push({ name: 'Search here', press: function () { seekFrom(!r); } });
      if (playing()) also.push({ name: 'Stop playing', press: function () { Player.close(); } });
      if (p && Player.play !== p) return;
      // Under "More", below the picture: what has no button there, in few lines.
      if (p) return showMenu('More', [also[0]].concat(Player.rest(), offerEntries(s, at).filter(function (o) { return !o.button; }),
        p.live ? [{ name: 'Back to the last channel', press: Player.last }] : [],
        [{ name: 'Go to', more: true, press: function (back) { from = back; showMenu('Go to', ways, []); from = null; } },
          { name: 'Technical details', press: Player.technical }, { name: 'Stop playing', press: function () { Player.close(); } }]), [], line, function (n) { openMenu(r, sideRow, start, p, n); });
      showMenu(r ? r.title : (sides[sideRow] || {}).name || 'Menu', offerEntries(s, at).concat(also), ways, line, function (n) { openMenu(r, sideRow, start, p, n); });
    });
  }

  // A page of text over everything, which the arrows move.
  function textPage(kind) {
    var e = el('div', 'told' + (kind ? ' ' + kind : ''));
    var p = { key: function (code) { if (code === UP || code === DOWN) { e.scrollTop += code === UP ? -300 : 300; return true; } return false; }, press: close, el: e };
    var back = el('div');
    back.style.cssText = 'position:absolute;left:0;top:0;width:1920px;height:1080px;background:var(--bg)';
    back.appendChild(e);
    over(p, back);
    focus(p);
    return p;
  }
  function licences() {
    var p = textPage();
    p.el.style.fontSize = '27px';
    Starter.file('licences.txt', function (bytes) { if (menu === p && bytes) p.el.textContent = new TextDecoder().decode(bytes).replace(/\f/g, '\n\n'); });
  }
  function openAbout(at, key, times, p, start) {
    p = p || textPage();
    (start ? Core.ask('programme', at, start) : Core.ask('about', at, key)).then(function (s) {
      if (menu !== p) return;
      var a = fields(s), e = empty(p.el);
      e.appendChild(el('h1', '', a[0]));
      if (a[1]) e.appendChild(el('div', '', a[1])).style.color = 'var(--muted)';
      e.appendChild(el('div', '', '\n' + (a[2] || (a[3] ? 'Loading…' : 'No description.'))));
      if (a[3] && times < 20) setTimeout(function () { if (menu === p) openAbout(at, key, times + 1, p, start); }, 400);
    });
  }

  // What the user has to type

  // A column of fields and buttons, for the arrows.
  function form(parts) {
    var f = { at: 0 };
    function move(to) {
      if (to < 0 || to >= parts.length) return;
      if (parts[f.at].blur) parts[f.at].blur();
      f.at = to;
      f.draw();
    }
    f.draw = function () { parts.forEach(function (p, n) { p.el.classList.toggle('focus', focused === f && n === f.at); }); };
    f.blur = function () { parts.forEach(function (p) { if (p.blur) p.blur(); }); };
    f.typing = function () { return !!parts[f.at].typing && parts[f.at].typing(); };
    f.key = function (code) {
      var p = parts[f.at];
      if (p.field) {
        if (code === 65376 || code === 65385) { p.blur(); if (code === 65376) p.done(); return true; }
        if (p.typing() && code !== UP && code !== DOWN) return 'let';
      }
      if (code === UP || code === LEFT) move(f.at - 1); else if (code === DOWN || code === RIGHT) move(f.at + 1); else return false;
      return true;
    };
    f.press = function () { if (parts[f.at].press) parts[f.at].press(); };
    f.enter = function () { if (!f.typing()) return false; parts[f.at].blur(); parts[f.at].done(); return true; };
    f.next = function () { move(f.at + 1); };
    f.go = function (n) { f.at = n; };
    return f;
  }
  function typed(hintText, value, secret, digits, done) {
    var i = el('input'), typing = false;
    i.placeholder = hintText;
    i.value = value || '';
    i.type = secret ? 'password' : 'text';
    if (digits) i.setAttribute('inputmode', 'numeric');
    i.autocomplete = 'off';
    i.spellcheck = false;
    i.addEventListener('focus', function () { typing = true; });
    i.addEventListener('blur', function () { typing = false; });
    return { el: i, field: true, press: function () { i.focus(); }, blur: function () { i.blur(); }, typing: function () { return typing; }, done: done };
  }
  function button(name, main, press) { return { el: el('div', 'button' + (main ? ' main' : ''), name), press: press }; }

  // Asks what the core wants to know, and goes on with what it says then.
  // `first` may do something with what was typed, before the core gets it.
  function question(at, problem, then, first) {
    Core.ask('question').then(function (s) {
      var q = fields(s), names = q[4] ? q[4].split('\n') : [], was = q[5].split('\n'), card = el('div', 'card', '', el('h1', '', q[0]), q[1] ? el('p', '', q[1]) : null), f;
      var wrong = el('p', 'wrong', problem || '');
      function give() {
        var text = parts.filter(function (p) { return p.field; }).map(function (p) { return p.el.value; }).join('\n');
        var slow = setTimeout(function () { wrong.textContent = 'One moment…'; }, 500);
        (first ? first(text) : Promise.resolve()).then(function () { return Core.ask('answer', text, at); }).then(function (a) {
          clearTimeout(slow);
          var r = a.split('\x1f');
          if (r[0]) { wrong.textContent = r[0]; return; }
          if (menu === f) close();
          if (then) then(text); else act(r.slice(1).join('\x1f'));
        });
      }
      var parts = (names.length ? names : [(q[3] ? 's' : 't')]).map(function (n, i, all) {
        return typed(n.slice(1), was[i], n[0] === 's' || !!q[3], !!q[2], function () { if (i === all.length - 1) give(); else f.next(); });
      });
      if (q[6]) parts.push(button('Suggest a password', false, function () { parts[0].el.value = q[6]; f.next(); }));
      parts.push(button('OK', true, give));
      f = form(parts);
      parts.forEach(function (p, n) { if (n === parts.length - 1) card.appendChild(wrong); card.appendChild(p.el); });
      over(f, card);
      focus(f);
      f.press();
    });
  }

  // Goes on once the PIN was entered, if the whole app waits for it.
  var barred = false;
  function locked(then) {
    if (barred) return;
    barred = true;
    built = false;
    Starter.good();
    page_(el('div'));
    Core.ask('askPin').then(function () { question(0, '', function () { barred = false; then(); }); });
  }

  function page_(content) {
    var p = empty(by('page'));
    p.appendChild(content);
    p.className = 'shown';
  }
  function message(text) { page_(el('div', 'told', text)); focus({}); }

  // The first page

  // `at` is the field or button to begin with, if something went wrong there.
  function login(problem, was, can, at) {
    if (playing()) Player.close();
    built = false;
    Starter.good();
    was = was || ['', '', '', ''];
    var parts, f, e = el('div', 'form', '', el('h1', '', 'Your playlist'),
      el('p', '', 'IPanaTV is only a player and includes no channels. Your playlist is saved encrypted on this device and sent only to your provider.'));
    function done(n) { return function () { if (n < 3) f.next(); else f.go(4); f.draw(); }; }
    parts = [
      typed('Playlist link, or the server\'s address', was[0], false, false, done(0)),
      typed('Username, or the MAC address for a portal', was[1], false, false, done(1)),
      typed('Password (only with a username)', was[2], true, false, done(2)),
      typed('TV guide link (optional)', was[3], false, false, done(3)),
      button('Open', true, open),
    ];
    if (!can) parts.push(button('Get it from your phone', false, fromPhone), button('Get it from Google Drive', false, fromDrive));
    f = form(parts);
    f.cancel = can ? function () { build(); } : null;
    function open() {
      var all = parts.slice(0, 4).map(function (p) { return p.el.value.trim(); });
      message('Loading the playlist…');
      add(all, can);
    }
    parts.forEach(function (p) { e.appendChild(p.el); });
    if (!can) e.appendChild(el('p', '', 'Google Drive needs Backup and sync on another device of yours, with playlist logins included.'));
    e.appendChild(el('p', 'wrong', problem ? problem[0].toUpperCase() + problem.slice(1) + (/[.!?]$/.test(problem) ? '' : '.') : ''));
    page_(e);
    if (problem) f.go(at || 2);
    focus(f);
    if (!can && !problem) Core.ask('getting').then(function (on) { if (on && focused === f) signIn(); });
  }

  // Gets the playlists from what the user's other devices share.
  function fromDrive() {
    Core.ask('getShared').then(function (how) {
      if (how === '0') hint('Not available in this version.', 5000); else if (how === '1') signIn(); else fromThere();
    });
  }
  function fromThere() {
    message('Looking for your playlist…');
    (function look() {
      Core.ask('looked').then(function (said) {
        if (!said) return setTimeout(look, 300);
        login(said === 'ask' ? '' : said, null, false, 6);
        if (said === 'ask') question(0, '', function () { begin(true); }, function (password) {
          return Core.ask('locks', password).then(function (all) {
            return Promise.all(entries(all).map(function (l) { var f = fields(l); return derive(password, unhexed(f[0]), +f[1]); }));
          });
        });
      });
    })();
  }
  function add(all, can) {
    Core.ask('add', all[0], all[1], all[2], all[3]).then(function (wrong) {
      if (!wrong) return build();
      Core.elsewhere(function (changed) {
        // The core has begun again beside the screen, and now reaches the server.
        if (changed) { Core.after = function () { add(all, can); }; return Core.again(); }
        login(wrong, all, can);
      });
    });
  }

  // A backup that the app on a phone or PC in the same network holds ready. A number on its page tells where:
  // the last part of its address, and four digits that only it knows.
  function fromPhone() {
    var card = el('div', 'card', '', el('h1', '', 'Get it from your phone'),
      el('p', '', 'In IPanaTV on your phone, open Settings, Samsung TV, and choose “Send playlists and history”. Then enter the number that the phone shows. Both must be in the same Wi-Fi.'));
    var wrong = el('p', 'wrong'), f;
    var parts = [typed('Number from the phone', '', false, true, get), button('OK', true, get)];
    function get() {
      var n = parts[0].el.value.replace(/\D/g, '');
      if (n.length < 5) { wrong.textContent = 'The number has at least five digits.'; return; }
      wrong.textContent = '';
      var own = '';
      try { own = webapis.network.getIp(); } catch (e) { /* told below */ }
      if (!own) { wrong.textContent = 'The TV has no network. Connect it, then try again.'; return; }
      collect('http://' + own.replace(/\d+$/, '') + n.slice(0, -4) + ':', 8080, '/' + n.slice(-4) + '/IPanaTV.backup', function (bytes) {
        if (!bytes) { wrong.textContent = 'The phone could not be reached. Check the number, and that its page is still open.'; return; }
        close();
        askRestore(bytes, '');
      });
    }
    parts.forEach(function (p, n) { if (n) card.appendChild(wrong); card.appendChild(p.el); });
    f = form(parts);
    over(f, card);
    focus(f);
    f.press();
  }
  function askRestore(bytes, problem) { Core.ask('askRestore').then(function () { question(0, problem, function (password) { restore(bytes, password); }); }); }
  function collect(front, port, end, then) {
    var x = new XMLHttpRequest();
    x.open('GET', front + port + end);
    x.responseType = 'arraybuffer';
    x.timeout = 5000;
    function next() { if (port < 8099) collect(front, port + 1, end, then); else then(null); }
    x.onload = function () { if (x.status === 200) then(new Uint8Array(x.response)); else next(); };
    x.onerror = next;
    x.ontimeout = function () { then(null); };
    x.send();
  }
  function hexed(bytes) { return Array.prototype.map.call(bytes, function (b) { return (b < 16 ? '0' : '') + b.toString(16); }).join(''); }
  // Making a key out of the password is slow on purpose. The web engine does it many times faster than the core
  // can inside of it. If it can't, the core does it.
  function unlock(bytes, password) {
    // As `seal_with` writes it: a line of its own, the salt, and how often the password is worked through.
    var at = 17, salt = bytes.subarray(at, at + 16), rounds = bytes[at + 16] + bytes[at + 17] * 256 + bytes[at + 18] * 65536;
    if (bytes.length < 65 || !rounds || bytes[at + 19]) return Promise.resolve();
    return derive(password, salt, rounds);
  }
  function unhexed(s) { return new Uint8Array(s.match(/../g).map(function (b) { return parseInt(b, 16); })); }
  function derive(password, salt, rounds) {
    var subtle = window.crypto && window.crypto.subtle;
    if (!subtle) return Promise.resolve();
    return Promise.resolve().then(function () {
      return subtle.importKey('raw', new TextEncoder().encode(password), 'PBKDF2', false, ['deriveBits']);
    }).then(function (key) {
      return subtle.deriveBits({ name: 'PBKDF2', hash: 'SHA-256', salt: salt, iterations: rounds }, key, 256);
    }).then(function (key) {
      return Core.ask('know', password, hexed(salt), rounds, hexed(new Uint8Array(key)));
    }).catch(function () { /* the core makes it */ });
  }
  function restore(bytes, password) {
    var was = built;
    if (was) hint('Unlocking what your phone sent…', 60000); else message('Unlocking what your phone sent…');
    unlock(bytes, password).then(function () { return Core.ask('restore', hexed(bytes), keyHere()); }).then(function (s) {
      if (was) unhint();
      var f = fields(s);
      if (/^Wrong password/.test(f[0])) { if (!was) login(''); return askRestore(bytes, f[0] + '. Try again.'); }
      if (f[0]) return was ? hint(f[0], 10000) : login(f[0]);
      begin(true);
    });
  }

  // A code for the camera of a phone, with the white edge that it needs.
  function squares(canvas, all) {
    var wide = Math.round(Math.sqrt(all.length)), each = Math.max(1, Math.floor(300 / (wide + 8)));
    canvas.width = canvas.height = (wide + 8) * each;
    var c = canvas.getContext('2d');
    c.fillStyle = '#fff';
    c.fillRect(0, 0, canvas.width, canvas.height);
    c.fillStyle = '#000';
    for (var n = 0; n < all.length; n++) if (all[n] === '1') c.fillRect((n % wide + 4) * each, (Math.floor(n / wide) + 4) * each, each, each);
  }
  function signIn() {
    var p = textPage('sign');
    p.el.textContent = 'Getting a code from Google…';
    (function look() {
      if (menu !== p) return Core.ask('stopSigning');
      Core.ask('signing').then(function (s) {
        if (menu !== p) return;
        var f = fields(s);
        if (f[0] === 'code') {
          // Once: it stays the same until the sign-in ends.
          if (p.code === f[1]) return setTimeout(look, 1000);
          p.code = f[1];
          var e = empty(p.el), sign = e.appendChild(document.createElement('canvas'));
          Core.ask('qr', f[3]).then(function (all) { squares(sign, all); });
          e.appendChild(el('div', '', 'On your phone or PC, open'));
          e.appendChild(el('strong', '', f[2].replace(/^https:\/\/(www\.)?/, '')));
          e.appendChild(el('div', '', 'and enter'));
          e.appendChild(el('strong', '', f[1]));
          e.appendChild(el('div', '', '\nIPanaTV only sees its own encrypted files in your Google Drive. This page closes when you are done.'));
        } else if (f[0] === 'failed') {
          p.el.textContent = 'Google sign-in failed: ' + f[1] + '\n\nPress Back, and try again.';
          return;
        } else if (f[0] === 'done') { close(); if (!built) return fromThere(); openSettings(here()); share(0); return; }
        setTimeout(look, 1000);
      });
    })();
  }

  // Settings

  function openSettings(at, still) {
    Promise.all([Core.ask('settings'), Core.ask('status')]).then(function (all) {
      if (!built) return;
      var s = fields(all[1]), found = [], first = !settings;
      said[1] = s[1];
      said[2] = s[2];
      said[7] = s[7];
      var extra = {
        'Playlists': [
          { name: 'Refresh playlist and TV guide now', press: function () { refresh(false, true); } },
          { name: 'Change or add a playlist', press: function () { login('', null, true); } },
          s[3] ? { name: 'Use the next playlist', press: function () { message('Opening the playlist…'); Core.ask('other').then(function (e) { if (e) login(e, null, true); else build(); }); } } : null,
          { name: 'Remove this playlist', press: function () { Core.ask('removal').then(function (m) { showMenu('Remove this playlist?', offerEntries(m, 0), []); }); } },
        ],
        'Playback': [{ name: 'Small picture beside the guide', value: cornered() ? 'On' : 'Off', help: 'Turn it off if it stays black on this TV. Back then closes the channel.', press: function () {
          localStorage.setItem('corner', cornered() ? 'off' : 'on');
          openSettings(here(), true);
        } }],
        'Backup and sync': [{ name: 'Get playlists and history from your phone', help: 'Adds what IPanaTV on your phone has. Nothing on the TV is lost.', press: fromPhone }],
        'About': [
          { name: 'Open source licences', press: licences },
          ready ? { name: 'Update to IPanaTV ' + ready, help: 'Closes the app and opens the new version. Without this you get it the next time.', press: useUpdate } : null,
          newer ? { name: 'IPanaTV ' + newer + ' is here', help: 'Install it with IPanaTV on your phone or computer, as the first time.', press: function () {} } : null,
          until ? { name: '', value: 'This installation works until ' + new Date(until * 1000).toLocaleDateString() + (ending() ? '. Renew it with IPanaTV on your phone or computer.' : '') } : null,
          Starter.refused ? { name: '', value: 'IPanaTV ' + Starter.refused.version + ' did not start on this TV (' + Starter.refused.why + '), so ' + version + ' goes on. Nothing is lost.' } : null,
          unable ? { name: '', value: 'This TV can\'t update IPanaTV by itself (' + unable + '). Your phone does it.' } : null,
          { name: '', value: ['IPanaTV ' + version + (version !== Starter.installed ? ' (updated by itself, your phone or computer installed ' + Starter.installed + ')' : ''), model(), 'engine ' + (navigator.userAgent.match(/Chrom\w*\/(\d+)/) || ['', '?'])[1] + ' ' + Core.where()].join('  ·  ') },
          opening[0] ? { name: '', value: opening[0] } : null,
          opening[1] ? { name: '', value: opening[1] } : null,
          opening[2] ? { name: '', value: opening[2] } : null,
          pace.length ? { name: '', value: paceNow() } : null,
          unguided ? { name: '', value: unguided } : null,
          unsaved || Safe.trouble() ? { name: '', value: [unsaved, Safe.trouble()].filter(Boolean).join('  ·  ') } : null,
        ],
      };
      entries(all[0]).forEach(function (e, n) {
        var f = fields(e);
        if (f.length < 2) found.push({ name: f[0], lines: [] });
        // What this app can't do comes without a name and a value.
        else if (f[0] || f[1]) found[found.length - 1].lines.push(f[0] ? { name: f[0], value: f[1], help: f[2] + (f[3] ? ' Hold OK for more.' : ''), more: f[3], press: function () { change(n); } } : { name: '', value: f[1] });
      });
      pages = found.map(function (p) { p.lines = p.lines.concat((extra[p.name] || []).filter(Boolean)); return p; }).filter(function (p) { return p.lines.length; });
      sides = pages.map(function (p) { return { name: p.name, note: '', news: p.name === 'About' && (!!newer || !!ready || ending()) }; });
      by('lists').classList.remove('finds');
      ['guiding', 'asks', 'seeks', 'founds', 'heads'].forEach(function (c) { by('lists').classList.remove(c); });
      seeking = null;
      asks = '';
      if (focused === guide) focused = list;
      empty(by('about'));
      by('empty').textContent = '';
      by('heading').textContent = '‹  Settings';
      series = '';
      page = Math.min(page, pages.length - 1);
      settings = pages[page].lines;
      rail.choose(SETTINGS);
      side.fill(pages.length, page, 1, Math.round(80 * size), 4);
      openPage(page, at);
      status();
      if (!still && !menu) focus(first ? side : list);
    });
  }
  function openPage(n, at) {
    page = n;
    by('title').textContent = pages[n].name;
    settings = pages[n].lines;
    by('purpose').textContent = '\u00a0';
    list.fill(settings.length, at || 0, 1, Math.round(88 * size), 4);
    hinted();
  }
  function change(n) {
    Core.ask('change', n).then(function (then) {
      if (fields(then)[0] === 'settings') { colour(); openSettings(here()); share(700); } else act(then);
    });
  }
  function model() { try { return webapis.productinfo.getRealModel() + ', Tizen ' + tizen.systeminfo.getCapability('http://tizen.org/feature/platform.version'); } catch (e) { return ''; } }

  function colour() {
    return Core.ask('colours').then(function (s) {
      var changed = s !== colours, c = fields(s), root = document.documentElement.style;
      colours = s;
      ['bg', 'panel', 'raised', 'line', 'text', 'muted', 'accent', 'accentLine', 'ink', 'alert', 'onPicture', 'soft'].forEach(function (name, n) { root.setProperty('--' + name, c[n]); around.colours[name] = c[n]; });
      size = c[12] / 100;
      root.setProperty('--size', size);
      return changed;
    });
  }

  // Refreshing, and what is shared with other devices

  function background(starting) {
    if (playing() && !starting || refreshing) return;
    refreshing = true;
    (starting ? Core.ask('guide', '0') : Promise.resolve('')).then(function () { return Core.ask('due', starting); }).then(function (due) {
      refreshing = false;
      if (starting) withGuide();
      if (due && !playing()) refresh(true); else guideAndNames(starting);
    });
  }
  // The saved guide is open now: the channels are shown along the time. An open menu stays.
  function withGuide() {
    if (!built || settings || playing() || guiding()) return;
    if (menu || side.carry) setTimeout(withGuide, 1000); else update(here);
  }
  // The TV guide was asked for while something played. It is made up for when nothing plays any more.
  var owed = false, unguided = '';
  function guideAndNames(starting, asked) {
    if (playing() && asked) owed = true;
    if (playing() || refreshing) return;
    refreshing = true;
    Core.ask('guideDue', starting).then(function (due) {
      if (!due && !asked) { refreshing = false; return nameSeries(); }
      fetching = 'TV guide';
      if (guiding()) again(); else status();
      return Core.ask('guide', '1').then(function (problem) {
        refreshing = false;
        fetching = '';
        unguided = problem ? 'TV guide not refreshed: ' + problem + ' (' + clock(Date.now() / 1000) + ')' : '';
        if (problem && asked) Core.ask('tell', 'Couldn\'t refresh the TV guide: ' + problem + '. The last copy is still used.');
        if (built && !settings && !playing()) update(here); else if (built) status();
        nameSeries();
      });
    });
  }
  // Some playlists don't tell the names of series, but the provider's own lists do.
  function nameSeries() {
    if (playing() || refreshing || !built) return;
    refreshing = true;
    Core.ask('findNames', keyHere()).then(function (n) {
      refreshing = false;
      if (+n >= 0) named();
    });
  }
  function named() {
    if (!built || settings || playing()) return;
    if (menu) return void setTimeout(named, 2000);
    // The chosen one keeps its place, unless its series has a name now.
    var key = keyHere();
    update(function () { return Core.ask('rowOf', key).then(function (n) { return +n < 0 ? here() : n; }); });
  }
  function refresh(more, asked) {
    if (refreshing) return;
    refreshing = true;
    fetching = 'playlist';
    status();
    Core.ask('fetch').then(function (problem) {
      refreshing = false;
      fetching = '';
      if (!built) return;
      if (problem) update(here); else takeWhenFree();
      if (more || asked) guideAndNames(false, asked);
    });
  }
  // An open menu stays, and so does what is being moved. The newer playlist waits for that.
  function takeWhenFree() {
    if (!built) return;
    if (playing()) stale = true; else if (menu || side.carry) setTimeout(takeWhenFree, 1000); else takeNewer();
  }
  function takeNewer() {
    var at = here();
    close();
    update(function () { return Core.ask('take', keyHere()).then(function (n) { return +n < 0 ? at : n; }); });
  }
  // The rows may say something new, though they are the same.
  function again() { for (var n in rows) aged[n] = true; asking = {}; round++; if (guiding()) guide.again(); else list.draw(); status(); }

  var sharing = null, shared = false;
  function share(ms) { clearTimeout(sharing); sharing = setTimeout(shareNow, ms); }
  function shareNow() {
    if (!built || playing()) return;
    // What a menu offers must not change under it.
    if (menu || side.carry || search.typing()) return share(3000);
    Core.ask('sync', keyHere()).then(function (s) {
      var f = fields(s), busy = !!f[0], what = +f[1], at = +f[2];
      if (!built) return;
      if (what > 0) colour().then(function () { if (!settings && !playing()) update(function () { return at; }); });
      if (settings && (what > 0 || shared !== busy)) openSettings(here(), true);
      shared = busy;
      if (busy) share(700);
    });
  }

  // Newer versions. The app fetches them by itself, never while something plays, and they start the next time
  // it is opened (`starter.js`). Only when that can't be, the phone has to install them.
  var due = 0, getting = null;
  function lookForUpdate() {
    if (!built || playing() || getting || !said[7] || Date.now() < due) return;
    due = Date.now() + 12 * 3600000;
    var x = new XMLHttpRequest();
    x.open('GET', 'https://raw.githubusercontent.com/mattira-elkjop/IPanaTV/main/tizen/latest.json');
    x.timeout = 30000;
    x.onerror = x.ontimeout = function () { due = Date.now() + 3600000; };
    x.onload = function () {
      var j = null;
      try { j = JSON.parse(x.responseText); } catch (e) { return; }
      var a = String(j.version).split('.').map(Number), b = version.split('.').map(Number), it = j.update;
      if (!((a[0] - b[0] || a[1] - b[1] || a[2] - b[2]) > 0) || ready === j.version) return;
      if (!it || it.needs > Starter.number) return byPhone(j.version);
      Starter.has(j.version).then(function (there) {
        if (there === 'here') return isReady(j.version);
        // It did not come up on this TV. The next one may.
        if (there) return;
        return Starter.able().then(function (why) { if (why) byPhone(j.version); else fetchUpdate(j.version, it); });
      });
    };
    x.send();
  }
  function newsHere() { rail.draw(); if (settings && !menu) openSettings(here(), true); }
  function byPhone(v) {
    if (newer === v) return;
    newer = v;
    newsHere();
    if (!playing()) hint('IPanaTV ' + v + ' is here. Install it with IPanaTV on your phone or computer, as the first time.', 10000);
  }
  function isReady(v) {
    ready = v;
    newer = '';
    newsHere();
    if (!playing()) hint('IPanaTV ' + v + ' is ready. You get it the next time you open the app.', 10000);
  }
  function fetchUpdate(v, it) {
    if (playing() || getting) { due = 0; return; }
    var x = getting = new XMLHttpRequest();
    x.open('GET', it.link);
    x.responseType = 'arraybuffer';
    x.timeout = 600000;
    x.onprogress = function (e) { if (e.loaded > it.size) x.abort(); };
    // Again in an hour, or as soon as nothing plays any more.
    x.onerror = x.ontimeout = x.onabort = function () { getting = null; due = playing() ? 0 : Date.now() + 3600000; };
    x.onload = function () {
      if (x.status !== 200 || !x.response || x.response.byteLength !== it.size) return x.onerror();
      var bytes = new Uint8Array(x.response);
      crypto.subtle.digest('SHA-256', bytes).then(function (sum) {
        if (hexed(new Uint8Array(sum)) !== it.sha256) throw new Error('damaged');
        return Starter.keep(bytes, v);
      }).then(function () { getting = null; isReady(v); }).catch(function () { getting = null; });
    };
    x.send();
  }
  function useUpdate() {
    message('Opening IPanaTV ' + ready + '…');
    rest();
    Safe.now();
    setTimeout(function () { location.reload(); }, 500);
  }
  var unable = '';
  function ending() { return until > 0 && until - Date.now() / 1000 < 31 * 86400; }

  // Playing

  var around = {
    colours: {},
    buffer: 2000,
    record: function (p, position, length) { Core.ask('record', p.key, p.title, p.live, Math.round(position), Math.round(length)); },
    prefer: function (subtitle, language) { Core.ask('prefer', subtitle, language); },
    step: function (p, forward) { return Core.ask('step', p.key, forward).then(played); },
    beside: function (p, forward) { return Core.ask('beside', p.key, forward).then(played); },
    lastChannel: function () { return Core.ask('lastChannel').then(played); },
    onNow: function (key) { return Core.ask('onNow', key).then(function (s) { var a = fields(s); return { title: a[0], facts: a[1], text: a[2], part: a[4] === '' ? null : a[4] / 1000 }; }); },
    source: function (key, url) { return Core.ask('source', key, url); },
    says: function (text) { if (says !== text) { says = text; status(); } },
    flow: function (what, position, ahead) { return Core.ask('flow', what, Math.round(position || 0), ahead || 0); },
    lighter: function (key) { return Core.ask('lighter', key).then(function (s) { var f = s ? s.split('\x1f') : [], all = []; for (var n = 0; n + 1 < f.length; n += 2) all.push({ key: f[n], name: f[n + 1] }); return all; }); },
    replayAt: function (key, at, to) { return Core.ask('replayAt', key, Math.round(at), Math.round(to)).then(function (s) { var f = fields(s); return s ? { url: f[0], from: +f[1] } : null; }); },
    aired: function (key, at) { return Core.ask('aired', key, at).then(function (s) { var f = fields(s); return s ? { note: f[0], most: +f[1], channel: f[2] } : null; }); },
    replayed: function (key, played) { Core.ask('replayed', key, played); },
    channel: function (key) { Core.ask('playChannel', key).then(function (s) { if (s && playing()) play(s); }); },
    menu: function (p) { openMenu({ key: p.key, title: p.title }, -1, 0, p); },
    asking: function () { return !!menu; },
    icon: icon,
    buttons: function (p) { return Core.ask('buttons', here(), p.key).then(function (s) { var all = {}; entries(s).forEach(function (e) { var f = fields(e); all[f[0]] = f[1]; }); return all; }); },
    pressButton: function (p, button, name) {
      var at = here();
      Core.ask('pressButton', at, p.key, button).then(function (then) { if (fields(then)[0] === 'menu') more(name, at); else act(then); Player.refresh(); });
    },
    back: function (p) { if (guiding() && p.live && cornered()) toBack(); else Player.close(); },
    channels: function (p) { if (guiding() && cornered()) toBack(); else channels(p); },
    closed: function (p) {
      var at = here(), load = stale;
      stale = strayed = false;
      says = '';
      by('lists').style.display = '';
      Safe.now();
      update(function () {
        return (load ? Core.ask('take', p ? p.key : '') : Promise.resolve()).then(function () { return p ? Core.ask('played', p.key, at) : at; });
      }, function () { focus(settings ? list : focused === list || focused === guide || !focused ? shown() : focused); });
      share(2000);
      // What made way for it goes on.
      setTimeout(function () { if (owed && built && !playing()) { owed = false; guideAndNames(false, true); } else nameSeries(); }, 3000);
    },
  };
  function played(s) {
    if (!s) return null;
    var f = fields(s);
    return { row: +f[0], key: f[1], title: f[2], live: !!f[3], start: +f[4], length: +f[5], url: f[6], next: f[7], earlier: !!f[8], autoNext: !!f[9], audio: f[10], subtitle: f[11], agent: f[12], from: +f[13] || 0, past: f[13] !== '' && f[13] !== undefined };
  }
  var says = '';
  // From the guide to the picture and back. What plays goes on.
  function toFront() {
    by('lists').style.display = 'none';
    unhint();
    Player.box(false);
    strayed = false;
  }
  function toBack() {
    var p = Player.play;
    close();
    by('lists').style.display = '';
    Player.box(true);
    if (p.row < guide.count && rows[p.row] && rows[p.row].key === p.key) guide.choose(p.row);
    guide.toNow();
    strayed = false;
    focus(guide);
    again();
    about(0);
  }

  // The channels of the list over the picture, with what the chosen one shows and what comes there.
  function channels(p) {
    if (menu || settings || covers || series || !many) return;
    var box = el('div', 'channels'), all = el('div', 'all'), head = el('div'), times = el('div', 'times'), coming = [], turn = 0, resting = null;
    box.appendChild(all);
    box.appendChild(el('div', 'shows', '', head, times));
    function tell(row, start, times) {
      var mine = times ? turn : ++turn, now = Math.floor(Date.now() / 1000);
      clearTimeout(resting);
      // Once the remote control rests, because holding a key passes many.
      resting = setTimeout(function () {
        Promise.all([start ? Core.ask('programme', row, start) : Core.ask('about', row, ''), start ? null : Core.ask('programmes', row, row + 1, now, now + 2 * 86400)]).then(function (got) {
          if (mine !== turn || menu !== left && menu !== right) return;
          var a = fields(got[0]);
          if (got[1] !== null) {
            var f = got[1] ? got[1].split('\x1f') : [];
            coming = [];
            for (var n = 0; n + 2 < f.length; n += 3) coming.push({ title: f[n], start: +f[n + 1], stop: +f[n + 2] });
            right.fill(coming.length, 0, 1, 72, 2);
          }
          empty(head);
          head.appendChild(el('h1', 'one', a[0]));
          head.appendChild(el('div', 'facts one', a[1]));
          if (a[4] !== '') head.appendChild(part(a[4] / 1000));
          // What comes next is in the list below.
          var text = coming.length ? a[2].split(/\n*Next\n/)[0] : a[2];
          if (text) head.appendChild(el('p', '', text));
          if (coming.length) head.appendChild(el('h2', '', '', focused === left ? el('small', '', 'Right goes there') : null, el('span', '', 'Programmes')));
          if (a[3] && times < 20) tell(row, start, times + 1);
        });
      }, times ? 400 : 150);
    }
    function pressed(n) {
      var r = rows[n];
      close();
      if (r) Core.ask('press', n, r.key).then(act);
    }
    var left = List(all, {
      draw: drawRow,
      need: need,
      skip: function (n) { return !!heads[n]; },
      press: pressed,
      hold: function (n) { var r = rows[n]; close(); if (r) { list.choose(n); openMenu(r, -1); } },
      moved: function (n) { tell(n, 0, 0); },
      edge: function (way) { if (way > 0) { if (coming.length) turnTo(right); else close(); } },
    });
    var right = List(times, {
      draw: function (n) {
        var c = coming[n], now = Date.now() / 1000, d = new Date(c.start * 1000), other = d.toDateString() !== new Date().toDateString();
        return el('div', 'time', '', el('small', '', c.start <= now && now < c.stop ? 'Now' : (other ? ['Sun', 'Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat'][d.getDay()] + ' ' : '') + clock(c.start)), el('span', 'one', c.title));
      },
      press: function (n) {
        var at = left.at, c = coming[n];
        if (!c || c.start <= Date.now() / 1000) return pressed(at);
        // It is still to come: what can be done about it.
        close();
        Core.ask('menu', at, '', '', c.start).then(function (s) { showMenu(c.title, offerEntries(s, at), []); });
      },
      moved: function (n) { tell(left.at, coming[n].start, 0); },
      edge: function (way) { if (way < 0) turnTo(left); },
    });
    function turnTo(what) { menu = what; focus(what); tell(left.at, what === right ? coming[right.at].start : 0, 0); }
    over(left, box);
    left.fill(many, Math.min(p.row, many - 1), 1, Math.round(112 * size), 4);
    focus(left);
    tell(left.at, 0, 0);
  }

  // `chosen`: in the list or the guide that is shown.
  function cornered() { return localStorage.getItem('corner') !== 'off'; }
  function play(s, chosen) {
    var p = played(s);
    if (!p) return update(here);
    if (!p.url) return more('Choose', here());
    // The stream comes first.
    if (getting) { getting.abort(); due = 0; }
    around.buffer = +said[4] || 2000;
    list.choose(p.row);
    // From the guide it starts in the corner, and OK once more gives it the screen.
    var corner = !!chosen && guiding() && p.live && !watching() && cornered();
    if (!corner) by('lists').style.display = 'none';
    unhint();
    Player.open(p, around, corner);
    if (!corner) toFront();
  }

  // Beginning

  // `anew`: the playlist has only just come, and has to be fetched from the provider.
  function begin(anew) {
    built = false;
    Core.ask('start', '/data', country()).then(function (s) {
      if (s === '2') return message('What is saved can\'t be opened right now. Turn the TV off and on again, then open IPanaTV.');
      Core.ask('status').then(function (all) {
        said = fields(all);
        Starter.well();
        colour();
        if (s === '0') return login('');
        function load() {
          message(anew ? 'Downloading the playlist from your provider…' : 'Opening the playlist…');
          var from = performance.now();
          Core.ask('load', '').then(function (wrong) {
            // About tells what a slow start was spent on.
            var s = function (ms) { return (ms / 1000).toFixed(1); }, now = performance.now(), took = Core.took || [0, 0], before = localStorage.getItem('opened');
            var told = 'Opened in ' + s(now) + ' s: app ' + s(loaded) + ', saved data ' + s(took[0]) + ', core ' + s(took[1]) + ', playlist ' + s(now - from) + (Core.waited ? ', of it from the provider ' + s(Core.waited) : '') + ' (' + version + ')';
            localStorage.setItem('opened', told);
            opening = [told, (before || '').replace('Opened', 'Before that, it opened')];
            Core.ask('laps').then(function (l) { if (l) opening.splice(1, 0, 'Of the playlist: ' + l); });
            if (wrong) login(wrong, null, false); else build();
          });
        }
        if (said[5]) locked(load); else load();
      });
    });
  }
  function country() { try { return (navigator.language.split('-')[1] || '').toUpperCase(); } catch (e) { return ''; } }

  function build() {
    colour().then(function () {
      built = true;
      settings = null;
      empty(by('page'));
      by('page').className = '';
      by('empty').textContent = 'Opening…';
      focus(list);
      update(function () { return Core.ask('resume'); }, function () {
        into();
        var first = fresh;
        fresh = false;
        (first ? Core.ask('firstChannel') : Promise.resolve('')).then(function (s) {
          Starter.good();
          if (s && built && !playing()) play(s);
          background(true);
        });
      });
      share(3000);
    });
  }

  setInterval(function () {
    if (!built) return;
    status();
    lookForUpdate();
    if (!watching() && !settings && places[0] === LIVE && !menu) again();
    background(false);
    share(0);
    if (!menu && !side.carry) Core.ask('reminder').then(function (s) {
      if (!s || !built || menu) return;
      var r = fields(s);
      showMenu(clock(+r[3]) + '  ' + r[2], [{ name: 'Watch ' + r[1], press: function () { Core.ask('playChannel', r[0]).then(function (s) { if (s) play(s); }); } }, { name: 'Not now', press: function () {} }], []);
    });
  }, 60000);
  setTimeout(function () {
    Starter.able().then(function (why) { unable = why; });
    lookForUpdate();
    // Told once.
    var not = Starter.refused && Starter.refused.version;
    if (!not || localStorage.getItem('refused') === not) return;
    localStorage.setItem('refused', not);
    if (!playing()) hint('IPanaTV ' + not + ' did not start on this TV, so ' + version + ' goes on. Nothing is lost.', 15000);
  }, 15000);

  var unsaved = '', opening = [], loaded = performance.now();
  var hinting = null;
  function unhint() { by('hint').className = ''; clearTimeout(hinting); }
  function hint(text, time) { by('hint').textContent = text; by('hint').className = 'shown'; clearTimeout(hinting); hinting = setTimeout(unhint, time); }

  Core.ready = function (restored) {
    var after = Core.after;
    Core.after = null;
    if (restored) setTimeout(function () { hint('Your watch history and settings were brought back from their second copy.', 10000); }, 3000);
    if (after) Core.ask('start', '/data', country()).then(after); else begin();
  };
  Core.news = function () { /* descriptions ask again by themselves */ };
  // It is tried again by itself, and the second copy has it. So the user only hears of it if that goes on.
  Core.unsaved = function (u) {
    if (u.why) unsaved = (u.large ? 'Not saved: ' : 'History not saved: ') + u.why + ' (' + clock(Date.now() / 1000) + ')';
    if (u.times !== 3) return;
    Safe.now();
    hint((u.full ? 'The TV has no room left for IPanaTV. ' : 'The TV could not save your watch history. ') +
      (Safe.trouble() ? (u.full ? 'Remove an app' : 'Turn the TV off and on') + ', or new history may be lost.' : 'A second copy has it, so nothing is lost.'), 15000);
  };
  // `own`: something in the app went wrong, and not in the TV.
  Core.broken = function (why, again, own) {
    built = false;
    if (playing()) Player.close();
    if (again) return Core.start();
    if (own && Starter.failed(why)) return;
    if (!own) Starter.well();
    message('IPanaTV had to stop. Your watch history is saved. Close the app and open it again.\n\n' + why);
  };

  // The remote control. OK that is held opens the menu, so it does its work when it is let go of.

  var held = null, gone = false, left = 0;
  function press() { if (watching() && !menu) Player.key(OK); else if (focused && focused.press) focused.press(); }

  // The number of a channel, typed with the remote control.
  var digits = '', numbered = -1, tune = null;
  function digit(code) {
    var d = code >= 48 && code <= 57 ? code - 48 : code >= 96 && code <= 105 ? code - 96 : -1;
    if (d < 0 || !built || menu || focused && focused.typing && focused.typing() || (watching() ? !Player.play.live && !Player.play.past : settings || covers || !many)) return false;
    var all = digits = (digits + d).slice(-5);
    clearTimeout(tune);
    Core.ask('number', +all).then(function (s) {
      if (all !== digits) return;
      var f = fields(s);
      numbered = s ? +f[0] : -1;
      by('number').textContent = all + (s ? '   ' + f[1] : '');
      by('number').className = 'shown';
      tune = setTimeout(toNumber, 1600);
    });
    return true;
  }
  function toNumber() {
    clearTimeout(tune);
    var n = numbered;
    digits = '';
    numbered = -1;
    by('number').className = '';
    if (n < 0 || !built) return;
    if (watching()) return Core.ask('play', n).then(function (s) { if (s && playing()) play(s); });
    if (guiding()) guide.choose(n); else { list.choose(n); moved(n); }
    focus(shown());
  }
  // How long the last keys took to show, and which question kept the core busy the longest. About tells it, because
  // only the TV itself knows how fast it is.
  var pace = [];
  function paced(e) {
    var from = e.timeStamp > 0 && e.timeStamp <= performance.now() ? e.timeStamp : performance.now();
    var kind = watching() ? 'in full screen' : settings ? 'in the settings' : guiding() ? 'in the guide' : covers ? 'between covers' : 'in lists';
    if (Player.small) kind += ' beside a picture';
    requestAnimationFrame(function () { setTimeout(function () { pace.push([performance.now() - from, kind]); if (pace.length > 200) pace.shift(); }, 0); });
  }
  function paceNow() {
    if (!pace.length) return '';
    var all = pace.map(function (p) { return p[0]; }).sort(function (a, b) { return a - b; }), kinds = {};
    pace.forEach(function (p) { (kinds[p[1]] = kinds[p[1]] || []).push(p[0]); });
    var each = Object.keys(kinds).map(function (k) { var l = kinds[k].sort(function (a, b) { return a - b; }); return [l[l.length >> 1], l.length, k]; });
    each.sort(function (a, b) { return b[0] - a[0]; });
    return 'The last ' + all.length + ' keys: shown after ' + Math.round(all[all.length >> 1]) + ' ms, the slowest after ' + Math.round(all[all.length - 1]) + ' ms' +
      (each.length > 1 ? ' (' + each.slice(0, 3).map(function (e) { return e[1] + ' ' + e[2] + ': ' + Math.round(e[0]) + ' ms'; }).join(', ') + ')' : '') + '. Longest work: ' + Core.longest[0] + ', ' + (Core.longest[1] / 1000).toFixed(1) + ' s';
  }
  document.addEventListener('keydown', function (e) {
    var code = e.keyCode;
    paced(e);
    if (code !== OK) keyAt = performance.now();
    repeats = e.repeat;
    if (!e.repeat && digit(code)) { e.preventDefault(); return; }
    // OK goes there without waiting for another digit.
    if (digits && code === OK) { e.preventDefault(); gone = true; toNumber(); return; }
    if (watching() && !menu && code !== OK) { if (Player.key(code)) e.preventDefault(); return; }
    if (Player.small && !menu && code === 413) { e.preventDefault(); Player.close(); return; }
    if (by('hint').className && hinting && code !== OK && !side.carry) unhint();
    if (code === OK) {
      if (!watching() && focused && focused.enter && focused.enter()) { e.preventDefault(); gone = true; return; }
      if (!held && !e.repeat && !gone) held = setTimeout(function () { held = null; gone = true; if (watching() && !menu) Player.buttons(); else if (focused && focused.hold && !focused.carry) focused.hold(); }, 600);
      e.preventDefault();
      return;
    }
    if (code === BACK || code === 27) { e.preventDefault(); return back(); }
    if (code === 457 && built && !menu && !settings && (focused === list || focused === guide)) { e.preventDefault(); tellAll(); return; }
    if (code === MENU || code === TOOLS) { e.preventDefault(); if (!menu && focused && focused.hold) focused.hold(); return; }
    var used = focused && focused.key && focused.key(code);
    if (used === true) e.preventDefault();
  });
  document.addEventListener('keyup', function (e) {
    if (e.keyCode !== OK) return;
    if (held) { clearTimeout(held); held = null; if (!watching() && focused && focused.carry) focused.carry(0); else press(); }
    gone = false;
  });

  function back() {
    if (focused && focused.typing && focused.typing()) { focused.blur(); focused.draw(); return; }
    if (menu) return barred ? leave() : menu.behind ? menu.behind() : close();
    if (!built) return focused && focused.cancel ? focused.cancel() : leave();
    if (side.carry) return side.carry(0);
    if (settings) return focused === rail ? leave() : focus(focused === side ? rail : side);
    if (series) return update(function () { return Core.ask('leave').then(function (n) { return Math.max(0, +n); }); }, function () { focus(list); });
    if (seeking) return endSeek();
    if (sought && (focused === list || focused === guide && !(strayed && Player.small))) return update(function () { return Core.ask('seekAgain').then(function () { return 0; }); }, toFound);
    if (focused === askTitles) return into();
    if (focused === askGroups) return focus(side);
    // Back to what plays after looking around. Once more leads on, as ever.
    if (focused === guide) return strayed && Player.small ? toFront() : guide.toNow() || focus(side);
    if (focused === list) return focus(places[0] === SEARCH ? search : side);
    if (focused === search || focused === side) return focus(rail);
    leave();
  }
  // One Back too many must not close the app.
  function leave() {
    if (Date.now() - left > 4000) { left = Date.now(); return hint('Press Back once more to close IPanaTV', 4000); }
    rest();
    Safe.now();
    setTimeout(function () { try { tizen.application.getCurrentApplication().exit(); } catch (e) { unhint(); } }, 300);
  }
  document.addEventListener('visibilitychange', function () { 
    if (!document.hidden) return built ? (status(), share(1000)) : undefined;
    rest();
    // What is locked waits for the PIN again, and does not go on playing when the user comes back.
    if (built) Core.ask('lock').then(function (shut) {
      if (shut && playing()) Player.close(); else if (!playing() && !menu) update(here);
    });
    Safe.now();
  });

  function read(name, then) {
    var x = new XMLHttpRequest();
    x.open('GET', name);
    x.onload = function () { var j = null; try { j = JSON.parse(x.responseText); } catch (e) { /* not there */ } then(j); };
    x.onerror = function () { then(null); };
    try { x.send(); } catch (e) { then(null); }
  }
  // Written by whoever installs the app: when the certificate ends.
  read('signed.json', function (j) { until = j && +j.until || 0; if (ending()) setTimeout(function () { hint('IPanaTV stops working on this TV on ' + new Date(until * 1000).toLocaleDateString() + '. Renew it with IPanaTV on your phone or computer.', 15000); }, 12000); });
  try { ['MediaPlay', 'MediaPause', 'MediaPlayPause', 'MediaStop', 'MediaRewind', 'MediaFastForward', 'ChannelUp', 'ChannelDown', 'Info', 'Guide', 'ColorF0Red', 'ColorF1Green', 'ColorF2Yellow', 'ColorF3Blue', '0', '1', '2', '3', '4', '5', '6', '7', '8', '9'].forEach(function (k) { try { tizen.tvinputdevice.registerKey(k); } catch (e) { /* this remote lacks it */ } }); } catch (e) { /* a browser */ }

  colours = '';
  message('Opening…');
  Core.start();
})();
