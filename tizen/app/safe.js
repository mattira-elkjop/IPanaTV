// What the TV itself keeps for the app: the key of everything saved, and a second copy of what can't be
// fetched again, in case the web engine loses its database.
'use strict';
var Safe = (function () {
  var FOLDER = 'wgt-private/', NAME = 'IPanaTV key';
  function fs() { return window.tizen && tizen.filesystem; }

  function read(name) {
    try {
      if (!fs() || !fs().pathExists(FOLDER + name)) return null;
      var f = fs().openFile(FOLDER + name, 'r');
      try { return f.readData(); } finally { f.close(); }
    } catch (e) { return null; }
  }
  function write(name, bytes) {
    var f = fs().openFile(FOLDER + name, 'w');
    try {
      f.writeData(bytes);
      f.flush();
      if (f.sync) f.sync();
    } finally { f.close(); }
  }
  function sum(bytes, from) {
    var h = 2166136261;
    for (var n = from; n < bytes.length; n++) h = Math.imul(h ^ bytes[n], 16777619);
    return h >>> 0;
  }
  function hex(b) { return Array.prototype.map.call(b, function (n) { return (n < 16 ? '0' : '') + n.toString(16); }).join(''); }
  function unhex(s) { return new Uint8Array((String(s).match(/^([0-9a-f]{2}){32}$/) ? s.match(/../g) : []).map(function (h) { return parseInt(h, 16); })); }

  // Two files take turns: while one is written, the other is whole.
  var turn = 0, count = 0, held = {}, dirty = false, timer = null, trouble = '';

  function unpack(bytes) {
    if (!bytes) return null;
    var end = bytes.indexOf(10);
    if (end < 0) return null;
    try {
      var head = JSON.parse(new TextDecoder().decode(bytes.slice(0, end))), at = end + 1;
      if (sum(bytes, at) !== head.sum || bytes.length - at !== head.size) return null;
      return { count: head.count, files: head.files.map(function (f) { at += f.size; return { path: f.path, time: f.time, n: f.n, data: bytes.slice(at - f.size, at) }; }) };
    } catch (e) { return null; }
  }
  function pack() {
    var names = Object.keys(held), size = 0, at = 0;
    names.forEach(function (n) { size += held[n].data.length; });
    var all = new Uint8Array(size);
    var files = names.map(function (n) { all.set(held[n].data, at); at += held[n].data.length; return { path: n, time: held[n].time, n: held[n].n, size: held[n].data.length }; });
    var head = new TextEncoder().encode(JSON.stringify({ count: ++count, sum: sum(all, 0), size: size, files: files }) + '\n');
    var whole = new Uint8Array(head.length + size);
    whole.set(head);
    whole.set(all, head.length);
    return whole;
  }
  function save() {
    clearTimeout(timer);
    timer = null;
    if (!dirty || !fs()) return;
    try {
      write(turn ? 'copy-b' : 'copy-a', pack());
      turn = 1 - turn;
      dirty = false;
      trouble = '';
    } catch (e) { trouble = String(e && e.message || e); }
  }

  return {
    // The key, or null when the TV does not give it now. Then nothing may be made anew.
    key: function (then) {
      var manager = window.tizen && tizen.keymanager, second = read('key'), known = null;
      if (second) known = unhex(new TextDecoder().decode(second));
      if (known && known.length !== 32) known = null;
      function fresh() {
        var k = known || crypto.getRandomValues(new Uint8Array(32)), s = hex(k);
        // In a browser, for trying the app.
        if (!window.tizen) { localStorage.setItem('key', s); return then(k); }
        var kept = false;
        try { if (!known) write('key', new TextEncoder().encode(s)); kept = true; } catch (e) { trouble = String(e && e.message || e); }
        // Without any place that keeps it, everything saved would be lost with the next start.
        if (!manager) return then(kept ? k : null);
        try { manager.saveData(NAME, s, null, function () { then(k); }, function () { then(kept ? k : null); }); } catch (e) { then(kept ? k : null); }
      }
      if (!window.tizen) {
        var own = unhex(localStorage.getItem('key') || '');
        return own.length === 32 ? then(own) : fresh();
      }
      if (!manager) return fresh();
      var there = '';
      try { there = manager.getData({ name: NAME }); } catch (e) {
        if (e && e.name !== 'NotFoundError' && !known) {
          // It may be there and not be readable just now. The list of names tells.
          try { if (manager.getDataAliasList().some(function (a) { return a.name === NAME; })) return then(null); } catch (x) { if (x && x.name !== 'NotFoundError') return then(null); }
        }
      }
      var k = unhex(there);
      if (k.length !== 32) return fresh();
      if (!known || hex(known) !== there) try { write('key', new TextEncoder().encode(there)); } catch (e) { /* the manager has it */ }
      then(k);
    },
    // The second copy, the newer of the two that is whole.
    copy: function () {
      var a = unpack(read('copy-a')), b = unpack(read('copy-b')), best = !a ? b : !b ? a : a.count > b.count ? a : b;
      if (!best) return null;
      count = best.count;
      turn = best === a ? 1 : 0;
      return best.files;
    },
    // What has changed. A file without bytes is gone.
    keep: function (files) {
      files.forEach(function (f) { if (f.data && f.data.length < 4e6) held[f.path] = f; else delete held[f.path]; });
      dirty = true;
      if (!timer) timer = setTimeout(save, 15000);
    },
    now: save,
    trouble: function () { return trouble; },
  };
})();
