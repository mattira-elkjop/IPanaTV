// The core (`tizen/native`) in the web engine: its files, its clock, its requests. Runs as a worker, so that
// the screen never waits for it. Old TVs have an engine from 2018: nothing newer than that may be used here.
'use strict';

// Files. They live in the memory and are written to the database after every question, all changes of it
// together or none. What the core writes carefully (a new file, then its name) stays careful that way.
function Files() {
  var nodes = {}; // '/a/b' -> { data, size, time } or { folder: true, time }
  var open = {}, next = 10;
  var changed = {};
  nodes['/'] = { folder: true, time: 0 };

  function clean(path) {
    var out = [];
    path.split('/').forEach(function (p) {
      if (p === '..') out.pop();
      else if (p && p !== '.') out.push(p);
    });
    return '/' + out.join('/');
  }
  function above(path) { return path.slice(0, path.lastIndexOf('/')) || '/'; }
  function touch(path) { changed[path] = true; }
  function grow(node, size) {
    if (size <= node.data.length) return;
    var more = new Uint8Array(Math.max(size, node.data.length * 2, 4096));
    more.set(node.data.subarray(0, node.size));
    node.data = more;
  }
  function inside(path) {
    var front = path === '/' ? '/' : path + '/', names = [];
    Object.keys(nodes).forEach(function (p) {
      if (p !== '/' && p.indexOf(front) === 0 && p.indexOf('/', front.length) < 0) names.push(p.slice(front.length));
    });
    return names;
  }

  return {
    clean: clean,
    node: function (path) { return nodes[path]; },
    fd: function (n) { return open[n]; },
    inside: inside,
    restore: function (path, data, time, n) {
      for (var p = above(path); !nodes[p]; p = above(p)) nodes[p] = { folder: true, time: time };
      nodes[path] = { data: data, size: data.length, time: time, n: n };
    },
    put: function (path, data) { nodes[path] = { data: data, size: data.length, time: Date.now() }; touch(path); },
    all: function () {
      return Object.keys(nodes).filter(function (p) { return !nodes[p].folder; }).map(function (p) {
        return { path: p, data: nodes[p].data.slice(0, nodes[p].size), time: nodes[p].time, n: nodes[p].n };
      });
    },
    has: function () { return Object.keys(nodes).length > 1; },
    open: function (path, folder) { open[next] = { path: path, node: nodes[path], at: 0, folder: folder }; return next++; },
    close: function (n) { delete open[n]; },
    make: function (path) {
      if (!nodes[above(path)] || !nodes[above(path)].folder) return false;
      nodes[path] = { data: new Uint8Array(0), size: 0, time: Date.now() };
      touch(path);
      return true;
    },
    makeFolder: function (path) { nodes[path] = { folder: true, time: Date.now() }; touch(path); },
    write: function (f, bytes) {
      var at = f.append ? f.node.size : f.at;
      grow(f.node, at + bytes.length);
      f.node.data.set(bytes, at);
      f.node.size = Math.max(f.node.size, at + bytes.length);
      f.at = at + bytes.length;
      f.node.time = Date.now();
      touch(f.path);
    },
    empty: function (f) { f.node.data = new Uint8Array(0); f.node.size = 0; f.node.time = Date.now(); touch(f.path); },
    remove: function (path) { delete nodes[path]; touch(path); },
    rename: function (from, to) {
      Object.keys(nodes).forEach(function (p) {
        if (p !== from && p.indexOf(from + '/') !== 0) return;
        var there = to + p.slice(from.length);
        nodes[there] = nodes[p];
        delete nodes[p];
        touch(p);
        touch(there);
        Object.keys(open).forEach(function (n) { if (open[n].path === p) open[n].path = there; });
      });
    },
    changed: function () { return Object.keys(changed); },
    // What has changed since the last time: the path and its bytes, or null if it is gone. All of it gets this
    // number, by which the newer one of two copies is known.
    changes: function (paths, number) {
      var all = (paths || Object.keys(changed)).map(function (p) {
        var n = nodes[p];
        delete changed[p];
        if (n) n.n = number;
        return { path: p, n: number, time: n ? n.time : 0, folder: !!(n && n.folder), data: n && !n.folder ? n.data.slice(0, n.size) : null };
      });
      return all;
    },
    again: function (paths) { paths.forEach(function (p) { changed[p] = true; }); },
  };
}

// What the core asks of a system (WASI, preview 1), as far as it does.
function System(files, memory) {
  var OK = 0, BADF = 8, EXIST = 20, ISDIR = 31, NOENT = 44, NOSYS = 52, NOTDIR = 54, NOTEMPTY = 55;
  var ROOT = 3;
  function view() { return new DataView(memory().buffer); }
  function bytes(at, length) { return new Uint8Array(memory().buffer, at, length); }
  function text(at, length) { return new TextDecoder().decode(bytes(at, length).slice()); }
  function big(v, at, n) { // 64 bits without BigInt, which old engines lack
    v.setUint32(at, n % 4294967296, true);
    v.setUint32(at + 4, Math.floor(n / 4294967296), true);
  }
  function path(fd, at, length) {
    var f = files.fd(fd);
    return files.clean((f ? f.path : '') + '/' + text(at, length));
  }
  function stat(at, node) {
    var v = view();
    for (var n = 0; n < 64; n += 4) v.setUint32(at + n, 0, true);
    v.setUint8(at + 16, node.folder ? 3 : 4);
    big(v, at + 24, 1);
    big(v, at + 32, node.folder ? 0 : node.size);
    [40, 48, 56].forEach(function (n) { big(v, at + n, node.time * 1000000); });
    return OK;
  }
  // The pieces of memory that a read or a write goes through.
  function pieces(at, count, each) {
    var v = view(), all = 0;
    for (var n = 0; n < count; n++) {
      var did = each(bytes(v.getUint32(at + n * 8, true), v.getUint32(at + n * 8 + 4, true)));
      all += did;
    }
    return all;
  }
  var said = '';
  var calls = {
    random_get: function (at, length) {
      for (var n = 0; n < length; n += 65536) {
        var part = new Uint8Array(Math.min(65536, length - n));
        self.crypto.getRandomValues(part);
        bytes(at + n, part.length).set(part);
      }
      return OK;
    },
    environ_get: function () { return OK; },
    environ_sizes_get: function (count, size) { var v = view(); v.setUint32(count, 0, true); v.setUint32(size, 0, true); return OK; },
    clock_time_get: function (id, low, high, out) {
      if (out === undefined) out = high;
      big(view(), out, id === 0 ? Date.now() * 1000000 : Math.floor(performance.now() * 1000) * 1000);
      return OK;
    },
    fd_close: function (fd) { files.close(fd); return OK; },
    fd_sync: function () { return OK; },
    fd_fdstat_get: function (fd, at) {
      var f = files.fd(fd), v = view();
      if (!f && fd > ROOT) return BADF;
      for (var n = 0; n < 24; n += 4) v.setUint32(at + n, 0, true);
      v.setUint8(at, fd < ROOT ? 2 : fd === ROOT || f.folder ? 3 : 4);
      [8, 12, 16, 20].forEach(function (n) { v.setUint32(at + n, 0xffffffff, true); });
      return OK;
    },
    fd_filestat_get: function (fd, at) { var f = files.fd(fd); return f ? stat(at, f.node) : BADF; },
    fd_filestat_set_times: function () { return OK; },
    fd_prestat_get: function (fd, at) {
      if (fd !== ROOT) return BADF;
      var v = view();
      v.setUint32(at, 0, true);
      v.setUint32(at + 4, 1, true);
      return OK;
    },
    fd_prestat_dir_name: function (fd, at) { bytes(at, 1)[0] = 47; return OK; },
    fd_read: function (fd, at, count, out) {
      var f = files.fd(fd);
      if (!f) return BADF;
      if (f.folder) return ISDIR;
      var all = pieces(at, count, function (to) {
        var part = f.node.data.subarray(f.at, Math.min(f.node.size, f.at + to.length));
        to.set(part);
        f.at += part.length;
        return part.length;
      });
      view().setUint32(out, all, true);
      return OK;
    },
    fd_write: function (fd, at, count, out) {
      var f = files.fd(fd);
      if (!f && fd > 2) return BADF;
      var all = pieces(at, count, function (from) {
        if (f) files.write(f, from);
        else said = (said + new TextDecoder().decode(from.slice())).slice(-2000);
        return from.length;
      });
      view().setUint32(out, all, true);
      return OK;
    },
    // The offset has 64 bits, which old engines can't hand over: see `SPLIT`.
    fd_seek: function (fd, low, high, whence, out) {
      var f = files.fd(fd);
      if (!f) return BADF;
      var by = high * 4294967296 + (low >>> 0);
      f.at = Math.max(0, (whence === 0 ? 0 : whence === 1 ? f.at : f.node.size) + by);
      big(view(), out, f.at);
      return OK;
    },
    fd_readdir: function (fd, at, room, low, high, out) {
      var f = files.fd(fd) || (fd === ROOT && { path: '/', node: files.node('/') });
      if (!f || !f.node.folder) return NOTDIR;
      var used = 0, front = f.path === '/' ? '/' : f.path + '/';
      var names = files.inside(f.path);
      for (var n = low >>> 0; n < names.length && used < room; n++) {
        var name = new TextEncoder().encode(names[n]);
        var entry = new Uint8Array(24 + name.length), v = new DataView(entry.buffer);
        big(v, 0, n + 1);
        big(v, 8, 1);
        v.setUint32(16, name.length, true);
        v.setUint8(20, files.node(front + names[n]).folder ? 3 : 4);
        entry.set(name, 24);
        entry = entry.subarray(0, room - used);
        bytes(at + used, entry.length).set(entry);
        used += entry.length;
      }
      view().setUint32(out, used, true);
      return OK;
    },
    path_create_directory: function (fd, at, length) {
      var p = path(fd, at, length);
      if (files.node(p)) return EXIST;
      if (!files.node(p.slice(0, p.lastIndexOf('/')) || '/')) return NOENT;
      files.makeFolder(p);
      return OK;
    },
    path_filestat_get: function (fd, flags, at, length, out) { var n = files.node(path(fd, at, length)); return n ? stat(out, n) : NOENT; },
    // Two of its numbers have 64 bits too: the rights, which don't matter here.
    path_open: function (fd, look, at, length, how, r1, r2, r3, r4, flags, out) {
      var p = path(fd, at, length), node = files.node(p);
      if (node && how & 1 && how & 4) return EXIST;
      if (!node) {
        if (!(how & 1)) return NOENT;
        if (!files.make(p)) return NOENT;
        node = files.node(p);
      }
      if (how & 2 && !node.folder) return NOTDIR;
      var n = files.open(p, !!node.folder);
      files.fd(n).append = !!(flags & 1);
      if (how & 8 && !node.folder) files.empty(files.fd(n));
      view().setUint32(out, n, true);
      return OK;
    },
    path_remove_directory: function (fd, at, length) {
      var p = path(fd, at, length), n = files.node(p);
      if (!n) return NOENT;
      if (!n.folder) return NOTDIR;
      if (files.inside(p).length) return NOTEMPTY;
      files.remove(p);
      return OK;
    },
    path_rename: function (fd, at, length, to, toAt, toLength) {
      var p = path(fd, at, length), t = path(to, toAt, toLength);
      if (!files.node(p)) return NOENT;
      if (p !== t) files.rename(p, t);
      return OK;
    },
    path_unlink_file: function (fd, at, length) {
      var p = path(fd, at, length), n = files.node(p);
      if (!n) return NOENT;
      if (n.folder) return ISDIR;
      files.remove(p);
      return OK;
    },
    // Waiting, as before asking a server again. Nothing else can happen meanwhile.
    poll_oneoff: function (at, out, count, events) {
      var v = view(), wait = v.getUint32(at + 24, true) / 1e6 + v.getUint32(at + 28, true) * 4294.967296;
      for (var end = Date.now() + Math.min(wait, 3000); Date.now() < end;) { /* nothing */ }
      for (var n = 0; n < 32; n += 4) v.setUint32(out + n, 0, true);
      for (n = 0; n < 8; n += 4) v.setUint32(out + n, v.getUint32(at + n, true), true);
      v.setUint32(events, 1, true);
      return OK;
    },
    sched_yield: function () { return OK; },
    proc_exit: function (code) { throw new Error('The core has ended (' + code + '): ' + said); },
  };
  calls.lastWords = function () { return said; };
  calls.NOSYS = NOSYS;
  return calls;
}

// Asks servers, and waits for them: that is why this is not on the screen's own thread. A long list is
// fetched ahead (`ahead`), so that the lists of the app go on meanwhile.
function Net(memory, came) {
  var parts = [], ready = {}, lost = '', later = {}, waited = 0;
  function text(at, length) { return new TextDecoder().decode(new Uint8Array(memory().buffer, at, length).slice()); }
  function made(how, url, headers, waits) {
    var x = new XMLHttpRequest();
    x.open(how, url, !waits);
    for (var n = 0; n + 1 < headers.length; n += 2) {
      // The engine sets its own name, and may not allow another.
      if (!/^(user-agent|accept-encoding|connection|host|content-length)$/i.test(headers[n])) try { x.setRequestHeader(headers[n], headers[n + 1]); } catch (e) { /* without it */ }
    }
    return x;
  }
  function got(x) { return { status: x.status, body: new Uint8Array(x.response || 0), headers: x.getAllResponseHeaders() || '', url: x.responseURL || '' }; }
  // Holds the answer until the core has taken its parts.
  function give(answer, url) {
    if (answer.status === -1 || answer.status === 0) lost = url;
    if (!(answer.status > 0)) { parts = [new Uint8Array(0), new Uint8Array(0), new Uint8Array(0)]; return answer.status || -1; }
    var e8 = new TextEncoder();
    parts = [answer.body, e8.encode(answer.headers), e8.encode(answer.url || url)];
    return answer.status;
  }
  // On the thread of the screen the engine gives no bytes to those who wait, only text.
  var worker = typeof importScripts === 'function';

  return {
    // The addresses that could not be reached at all since the last time.
    lost: function () { var l = lost; lost = ''; return l; },
    // How long everything stood still for servers since then.
    waited: function () { var w = waited; waited = 0; return w; },
    ahead: function (links, then) {
      links = links.filter(function (l) { return /^https?:/i.test(l); });
      var left = links.length;
      if (!left) return then();
      links.forEach(function (link) {
        var x, done = function (answer) { ready[link] = answer; if (!--left) then(); };
        try {
          x = made('GET', link, [], false);
          x.responseType = 'arraybuffer';
          x.timeout = 300000;
          x.onload = function () { done(got(x)); };
          x.onerror = x.onabort = function () { done({ status: -1, url: link }); };
          x.ontimeout = function () { done({ status: -2 }); };
          x.send();
        } catch (e) { done({ status: -1, url: link }); }
      });
    },
    forget: function () { ready = {}; },
    ask: function (at, length, body, size) {
      var q = text(at, length).split('\n'), how = q[0], url = q[1], answer = how === 'GET' && ready[url], begun = 0;
      if (answer) delete ready[url];
      else {
        begun = Date.now();
        try {
          var x = made(how, url, q.slice(3), true);
          if (worker) {
            x.responseType = 'arraybuffer';
            x.timeout = q[2] * 1000;
          } else x.overrideMimeType('text/plain; charset=x-user-defined');
          x.send(size ? new Uint8Array(memory().buffer, body, size).slice() : null);
          if (worker) answer = got(x);
          else {
            var t = x.responseText, b = new Uint8Array(t.length);
            for (var n = 0; n < t.length; n++) b[n] = t.charCodeAt(n) & 255;
            answer = { status: x.status, body: b, headers: x.getAllResponseHeaders() || '', url: x.responseURL || '' };
          }
        } catch (e) {
          answer = { status: Date.now() - begun >= q[2] * 1000 - 50 || e.name === 'TimeoutError' ? -2 : -1 };
        }
      }
      if (begun) waited += Date.now() - begun;
      return give(answer, url);
    },
    // The same without waiting: -3 as long as there is no answer. `came` is called when there is one.
    askLater: function (number, pause, at, length, body, size) {
      var q = text(at, length).split('\n'), l = later[number];
      if (l) {
        if (!l.answer) return -3;
        delete later[number];
        return give(l.answer, q[1]);
      }
      l = later[number] = { answer: null };
      function done(answer) { if (!l.answer) { l.answer = answer; came(); } }
      var bytes = size ? new Uint8Array(memory().buffer, body, size).slice() : null;
      setTimeout(function () {
        try {
          var x = made(q[0], q[1], q.slice(3), false);
          x.responseType = 'arraybuffer';
          x.timeout = q[2] * 1000;
          x.onload = function () { done(got(x)); };
          x.onerror = x.onabort = function () { done({ status: -1 }); };
          x.ontimeout = function () { done({ status: -2 }); };
          x.send(bytes);
        } catch (e) { done({ status: -1 }); }
      }, pause);
      return -3;
    },
    isThere: function (number) { return !later[number] || later[number].answer ? 1 : 0; },
    length: function (n) { return parts[n].length; },
    take: function (n, to) {
      new Uint8Array(memory().buffer, to, parts[n].length).set(parts[n]);
      parts[n] = new Uint8Array(0);
    },
  };
}

// The database that the files are in. Every write is one transaction: all of it is there afterwards, or nothing.
function Shelf(name) {
  var base;
  function wrong(e) { return String(e && (e.message || e.name) || e); }
  function full(e) { return !!e && e.name === 'QuotaExceededError'; }
  return {
    // Opens it once more: a connection that has failed may never work again.
    again: function (then) {
      try {
        var r = indexedDB.open(name, 1);
        r.onsuccess = function () {
          try { base.close(); } catch (e) { /* it is closed */ }
          base = r.result;
          then();
        };
        r.onerror = then;
      } catch (e) { then(); }
    },
    open: function (then, fail) {
      try {
        var r = indexedDB.open(name, 1);
        r.onupgradeneeded = function () { r.result.createObjectStore('files'); };
        r.onerror = function () { fail(wrong(r.error)); };
        r.onsuccess = function () {
          base = r.result;
          var all = [], t = base.transaction('files'), c = t.objectStore('files').openCursor();
          c.onsuccess = function () {
            if (!c.result) return;
            all.push({ path: c.result.key, data: c.result.value.data, time: c.result.value.time, n: c.result.value.n, folder: c.result.value.folder });
            c.result.continue();
          };
          t.oncomplete = function () { then(all); };
          t.onerror = t.onabort = function () { fail(wrong(t.error)); };
        };
      } catch (e) { fail(wrong(e)); }
    },
    save: function (changes, then, fail) {
      try {
        // Newer engines would otherwise say that it is done before it is on the disk.
        var t = base.transaction('files', 'readwrite', { durability: 'strict' }), s = t.objectStore('files');
        changes.forEach(function (c) {
          if (c.data || c.folder) s.put({ data: c.data, time: c.time, n: c.n, folder: c.folder }, c.path);
          else s.delete(c.path);
        });
        t.oncomplete = then;
        // Only the last word counts: after an error it is always given up.
        t.onabort = function () { fail(wrong(t.error), full(t.error)); };
        // Without this the engine waits for more, and gives it up if this thread is busy for a minute.
        if (t.commit) t.commit();
      } catch (e) { fail(wrong(e), full(e)); }
    },
  };
}

// What can't be fetched again: everything but the lists, the guides, the descriptions and the covers.
function dear(path) { return !/\/(info|images)(\/|$)|(playlist|guide)[^\/]*$/.test(path); }

// The core with all of that around it. `tell` gives what it says to the screen.
function Engine(tell) {
  var files = Files(), wasm, net, key = null, shelf = Shelf('ipanatv');
  var code = null; // of the core, for another worker
  var beside = false; // whether such a worker has ever fetched something
  var saving = false, idle = null, broken = false, waiting = [], later = [];
  var opened = 0; // when the lists came
  var moved = 0; // when the user last went somewhere
  function memory() { return wasm.memory; }

  function copy(changes) {
    var these = changes.filter(function (c) { return !c.folder && dear(c.path); });
    if (these.length) tell({ keep: these.map(function (c) { return { path: c.path, data: c.data, time: c.time, n: c.n }; }) });
  }
  // The history, the settings and the like go first and on their own, so that nothing large can hold them up.
  // What could not be saved is tried again, and the second copy gets it anyway.
  var number = 0, failed = 0, failedLarge = 0, notBefore = 0;
  var owed = null; // what the database refused, until it is tried again
  function save() {
    if (saving || broken === 'files') return;
    if (owed) {
      // Meanwhile the second copy goes on.
      var news = files.changed().filter(dear);
      if (news.length) copy(files.changes(news, ++number));
      news.forEach(function (p) { owed[p] = true; });
      return;
    }
    var all = files.changed(), paths = all.filter(dear), large = !paths.length;
    if (large) paths = Date.now() < notBefore ? [] : all;
    if (!paths.length) return;
    var changes = files.changes(paths, ++number);
    saving = true;
    shelf.save(changes, function () {
      saving = false;
      if (large) failedLarge = 0; else { if (failed) tell({ unsaved: { times: 0 } }); failed = 0; }
      copy(changes);
      save();
      release();
    }, function (why, full) {
      if (!saving) return;
      var those = changes.map(function (c) { return c.path; });
      if (large) files.again(those);
      else {
        owed = {};
        those.forEach(function (p) { owed[p] = true; });
      }
      copy(changes);
      if (large) notBefore = Date.now() + Math.min(300000, 10000 * Math.pow(2, failedLarge++)); else failed++;
      tell({ unsaved: { why: why, full: !!full, times: large ? 0 : failed, large: large } });
      shelf.again(function () {
        saving = false;
        release();
        setTimeout(function () {
          if (!large) { files.again(Object.keys(owed)); owed = null; }
          save();
        }, large ? Math.max(0, notBefore - Date.now()) + 10 : Math.min(60000, 5000 * failed));
      });
    });
  }

  // An older engine gives up what is being saved if this thread is busy for a minute, as a slow TV may be with
  // a long playlist. So such work waits until it is saved, but not for ever.
  var LONG = { load: 1, other: 1, take: 1, add: 1, fetch: 1, guide: 1 }, held = [], limit = null, freed = false;
  function release() {
    if (!held.length || saving && !freed) return;
    clearTimeout(limit);
    limit = null;
    var all = held;
    held = [];
    freed = true;
    try { all.forEach(take); } finally { freed = false; }
  }
  function hold(m) {
    if (freed || broken || !held.length && !(saving && m.ask && LONG[m.ask[0]])) return false;
    held.push(m);
    if (!limit) limit = setTimeout(function () { freed = true; release(); freed = false; }, 8000);
    return true;
  }

  function ask(words) {
    var q = new TextEncoder().encode(words.join('\x1f'));
    new Uint8Array(memory().buffer, wasm.question(q.length), q.length).set(q);
    var length = wasm.ask();
    return new TextDecoder().decode(new Uint8Array(memory().buffer, wasm.answer_at(), length).slice());
  }

  function safely(work) {
    try { return work(); } catch (e) {
      // Whatever it had written before stays.
      broken = true;
      save();
      tell({ broken: String(e && e.message || e).slice(0, 600) });
      return null;
    }
  }

  // Descriptions, sync and the like, one piece at a time, whenever nothing is asked.
  function goOn() {
    idle = null;
    if (broken) return;
    var from = Date.now(), did = safely(function () { return wasm.go_on(); });
    if (Date.now() - from > 50) tell({ what: 'background', ran: Date.now() - from });
    if (did) tell({ news: true });
    save();
    rest(did ? 0 : 400);
  }
  // A server has answered, so what waited for it goes on.
  function came() {
    var all = later;
    later = [];
    all.forEach(answer);
    if (idle) { clearTimeout(idle); idle = null; }
    rest(0);
  }
  function rest(wait) { if (!idle && !broken) idle = setTimeout(goOn, wait); }

  function answer(m) {
    if (broken) return;
    var from = Date.now(), said = safely(function () { return ask(m.ask); }), ran = Date.now() - from;
    if (said === null) return;
    save();
    // It waits for a server, and is asked again then.
    if (said === '\x1d') { later.push(m); return; }
    tell({ id: m.id, answer: said, lost: net.lost(), waited: net.waited(), what: m.ask[0], ran: ran });
    if (idle) { clearTimeout(idle); idle = null; }
    // Nothing else gets in front while the app opens: the screen of a slow TV takes its time between its questions.
    if (/^(start|status|colours|askPin)$/.test(m.ask[0]) && !opened) return;
    if (m.ask[0] === 'load') opened = Date.now();
    // While someone goes through the lists, nothing that may take long gets between one key and the next.
    // Only these count, because other questions are asked again and again until that work is done.
    if (/^(go|side|list|rows|programmes|press|menu)$/.test(m.ask[0])) moved = Date.now();
    rest(opened && Date.now() - opened < 5000 ? 2000 : Math.max(30, 700 - (Date.now() - moved)));
  }

  function begin(m) {
    var temp = 0;
    net = Net(memory, came);
    var system = System(files, memory), imports = {
      wasi_snapshot_preview1: system,
      env: { setTempRet0: function (n) { temp = n; }, getTempRet0: function () { return temp; } },
      ipanatv: {
        safe: function (to) {
          if (!key || key.length !== 32) return 0;
          new Uint8Array(memory().buffer, to, 32).set(key);
          return 1;
        },
        // How far the clock of the wall is ahead, at that moment.
        ahead: function (at) { return -new Date(at * 1000).getTimezoneOffset() * 60; },
        ask: net.ask, ask_later: net.askLater, answer_is_there: net.isThere, length: net.length, take: net.take,
      },
    };
    WebAssembly.instantiate(m.wasm, imports).then(function (made) {
      wasm = (made.instance || made).exports;
      wasm._initialize();
      if (m.guide) return m.names ? namesHere(m) : m.list ? listHere(m) : guideHere(m);
      code = m.wasm;
      tell({ ready: true, restored: m.restored, took: [m.opened - m.from, Date.now() - m.opened] });
      var all = waiting;
      waiting = null;
      all.forEach(take);
    }).catch(function (e) { tell({ broken: String(e && e.message || e) }); });
  }

  function start(m) {
    key = m.key;
    m.from = Date.now();
    shelf.open(function (all) {
      var there = {}, some = false, most = 0, again = [];
      all.forEach(function (f) {
        number = Math.max(number, f.n || 0);
        if (!f.data || !dear(f.path)) return;
        there[f.path] = f;
        some = true;
        most = Math.max(most, f.n || 0);
      });
      // What the second copy has newer than the database: it is written even if the database can't be. Versions
      // before 1.28 gave no numbers.
      var better = (m.copy || []).filter(function (f) {
        var d = there[f.path];
        number = Math.max(number, f.n || 0);
        if (!some) return true;
        if (!f.n) return false;
        return d ? d.n ? f.n > d.n : f.time > d.time : most > 0 && f.n > most;
      });
      all.forEach(function (f) {
        if (!f.data) return files.makeFolder(f.path);
        files.restore(f.path, f.data, f.time, f.n);
        // From now on it has a number too.
        if (dear(f.path) && !f.n) again.push(f.path);
      });
      better.forEach(function (f) { files.restore(f.path, f.data, f.time, f.n); again.push(f.path); });
      files.changes(null, number);
      files.again(again);
      if (!files.node('/data')) files.makeFolder('/data');
      m.restored = better.length > 0;
      // The second copy always has all of them.
      tell({ keep: files.all().filter(function (f) { return dear(f.path); }) });
      m.opened = Date.now();
      begin(m);
    }, function (why) {
      // Nothing may be written over what can't be read now.
      broken = 'files';
      tell({ broken: 'The saved files could not be opened: ' + why, files: true });
    });
  }

  // Reading a long guide takes a slow TV many seconds, in which the lists would stand still. So another worker
  // makes its files, and ends: its memory is free again then. `then` gets nothing if that did not work.
  function guideBeside(links, then, names, list) {
    var other, limit, sent = Date.now(), id = safely(function () { return ask(['account']); });
    function done(m) {
      if (!then) return;
      clearTimeout(limit);
      if (other) other.terminate();
      var next = then;
      then = null;
      if (names) stopNames = null;
      if (m && m.guides) m.sent = sent;
      next(m && m.guides ? m : null);
    }
    if (id === null) return;
    if (typeof importScripts !== 'function' || typeof Worker === 'undefined') return then(null);
    try {
      // A fetched version has its own code, which `worker.js` runs.
      other = new Worker(self.CODE ? 'worker.js' : 'core.js');
      if (self.CODE) other.postMessage({ code: self.CODE });
      other.onmessage = function (e) { done(e.data); };
      other.onerror = function (e) { if (e.preventDefault) e.preventDefault(); done(null); };
      if (names) stopNames = done;
      limit = setTimeout(done, 600000);
      other.postMessage({ guide: id, names: names, list: list, links: links, wasm: code, key: key, files: files.all().filter(function (f) { return dear(f.path); }) });
    } catch (e) { done(null); }
  }
  // In that other worker.
  function guideHere(m) {
    net.ahead(m.links, function () {
      var problem = ask(['makeGuide', '/data', m.guide].concat(m.links));
      var made = files.all().filter(function (f) { return /\/guide-[^\/]*\.dat$/.test(f.path); });
      tell({ guides: made, problem: problem, lost: net.lost() });
    });
  }

  // A playlist, with what was found in it. Whatever else that worker has written is not taken.
  function listHere(m) {
    files.changes();
    net.ahead(m.links, function () {
      var said = ask(['makeList', '/data', m.guide]).split('\x1f'), did = files.changed();
      var made = said[0] ? [] : files.all().filter(function (f) { return did.indexOf(f.path) >= 0 && /\/(playlist|kept|episodes)-[^\/]*$/.test(f.path); });
      tell({ guides: made, problem: said[0], end: said[1], lost: net.lost() });
    });
  }

  function namesHere(m) {
    var found = ask(['makeNames', '/data', m.guide, m.names]);
    tell({ guides: [], found: found });
  }
  // The same for the names of series, which is many small questions to the provider. It ends when something
  // plays, because many providers allow one connection.
  var stopNames = null;
  function findNames(m) {
    var none = { id: m.id, answer: '-1' }, id = safely(function () { return ask(['account']); }), what = safely(function () { return ask(['nameless']); });
    if (!id || !what) return tell(none);
    guideBeside([], function (made) {
      if (broken || !made || !made.found) return tell(none);
      answer({ id: m.id, ask: ['named', id, made.found, m.ask[1] || ''] });
    }, what);
  }

  function take(m) {
    if (m.start) return start(m);
    if (m.guide) {
      key = m.key;
      m.files.forEach(function (f) { files.restore(f.path, f.data, f.time); });
      return begin(m);
    }
    if (waiting) return waiting.push(m);
    if (hold(m)) return;
    if (m.ask && m.ask[0] === 'findNames') return broken ? answer(m) : findNames(m);
    if (m.ask && m.ask[0] === 'flow' && stopNames) { stopNames(); safely(function () { ask(['namesLater']); }); }
    // The long ones first fetch what they need, while others are answered.
    var long = m.ask && (m.ask[0] === 'fetch' ? 'list' : m.ask[0] === 'guide' && m.ask[1] === '1' ? 'guide' : '');
    if (!long || broken) return answer(m);
    var links = safely(function () { return ask(['links', long]); });
    if (links === null) return;
    links = links.split('\n').filter(Boolean);
    function fetchHere() { net.ahead(links, function () { answer(m); net.forget(); }); }
    if (!links.length || links.some(function (l) { return !/^https?:/i.test(l); })) return fetchHere();
    guideBeside(links, function (made) {
      if (broken) return;
      if (!made) return fetchHere();
      made.guides.forEach(function (f) {
        // What has been written here meanwhile is newer.
        var n = files.node(f.path);
        if (long === 'guide' || /playlist-/.test(f.path) || !n || n.time <= made.sent) files.put(f.path, f.data);
      });
      if (made.guides.length) { beside = true; return answer({ id: m.id, ask: long === 'guide' ? ['guide', '2'] : ['fetch', '2', made.end || ''] }); }
      // It may be only that worker that reaches no server.
      if (made.lost && !beside) return fetchHere();
      if (long !== 'guide') { if (made.lost) tell({ lost: made.lost }); return answer({ id: m.id, ask: ['notFetched', made.problem] }); }
      tell({ id: m.id, answer: made.problem, lost: made.lost });
    }, null, long === 'list');
  }
  return { take: take };
}

if (typeof importScripts === 'function') {
  var engine = Engine(function (m) { self.postMessage(m); });
  self.onmessage = function (e) { engine.take(e.data); };
}
