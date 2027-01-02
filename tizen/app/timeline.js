'use strict';
// Puts row `n` among the others in their order. `old` and `drawn` hold, by number, those of before and of now.
function inOrder(box, e, n, old, drawn) {
  if (old[n] && old[n].e.parentNode === box) { box.replaceChild(e, old[n].e); delete old[n]; return; }
  var next = null, least = Infinity;
  [old, drawn].forEach(function (all) { for (var k in all) if (+k > n && +k < least && all[k].e.parentNode === box) { least = +k; next = all[k].e; } });
  box.insertBefore(e, next);
}

// The TV guide: channels below each other, with their programmes along the time, as in the other apps.
// The remote control goes from programme to programme.

// `o` has ask(from, to, first, last) for the programmes of rows between two times, name(row, on) for what
// stands at the left, title(row), size(), focus(), and press, hold, moved and edge as a list has them.
function Timeline(box, o) {
  var HALF = 1800, DAY = 86400;
  // The rows that are drawn, each in a box of its own. One stays as long as it shows the same, because making
  // them all anew with each key is slow on a TV.
  var drawn = {}, hours = '';
  var count = 0, at = 0, start = 0, top = 0, cells = {}, asked = {}, round = 0, settle = false, guide;
  // The time at the left edge, or 0 for now, and the time that the choice stays at from channel to channel.
  var from = 0, anchor = 0;

  function time() { return Math.floor(Date.now() / 1000); }
  // The last half hour of the clock on the wall, not of the world's.
  function half(t) {
    var here = t - new Date(t * 1000).getTimezoneOffset() * 60;
    return t - ((here % HALF) + HALF) % HALF;
  }
  function left() { var now = half(time()); return from > 0 ? Math.max(from, now) : now; }
  function minute() { return 8.8 * o.size(); }
  function names() { return Math.round(500 * o.size()); }
  function high() { return Math.round(96 * o.size()); }
  function head() { return Math.round(52 * o.size()); }
  function span() { return Math.max(0, Math.floor((box.clientWidth - names()) / minute() * 60)); }
  function lines() { return Math.max(1, Math.floor((box.clientHeight - head() + 6) / (high() + 6))); }
  function two(n) { return (n < 10 ? '0' : '') + n; }
  function clock(t) { var d = new Date(t * 1000); return two(d.getHours()) + ':' + two(d.getMinutes()); }
  function day(t) { var d = new Date(t * 1000); return ['Sun', 'Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat'][d.getDay()] + ' ' + d.getDate() + '.' + (d.getMonth() + 1) + '.'; }

  // The programmes are asked for in blocks, somewhat beyond what is on the screen.
  function need(first, last, l, end) {
    var missing = false, n;
    for (n = Math.max(0, first - 1); n < Math.min(count, last + 1); n++) if (!asked[n]) missing = true;
    if (!missing) return;
    first = Math.max(0, first - 8);
    last = Math.min(count, last + 8);
    while (first < last && asked[first]) first++;
    while (last > first && asked[last - 1]) last--;
    for (n = first; n < last; n++) asked[n] = true;
    var mine = round;
    o.ask(l, l + Math.max(end - l, 3 * HALF) + 6 * HALF, first, last).then(function (all) {
      if (mine !== round) return;
      all.forEach(function (list, i) { cells[first + i] = list; });
      if (at >= first && at < last) {
        var before = start;
        choose();
        if (start !== before) o.moved();
      }
      guide.draw();
    });
  }

  function find(test) { var all = cells[at] || []; for (var n = 0; n < all.length; n++) if (test(all[n])) return all[n]; return null; }
  function last(test) { var all = cells[at] || []; for (var n = all.length - 1; n >= 0; n--) if (test(all[n])) return all[n]; return null; }

  // Finds the programme of the chosen channel at the time of the choice.
  function choose() {
    var t = Math.max(anchor, time()), all = cells[at];
    if (!all) { start = 0; return; }
    var p = find(function (p) { return p.start <= t && t < p.stop; }) || find(function (p) { return p.start > t; }) || all[all.length - 1];
    start = p ? p.start : 0;
    if (settle && p) anchor = Math.max(p.start, time());
    settle = false;
  }

  function up(by) {
    var to = Math.max(0, Math.min(count - 1, at + by));
    if (to === at) return;
    at = to;
    choose();
    o.moved();
    guide.draw();
  }

  function shift(to) { from = to; round++; asked = {}; }

  function side(way) {
    if (!cells[at]) return;
    var now = time(), l = left(), to = way > 0 ? find(function (p) { return p.start > start; }) : last(function (p) { return p.start < start && p.stop > now; });
    if (!to) {
      if (way > 0) return;
      // Back towards now, and from there to the places.
      if (l <= half(now)) return o.edge();
      shift(l - 2 * HALF);
      anchor = Math.max(start - 1, now);
      settle = true;
      guide.draw();
      return;
    }
    start = to.start;
    anchor = Math.max(to.start, now);
    if (to.start >= l + span() - HALF) shift(half(to.start) - HALF); else if (to.start < l && l > half(now)) shift(half(Math.max(to.start, now)));
    o.moved();
    guide.draw();
  }

  function leap(by) {
    anchor = Math.max(Math.max(anchor, time()) + by, time());
    shift(half(anchor));
    // What is known already may not go that far.
    delete cells[at];
    choose();
    guide.draw();
  }

  function put(into, kind, x, y, wide, tall, text) {
    var e = document.createElement('div');
    e.className = kind;
    e.style.left = x + 'px';
    e.style.top = y + 'px';
    e.style.width = wide + 'px';
    e.style.height = tall + 'px';
    if (text !== undefined) e.textContent = text;
    return into.appendChild(e);
  }

  guide = {
    draw: function () {
      // Read once and before anything changes: each time after a change lays out the whole page anew.
      var across = box.clientWidth, most = lines(), near = most > 3 ? 1 : 0;
      var old = drawn;
      drawn = {};
      if (!count) { box.textContent = ''; hours = ''; return; }
      var now = time(), l = left(), end = l + Math.max(0, Math.floor((across - names()) / minute() * 60)), wide = names(), tall = high(), above = head(), focus = o.focus();
      function x(t) { return wide + (t - l) / 60 * minute(); }
      // What all rows have in common. The minute moves the line of now.
      var common = [l, end, wide, tall, Math.floor(now / 60), o.coming() ? 1 : 0].join(' '), top_ = l + ' ' + day(now) + ' ' + wide + ' ' + end;
      if (hours !== top_) {
        box.textContent = '';
        old = {};
        hours = top_;
        var times = put(box, 'times', 0, 0, across, above);
        put(times, 'day', 0, 0, wide - 20, above, day(l) === day(now) ? 'Today' : day(l));
        for (var t = l; t < end; t += HALF) put(times, 'hour', x(t) + 8, 0, 160, above, clock(t));
      }
      // Whole rows only, with the chosen one always among them and one more in sight.
      top = Math.max(at - most + 1 + near, Math.min(top, Math.max(at - near, 0)));
      top = Math.max(0, Math.min(top, count - most));
      for (var row = top; row < Math.min(count, top + most); row++) {
        var y = above + (row - top) * (tall + 6), on = row === at, all = cells[row], was = old[row];
        // The chosen row is marked within, so it counts what is chosen in it.
        var what = common + '\x1d' + o.same(row) + '\x1d' + (all ? all.raw : '-') + '\x1d' + (on ? start + (focus ? 'f' : '') : '');
        if (was && was.what === what) {
          if (was.y !== y) was.e.style.top = y + 'px';
          was.y = y;
          drawn[row] = was;
          delete old[row];
          continue;
        }
        var into = document.createElement('div'), same = common + o.same(row), name = was && was.same === same ? was.name : null;
        into.className = 'line';
        into.style.cssText = 'left:0;top:' + y + 'px;width:' + across + 'px;height:' + tall + 'px';
        // With its logo, which would flicker if it were made anew.
        if (name) into.appendChild(name); else { name = put(into, 'channel', 0, 0, wide - 12, tall); name.appendChild(o.name(row)); }
        name.classList.toggle('on', on);
        inOrder(box, into, row, old, drawn);
        drawn[row] = { e: into, what: what, y: y, same: same, name: name };
        if (!all) continue;
        if (!all.some(function (p) { return p.start < end; })) {
          // The channel of an event tells everything in its name.
          var title = o.title(row), long = title.length > 22;
          put(into, 'cell' + (long ? '' : ' none') + (on ? ' on' + (focus ? ' focus' : '') : ''), wide, 0, across - wide, tall).appendChild(line('b', long ? title : o.coming() ? 'Being refreshed…' : 'Nothing is listed'));
          continue;
        }
        for (var n = 0; n < all.length && all[n].start < end; n++) {
          var p = all[n], a = Math.max(x(p.start), wide), b = Math.min(x(p.stop), across) - 6;
          if (b - a < 4) continue;
          var live = p.start <= now && now < p.stop, chosen = on && p.start === start;
          var e = put(into, 'cell' + (live ? ' live' : '') + (chosen ? ' on' + (focus ? ' focus' : '') : ''), a, 0, b - a, tall);
          if (live && x(now) > a && x(now) < b) {
            // Behind the text, so that it can be read.
            var here = line('i', '');
            here.style.left = x(now) - a - 6 + 'px';
            e.appendChild(here);
          }
          e.appendChild(line('b', p.title));
          e.appendChild(line('small', clock(p.start) + ' – ' + clock(p.stop)));
        }
      }
      for (var gone in old) if (old[gone].e.parentNode === box) box.removeChild(old[gone].e);
      need(top, Math.min(count, top + most), l, end);
    },
    // Fills it anew, at the same time and programme if `stay`.
    fill: function (many, row, stay) {
      count = many;
      at = Math.max(0, Math.min(row, count - 1));
      round++;
      asked = {};
      if (!stay) { cells = {}; from = anchor = 0; }
      choose();
      guide.draw();
    },
    // Chooses a channel, at the time that is shown.
    choose: function (n) { if (n >= 0 && n < count) up(n - at); },
    // To the last channel, or to the first one.
    end: function (last) { up(last ? count : -count); },
    // The guide or the time has changed.
    again: function () { round++; asked = {}; choose(); guide.draw(); },
    // Back to now, if it shows another time.
    toNow: function () {
      if (left() === half(time()) && anchor <= time()) return false;
      shift(0);
      anchor = 0;
      choose();
      o.moved();
      guide.draw();
      return true;
    },
    key: function (code) {
      if (code === 38) { if (at > 0) up(-1); else if (!o.held() && !o.above()) guide.end(true); }
      else if (code === 40) { if (at < count - 1) up(1); else if (!o.held()) guide.end(false); }
      else if (code === 37) side(-1);
      else if (code === 39) side(1);
      else if (code === 427) up(-Math.max(1, lines() - 1));
      else if (code === 428) up(Math.max(1, lines() - 1));
      else if (code === 417) leap(DAY / 8);
      else if (code === 412) leap(-DAY / 8);
      else return false;
      return true;
    },
    press: function () { if (count) o.press(at, start); },
    hold: function () { if (count) o.hold(at, start); },
  };
  function line(tag, text) { var e = document.createElement(tag); e.textContent = text; return e; }
  Object.defineProperty(guide, 'at', { get: function () { return at; } });
  Object.defineProperty(guide, 'count', { get: function () { return count; } });
  Object.defineProperty(guide, 'start', { get: function () { return start; } });
  Object.defineProperty(guide, 'title', { get: function () { var p = find(function (p) { return p.start === start; }); return p ? p.title : ''; } });
  return guide;
}
