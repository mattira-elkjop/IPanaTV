// Starts the app: the version that was installed, or a newer one that the app has fetched by itself.
// Only an installation can change this file, `worker.js`, `index.html` and `config.xml`, so there is little in
// them. If one has to change what a version relies on, raise NUMBER here and `NEEDS` in `pack.js`.
'use strict';
var Starter = (function () {
  var NUMBER = 1;
  // The public half of the project's permanent key. Nothing else than what it has signed is ever started.
  var KEY = 'MIICIjANBgkqhkiG9w0BAQEFAAOCAg8AMIICCgKCAgEAzEM2Fsmvh57H2htWa55/9TEhs6vKjmWw45R387ng+sKan7PDoA3TRWN20dVQOofIBDlNWdT9tyed/yA/hQCQCpBLMhEqJDdaCCRtcY7ZnOjn1XOUec4wU1ejAbxf2VErV2tAC1FiyOurKdZHoFZCGX1UcME2vCndSKcRZfjcmRgizmYvPgpDXEYeQoBPGa8oju6BKgWRQ1KQbDY0cQwmL23aUdp2/OaEfaA7OR5MXzT4OYNQBFn838DUk1bMiUg5Q13zGwiXdPhThkx24rqQin1PO1NjGA8ivjH7wox7XzLcEj8AEytn/NDQu4mW6KZo4xCr5lcoBzyl4ueqT+PghdQmRwfhK26DQe1U0I7ywBh0BFIIEIDtFxOHDjCVFBlr+KetvIGMr40UwRk8GteN8zmYzKrVqtHitCPbuu0CaclHSeYweFR9Yt4YxHTZuFXOBGLOyOUB+O4OZXC4c9XJ+fqHjorviTIC65x4/Dzu+VqdbXOuPL5rM3iHTpiVxi3DZdX2VBQlFQUof0n6uX/5u1tMsco5zJBgb8eIKHZ85XiOppCqaWWux9SWtkNlXjdfYPvlCchAlz42hpTQd7lyWUOJ+TRmNTFm76XkFJYGi36tz/t15MCGNE7xS/hj1bDOV3zw0MO+iD11dOC6EHV8xPzR0tWDluPCv/z7rwOU6OMCAwEAAQ==';
  var page = document.documentElement, installed = page.getAttribute('data-version');
  var base = null, notes = {}, begun = false, up = false, wrong = '', able = null;
  var own = null; // the fetched version that runs, or null if it is the installed one
  var me = { number: NUMBER, version: installed, installed: installed, refused: null, ran: 0 };

  function later(a, b) {
    a = a.split('.').map(Number);
    b = b.split('.').map(Number);
    return (a[0] - b[0] || a[1] - b[1] || a[2] - b[2]) > 0;
  }
  function text(bytes) { return new TextDecoder().decode(bytes); }
  function plain(s) { return Uint8Array.from(atob(s), function (c) { return c.charCodeAt(0); }); }

  // A version is one file: the signature in a line of its own, and what is signed: a line that tells what is
  // in it, then all its files.
  function read(bytes) {
    var way = { name: 'RSASSA-PKCS1-v1_5', hash: 'SHA-256' }, end = bytes.indexOf(10), all = bytes.subarray(end + 1);
    return Promise.resolve().then(function () {
      return crypto.subtle.importKey('spki', plain(KEY), way, false, ['verify']);
    }).then(function (key) {
      return crypto.subtle.verify(way.name, key, plain(text(bytes.subarray(0, end))), all);
    }).then(function (right) {
      if (!right) throw new Error('the signature is wrong');
      var at = all.indexOf(10) + 1, head = JSON.parse(text(all.subarray(0, at))), files = {};
      if (head.app !== 'IPanaTV for Samsung TVs' || !/^\d+\.\d+\.\d+$/.test(head.version)) throw new Error('it is something else');
      if (head.needs > NUMBER) throw new Error('it has to be installed');
      head.files.forEach(function (f) { files[f.name] = all.subarray(at, at + f.size); at += f.size; });
      if (at !== all.length) throw new Error('it is not whole');
      return { version: head.version, run: head.run, files: files };
    });
  }

  // The versions are kept in a database of their own: 'app 1.2.3' is the file, 'note 1.2.3' how it went.
  function open() {
    return new Promise(function (then, fail) {
      var r = indexedDB.open('ipanatv-app', 1);
      r.onupgradeneeded = function () { r.result.createObjectStore('all'); };
      r.onerror = r.onblocked = function () { fail(r.error || new Error('blocked')); };
      r.onsuccess = function () { then(r.result); };
    });
  }
  function shelf(change, work) {
    return new Promise(function (then, fail) {
      // Newer engines would otherwise say that it is done before it is on the disk.
      var t = change ? base.transaction('all', 'readwrite', { durability: 'strict' }) : base.transaction('all'), r = work(t.objectStore('all'));
      t.oncomplete = function () { then(r && r.result); };
      t.onerror = t.onabort = function () { fail(t.error || new Error('not saved')); };
    });
  }
  function keepNote(version) { return shelf(true, function (s) { s.put(notes[version], 'note ' + version); }); }
  function refuse(version, why) {
    notes[version] = { refused: String(why).slice(0, 200) };
    return shelf(true, function (s) { s.put(notes[version], 'note ' + version); s.delete('app ' + version); });
  }

  // The newest version that may be started, or nothing.
  function choose() {
    var there = [];
    return open().then(function (b) {
      base = b;
      return shelf(false, function (s) {
        s.getAllKeys().onsuccess = function (e) {
          e.target.result.forEach(function (k) {
            var version = k.split(' ')[1];
            if (k.indexOf('app ') === 0) there.push(version);
            else s.get(k).onsuccess = function (e) { notes[version] = e.target.result; };
          });
        };
      });
    }).then(function () {
      // What is not newer than the installed one is of no use any more.
      var old = there.concat(Object.keys(notes)).filter(function (v) { return !later(v, installed); });
      there = there.filter(function (v) { return old.indexOf(v) < 0; }).sort(function (a, b) { return later(a, b) ? -1 : 1; });
      old.forEach(function (v) { delete notes[v]; });
      if (old.length) return shelf(true, function (s) { old.forEach(function (v) { s.delete('app ' + v); s.delete('note ' + v); }); });
    }).then(function next() {
      var version = there.shift();
      if (!version) return null;
      var note = notes[version] = notes[version] || {};
      // One that was begun again and again and never came up.
      if ((note.tries || 0) >= (note.good ? 3 : 2)) return refuse(version, 'it did not come up').then(next);
      return shelf(false, function (s) { return s.get('app ' + version); }).then(read).catch(function () {
        // Damaged on the TV. It may be fetched again.
        return shelf(true, function (s) { s.delete('app ' + version); }).then(function () { return null; });
      }).then(function (app) {
        if (!app || app.version !== version) return next();
        if (begun) return null;
        note.tries = (note.tries || 0) + 1;
        return keepNote(version).then(function () { return app; });
      });
    });
  }

  function add(kind, set) {
    var e = document.createElement(kind);
    Object.keys(set).forEach(function (k) { e[k] = set[k]; });
    document.head.appendChild(e);
  }
  function start(app) {
    if (begun) return;
    begun = true;
    Object.keys(notes).forEach(function (v) { if (notes[v].refused && later(v, app ? app.version : installed) && (!me.refused || later(v, me.refused.version))) me.refused = { version: v, why: notes[v].refused }; });
    if (!app) {
      page.getAttribute('data-run').split(' ').forEach(function (name) {
        if (/\.css$/.test(name)) add('link', { rel: 'stylesheet', href: name });
        else add('script', { async: false, src: name });
      });
      return;
    }
    own = app;
    me.version = app.version;
    window.addEventListener('error', function (e) { if (!up && e.message) wrong = wrong || e.message; });
    var scripts = 0;
    app.run.forEach(function (name) {
      var code = text(app.files[name]);
      if (/\.css$/.test(name)) return add('style', { textContent: code });
      scripts++;
      add('script', { textContent: code + '\n;Starter.ran++;\n//# sourceURL=' + name });
    });
    if (me.ran !== scripts) return giveUp(wrong || 'the TV did not run it');
    // Seconds in which it is on the screen and has not come up.
    var waited = 0, timer = setInterval(function () {
      if (up) return clearInterval(timer);
      if (!document.hidden && ++waited >= 60) { clearInterval(timer); me.failed(wrong || 'it did not come up'); }
    }, 1000);
  }
  function giveUp(why) {
    var version = me.version;
    function again() { location.reload(); }
    refuse(version, why).then(again, again);
  }

  // A file of the version that runs, as bytes, or null.
  me.file = function (name, then) {
    if (own) return setTimeout(function () { then(own.files[name] || null); }, 0);
    var x = new XMLHttpRequest();
    x.open('GET', name);
    x.responseType = 'arraybuffer';
    x.onload = function () { then((!x.status || x.status === 200) && x.response ? new Uint8Array(x.response) : null); };
    x.onerror = function () { then(null); };
    x.send();
  };
  // The core on a thread of its own.
  me.worker = function () {
    if (!own) return new Worker('core.js');
    var w = new Worker('worker.js');
    w.postMessage({ code: text(own.files['core.js']) });
    return w;
  };
  // The version that runs says: it has come up; it can be used; it can't. After "failed" the one before it starts,
  // unless this one has worked before. Returns whether that happens.
  me.well = function () {
    up = true;
    if (own && notes[me.version].tries) { notes[me.version].tries = 0; keepNote(me.version).catch(function () {}); }
  };
  me.good = function () {
    me.well();
    if (own && !notes[me.version].good) { notes[me.version].good = true; keepNote(me.version).catch(function () {}); }
  };
  me.failed = function (why) {
    if (!own || notes[me.version].good) return false;
    giveUp(why);
    return true;
  };
  // Why this TV can't start fetched versions, or nothing if it can.
  me.able = function () {
    return able = able || new Promise(function (then) {
      if (!base) return then('no database');
      if (!window.crypto || !crypto.subtle) return then('no signatures');
      var ran = me.ran;
      add('script', { textContent: 'Starter.ran++;' });
      if (me.ran === ran) return then('no scripts');
      me.ran = ran;
      try {
        var w = new Worker('worker.js'), done = function (why) { clearTimeout(limit); w.terminate(); then(why); };
        var limit = setTimeout(function () { done('no answer from a worker'); }, 10000);
        w.onmessage = function () { done(''); };
        w.onerror = function (e) { if (e.preventDefault) e.preventDefault(); done('no scripts in a worker'); };
        w.postMessage({ code: 'self.postMessage(1)' });
      } catch (e) { then('no workers'); }
    });
  };
  // 'here' if that version is kept and starts next time, 'refused' if it did not come up, or nothing.
  me.has = function (version) {
    if (notes[version] && notes[version].refused) return Promise.resolve('refused');
    if (!base) return Promise.resolve('');
    return shelf(false, function (s) { return s.getKey('app ' + version); }).then(function (k) { return k ? 'here' : ''; });
  };
  // Keeps a newer version for the next start, beside the one that runs now. Fails if anything is wrong with it.
  me.keep = function (bytes, version) {
    return read(bytes).then(function (app) {
      if (app.version !== version || !later(version, me.version)) throw new Error('it is not that version');
      return shelf(true, function (s) {
        s.getAllKeys().onsuccess = function (e) {
          e.target.result.forEach(function (k) { if (k.indexOf('app ') === 0 && k !== 'app ' + me.version) s.delete(k); });
          s.put(bytes, 'app ' + version);
        };
      });
    });
  };

  // Whatever is wrong with what was fetched, the installed one starts.
  setTimeout(function () { start(null); }, 5000);
  try { choose().then(start, function () { start(null); }); } catch (e) { start(null); }
  return me;
})();
