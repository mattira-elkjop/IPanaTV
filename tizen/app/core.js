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
    restore: function (path, data, time) {
      for (var p = above(path); !nodes[p]; p = above(p)) nodes[p] = { folder: true, time: time };
      nodes[path] = { data: data, size: data.length, time: time };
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
    // What has changed since the last time: the path and its bytes, or null if it is gone.
    changes: function () {
      var all = Object.keys(changed).map(function (p) {
        var n = nodes[p];
        return { path: p, time: n ? n.time : 0, folder: !!(n && n.folder), data: n && !n.folder ? n.data.slice(0, n.size) : null };
      });
      changed = {};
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
