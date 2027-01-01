/*
 * A pretend Samsung TV for the tests: a clock that is moved by hand, `webapis.avplay` with the states
 * and rules of Samsung's description, and `tizen`. It is loaded into the page before the player.
 *
 * - Every call in a wrong state throws InvalidStateError and is counted in `TV.wrong`.
 * - While it prepares or seeks, only stop, close and getState are allowed.
 * - `TV.most` is the largest number of connections that were open at once.
 */
(function () {
  'use strict';

  // The clock

  let time = 1000;
  let ids = 1;
  let timers = [];
  const real = { setTimeout: window.setTimeout.bind(window) };
  const timer = function (f, ms, every) {
    timers.push({ id: ids, at: time + Math.max(every ? 1 : 0, ms || 0), f: f, every: every ? Math.max(1, ms) : 0 });
    return ids++;
  };
  const stop = function (id) { timers = timers.filter(function (t) { return t.id !== id; }); };
  window.setTimeout = function (f, ms) { return timer(f, ms, false); };
  window.setInterval = function (f, ms) { return timer(f, ms, true); };
  window.clearTimeout = window.clearInterval = stop;
  Object.defineProperty(window.performance, 'now', { value: function () { return time; }, configurable: true });

  /** Lets promises go on, which no clock holds up. */
  function rest() {
    let p = Promise.resolve();
    for (let i = 0; i < 12; i++) p = p.then(function () {});
    return p;
  }

  async function pass(ms) {
    const end = time + ms;
    await rest();
    for (;;) {
      const due = timers.filter(function (t) { return t.at <= end; }).sort(function (a, b) { return a.at - b.at || a.id - b.id; })[0];
      if (!due) break;
      time = Math.max(time, due.at);
      if (due.every) due.at += due.every; else stop(due.id);
      due.f();
      await rest();
    }
    time = end;
  }

  // The player

  const TV = window.TV = {
    pass: pass, rest: rest, now: function () { return time; },
    // Errors that nobody caught
    calls: [], wrong: [], errors: [], open: 0, most: 0, opened: [], keys: [], saver: null,
    // How this TV and provider behave. `plans` is used up by one opening after the other.
    media: {}, plans: [],
    defaults: {
      prepare: 800, fail: '', silentPrepare: false, seekTime: 200, seekIgnored: 0, seekSilent: false, duration: 3600000, tracks: null, current: null,
      stubborn: false, script: [], restore: '', zeroClock: false
    },
    hidden: false
  };

  window.addEventListener('error', function (e) { if (e.message) TV.errors.push(e.message); });
  window.addEventListener('unhandledrejection', function (e) { TV.errors.push('unhandled: ' + e.reason); });

  let state = 'NONE';
  let busy = '';
  let life = 0;
  let link = '';
  let plan = null;
  let at = 0;
  let listener = {};
  let clock = 0;
  let stalled = false;
  let connected = false;
  let suspended = null;
  let chosen = {};
  let sent = {};

  function fail(name, message) {
    const e = new Error(message);
    e.name = name;
    return e;
  }

  function need(name, states) {
    TV.calls.push(name);
    if (busy) {
      TV.wrong.push(name + ' while it ' + busy);
      throw fail('InvalidAccessError', name + ' is not allowed now');
    }
    if (states.indexOf(state) < 0) {
      TV.wrong.push(name + ' in ' + state);
      throw fail('InvalidStateError', name + ' is not allowed in ' + state);
    }
  }

  function connect() {
    if (connected) return;
    connected = true;
    TV.open++;
    TV.most = Math.max(TV.most, TV.open);
  }

  function release() {
    if (connected) TV.open--;
    connected = false;
  }

  function tell(name) {
    const args = Array.prototype.slice.call(arguments, 1);
    if (listener[name]) listener[name].apply(null, args);
  }

  function later(ms, f) {
    const mine = life;
    timer(function () { if (mine === life) f(); }, ms, false);
  }

  function run() {
    stop(clock);
    clock = timer(function () {
      if (state !== 'PLAYING' || busy || stalled) return;
      const before = at;
      at += 500;
      if (plan.duration > 0 && at >= plan.duration) {
        at = plan.duration;
        release();
        stop(clock);
        tell('oncurrentplaytime', at);
        tell('onstreamcompleted');
        return;
      }
      tell('oncurrentplaytime', plan.zeroClock ? 0 : at);
      plan.script.forEach(function (s) {
        if (s.at > before && s.at <= at && (s.track === undefined || s.track === chosen.TEXT)) tell('onsubtitlechange', s.ms, s.text, s.type === undefined ? '0' : s.type, s.attributes || []);
      });
    }, 500, true);
  }

  const every = ['NONE', 'IDLE', 'READY', 'PLAYING', 'PAUSED'];
  const live = ['READY', 'PLAYING', 'PAUSED'];

  const avplay = {
    open: function (url) {
      need('open', ['NONE', 'IDLE']);
      if (connected) TV.wrong.push('open while connected');
      if (!/^https?:/.test(url)) throw fail('InvalidValuesError', 'open: ' + url);
      TV.opened.push(url);
      link = url;
      plan = Object.assign({}, TV.defaults, TV.plans.length ? TV.plans.shift() : {});
      state = 'IDLE';
      at = 0;
      stalled = false;
      chosen = {};
      life++;
      sent = {};
    },
    close: function () {
      TV.calls.push('close');
      life++;
      busy = '';
      stop(clock);
      release();
      state = 'NONE';
      listener = {};
      suspended = null;
    },
    stop: function () {
      TV.calls.push('stop');
      life++;
      busy = '';
      stop(clock);
      release();
      if (state !== 'NONE') state = 'IDLE';
    },
    getState: function () { return state; },
    getVersion: function () { return '1.0 pretend'; },
    setListener: function (l) { need('setListener', every); listener = l; },
    setDisplayRect: function (x, y, w, h) {
      need('setDisplayRect', ['IDLE', 'READY', 'PLAYING', 'PAUSED']);
      if (TV.smallOnly && (x < 0 || y < 0)) throw fail('InvalidValuesError', 'out of the screen');
      TV.rect = [x, y, w, h];
    },
    setDisplayMethod: function (m) { need('setDisplayMethod', ['IDLE', 'READY', 'PLAYING', 'PAUSED']); TV.method = m; },
    setStreamingProperty: function (k, v) { need('setStreamingProperty', ['IDLE']); sent[k] = v; TV.sent = sent; },
    getStreamingProperty: function () { need('getStreamingProperty', live); return '8000000'; },
    setBufferingParam: function (option, unit, amount) {
      need('setBufferingParam', ['IDLE']);
      if (amount < 4) throw fail('InvalidValuesError', 'less than 4 s');
      TV.buffer = amount;
    },
    prepareAsync: function (good, bad) {
      need('prepareAsync', ['IDLE']);
      connect();
      busy = 'prepares';
      if (plan.silentPrepare) return;
      later(50, function () { tell('onbufferingstart'); });
      later(plan.prepare, function () {
        busy = '';
        if (plan.fail) {
          release();
          state = 'IDLE';
          if (plan.failBy === 'onerror') tell('onerror', plan.fail); else bad(fail(plan.fail, 'could not open ' + link));
          return;
        }
        state = 'READY';
        tell('onbufferingcomplete');
        good();
      });
    },
    play: function () {
      need('play', live);
      state = 'PLAYING';
      run();
    },
    pause: function () { need('pause', ['PLAYING', 'PAUSED']); state = 'PAUSED'; },
    seekTo: function (ms, good, bad) {
      need('seekTo', ['IDLE', 'READY', 'PLAYING', 'PAUSED']);
      if (ms !== Math.floor(ms)) throw fail('TypeMismatchError', 'not a whole number');
      busy = 'seeks';
      TV.seeks = (TV.seeks || []).concat(ms);
      if (plan.seekSilent) { later(plan.seekTime, function () { busy = ''; at = ms; }); return; }
      later(plan.seekTime, function () {
        busy = '';
        if (plan.seekIgnored > 0) plan.seekIgnored--; else at = ms;
        if (plan.seekFails) bad(fail('PLAYER_ERROR_SEEK_FAILED', '')); else good();
      });
    },
    getCurrentTime: function () { need('getCurrentTime', live); return at; },
    getDuration: function () { need('getDuration', live); return plan.duration; },
    getTotalTrackInfo: function () { need('getTotalTrackInfo', live); return plan.tracks || []; },
    getCurrentStreamInfo: function () { need('getCurrentStreamInfo', live); return plan.current || []; },
    setSelectTrack: function (type, index) {
      need('setSelectTrack', plan.stubborn ? ['PLAYING'] : ['PLAYING', 'PAUSED']);
      if (plan.refuse === index) throw fail('PLAYER_ERROR_INVALID_PARAMETER', 'no such track');
      if (type !== 'AUDIO' && type !== 'TEXT') throw fail('TypeMismatchError', type);
      chosen[type] = index;
      TV.chosen = Object.assign({}, chosen);
    },
    setSilentSubtitle: function () { TV.wrong.push('setSilentSubtitle is not to be used'); },
    suspend: function () {
      need('suspend', live);
      suspended = { state: state, at: at };
      state = 'NONE';
      life++;
      stop(clock);
      release();
    },
    restoreAsync: function (url, ms, prepare, good, bad) {
      need('restoreAsync', ['NONE', 'PLAYING', 'PAUSED']);
      if (!suspended) throw fail('InvalidStateError', 'nothing to restore');
      connect();
      TV.restored = [url, ms, prepare];
      busy = 'restores';
      later(600, function () {
        busy = '';
        if (plan.restore) { release(); return bad(fail(plan.restore, '')); }
        state = suspended.state;
        at = ms || suspended.at;
        chosen = {};
        suspended = null;
        run();
        good();
      });
    }
  };

  // What happens to it

  TV.lose = function (error) { release(); stop(clock); tell('onerror', error || 'PLAYER_ERROR_CONNECTION_FAILED'); };
  TV.finish = function () { release(); stop(clock); tell('onstreamcompleted'); };
  TV.stall = function (says) { stalled = true; if (says) { tell('onbufferingstart'); tell('onbufferingprogress', 10); } };
  TV.flow = function (says) { stalled = false; if (says) tell('onbufferingcomplete'); };
  TV.event = function (type, data) { tell('onevent', type, data); };
  TV.subtitle = function (ms, text, type, attributes) { tell('onsubtitlechange', ms, text, type === undefined ? '0' : type, attributes || []); };
  TV.state = function () { return state; };
  TV.at = function () { return at; };
  TV.chosenNow = function () { return chosen; };
  TV.place = function (ms) { at = ms; };
  TV.plan = function () { return plan; };
  TV.listener = function () { return listener; };

  Object.defineProperty(document, 'hidden', { get: function () { return TV.hidden; }, configurable: true });
  TV.hide = function (yes) { TV.hidden = yes; document.dispatchEvent(new Event('visibilitychange')); };

  window.webapis = {
    avplay: avplay,
    appcommon: {
      AppCommonScreenSaverState: { SCREEN_SAVER_OFF: 0, SCREEN_SAVER_ON: 1 },
      setScreenSaver: function (s) { TV.saver = s; }
    },
    productinfo: { getRealModel: function () { return 'PRETEND55'; }, getModel: function () { return '20_PRETEND'; } }
  };
  window.tizen = {
    tvinputdevice: { registerKey: function (k) { if (k === 'Caption') throw fail('InvalidValuesError', 'no such key'); TV.keys.push(k); } },
    systeminfo: { getCapability: function () { return '5.5'; } }
  };

  // The rest of the app

  const Main = window.Main = {
    records: [], prefers: [], closed: [], sources: 0, last: null, stepTime: 0, sourceTime: 0,
    channel: function (n) { return { row: n, key: 'channel ' + n, title: 'Channel ' + n, live: true, start: 0, length: 0, url: 'http://line.example.com:8080/live/alice/s3cretpass/' + n + '.ts', next: '', earlier: false, autoNext: false, audio: '', subtitle: '', agent: '' }; },
    film: function (more) { return Object.assign({ row: 5, key: 'film', title: 'A Made-up Film', live: false, start: 0, length: 0, url: 'http://line.example.com:8080/movie/alice/s3cretpass/77001.mkv', next: '', earlier: false, autoNext: false, audio: '', subtitle: '', agent: '' }, more || {}); },
    episode: function (n, more) { return Main.film(Object.assign({ row: n, key: 'episode ' + n, title: 'A Made-up Series  S1 E' + n, url: 'http://line.example.com:8080/series/alice/s3cretpass/' + (500 + n) + '.mkv', next: 'S1 E' + (n + 1) + '  The One After', earlier: n > 1, autoNext: true }, more || {})); }
  };
  const wait = function (ms, x) { return new Promise(function (done) { if (ms) timer(function () { done(x); }, ms); else done(x); }); };
  Main.around = {
    record: function (play, position, length) { Main.records.push([play.key, position, length]); },
    prefer: function (sub, lang) { Main.prefers.push([sub, lang]); },
    step: function (play, forward) { const n = play.row + (forward ? 1 : -1); return wait(Main.stepTime, n < 1 ? null : Main.channel(n)); },
    beside: function (play, forward) { return wait(0, Main.noBeside ? null : Main.episode(play.row + (forward ? 1 : -1))); },
    lastChannel: function () { return wait(0, Main.last); },
    onNow: function () { return wait(0, Main.now || { title: '', facts: '', text: '', part: -1 }); },
    source: function (key, url) { Main.sources++; return wait(Main.sourceTime, Main.address || url); },
    buffer: 2000,
    colours: { bg: '#14161a', panel: '#1c1e22', raised: '#292b2e', line: '#3a3c40', text: '#ffffff', muted: '#a6a8ad', accent: '#ffc24a', accentLine: '#ffc24a', ink: '#14161a', alert: '#ff6b60', onPicture: '#ffc24a' },
    closed: function (play) { Main.closed.push(play.key); }
  };
  document.addEventListener('keydown', function (e) { if (Player.isOpen) Main.used = Player.key(e.keyCode); });
  /** Presses a key as a remote control does. */
  window.press = async function (code, times, gap) {
    for (let i = 0; i < (times || 1); i++) {
      const e = new Event('keydown', { bubbles: true });
      e.keyCode = code;
      e.repeat = false;
      document.body.dispatchEvent(e);
      await pass(gap === undefined ? 200 : gap);
    }
    return Main.used;
  };
  window.hold = async function (code, ms) {
    for (let t = 0; t < ms; t += 50) {
      const e = new Event('keydown', { bubbles: true });
      e.keyCode = code;
      e.repeat = t > 0;
      document.body.dispatchEvent(e);
      await pass(t ? 50 : 450);
    }
  };
  /** The buttons below the picture. */
  window.named = function () { return [].map.call(document.querySelectorAll('.pv-button-name'), function (e) { return e.textContent; }).join(', '); };
  window.said = function (name) {
    const e = document.querySelector('#player .' + name);
    if (!e) return null;
    for (let x = e; x && x.id !== 'player'; x = x.parentNode) if (x.style.display === 'none') return null;
    return e.textContent;
  };
  window.lines = function () { return Array.prototype.map.call(document.querySelectorAll('.pv-cue'), function (e) { return Array.prototype.map.call(e.children, function (d) { return d.textContent; }).join('|'); }); };
  window.real = real;
})();
