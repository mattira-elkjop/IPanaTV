/* A pretend Samsung TV in real time, for trying the whole app: what it keeps outlives a reload, and the
 * player goes on by itself. The states and rules of the player are tested with `avplay.js`. */
(function () {
  'use strict';
  function kept(name) { return JSON.parse(localStorage.getItem(name) || '{}'); }
  function keep(name, all) { localStorage.setItem(name, JSON.stringify(all)); }
  function error(name) { const e = new Error(name); e.name = name; return e; }
  const files = {
    pathExists: function (p) { return p in kept('tv-files'); },
    openFile: function (p, how) {
      if (how === 'r' && !files.pathExists(p)) throw error('NotFoundError');
      let data = how === 'r' ? Uint8Array.from(atob(kept('tv-files')[p]), function (c) { return c.charCodeAt(0); }) : null;
      return {
        readData: function () { return data; },
        writeData: function (d) { data = d; },
        flush: function () {},
        sync: function () {},
        close: function () {
          if (how !== 'w') return;
          let s = '';
          data.forEach(function (b) { s += String.fromCharCode(b); });
          const all = kept('tv-files');
          all[p] = btoa(s);
          keep('tv-files', all);
        }
      };
    }
  };
  window.tizen = {
    filesystem: files,
    keymanager: {
      saveData: function (name, data, password, ok) { const all = kept('tv-keys'); all[name] = data; keep('tv-keys', all); setTimeout(ok, 0); },
      getData: function (a) { if (window.noKeys || localStorage.getItem('tv-shut')) throw error('UnknownError'); const all = kept('tv-keys'); if (!(a.name in all)) throw error('NotFoundError'); return all[a.name]; },
      getDataAliasList: function () { const all = Object.keys(kept('tv-keys')); if (!all.length) throw error('NotFoundError'); return all.map(function (name) { return { name: name }; }); }
    },
    tvinputdevice: { registerKey: function () {} },
    application: { getCurrentApplication: function () { return { exit: function () { window.left = true; } }; } },
    systeminfo: { getCapability: function () { return '5.5'; } }
  };
  if (localStorage.getItem('no-versions')) {
    const open = indexedDB.open.bind(indexedDB);
    indexedDB.open = function (name, n) { if (name === 'ipanatv-app') throw error('UnknownError'); return open(name, n); };
  }
  if (localStorage.getItem('no-workers')) window.Worker = function () { throw error('SecurityError'); };
  let state = 'NONE', at = 0, since = 0, listener = {}, tick = null;
  const long = 600000;
  const now = function () { return state === 'PLAYING' ? Math.min(long, at + Date.now() - since) : at; };
  window.played = [];
  const av = {
    open: function (url) { window.played.push(url); state = 'IDLE'; at = 0; },
    close: function () { state = 'NONE'; clearInterval(tick); },
    stop: function () { at = 0; state = 'IDLE'; clearInterval(tick); },
    getState: function () { return state; },
    setListener: function (l) { listener = l; },
    prepareAsync: function (ok) { setTimeout(function () { state = 'READY'; ok(); }, 100); },
    play: function () { since = Date.now(); state = 'PLAYING'; clearInterval(tick); tick = setInterval(function () { if (listener.oncurrentplaytime) listener.oncurrentplaytime(now()); }, 500); },
    pause: function () { at = now(); state = 'PAUSED'; },
    seekTo: function (ms, ok) { at = ms; since = Date.now(); if (ok) setTimeout(ok, 50); },
    jumpForward: function (ms) { at = now() + ms; since = Date.now(); },
    getCurrentTime: now,
    getDuration: function () { return long; },
    getTotalTrackInfo: function () { return [{ index: 0, type: 'VIDEO', extra_info: '{"fourCC":"H264","Width":"1920","Height":"1080"}' }, { index: 1, type: 'AUDIO', extra_info: '{"language":"eng","fourCC":"AACL"}' }]; },
    getCurrentStreamInfo: function () { return av.getTotalTrackInfo(); }
  };
  ['setDisplayRect', 'setDisplayMethod', 'setBufferingParam', 'setTimeoutForBuffering', 'setStreamingProperty', 'setSelectTrack', 'setSpeed', 'setSilentSubtitle', 'suspend', 'restoreAsync', 'setExternalSubtitlePath'].forEach(function (n) { av[n] = function () {}; });
  window.webapis = {
    avplay: av,
    appcommon: { AppCommonScreenSaverState: { SCREEN_SAVER_OFF: 0, SCREEN_SAVER_ON: 1 }, setScreenSaver: function () {} },
    network: { getIp: function () { return '127.0.0.9'; } },
    productinfo: { getRealModel: function () { return 'Pretend'; } }
  };
})();
