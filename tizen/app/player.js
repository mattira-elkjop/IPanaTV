/*
 * The player page for Samsung TVs, around Samsung's own player (AVPlay).
 *
 * Plain script for Chromium 69 and later: ES2018 at most, no libraries. One global, `Player`:
 * open(play, around), close(), key(code), isOpen, details().
 *
 * What it takes care of:
 * - One connection to the provider at a time: AVPlay is stopped and closed before it opens anything.
 * - Everything AVPlay does later is only listened to if it belongs to the stream that is open now (`turn`).
 * - AVPlay allows no other call while it seeks, so what is wanted meanwhile waits in `want` for `settle`.
 * - Subtitles come as text from AVPlay and are drawn here. Whether they are shown is decided here only.
 */
(function () {
  'use strict';

  // How often it connects again before it asks the user, and in milliseconds how long it waits.
  const MOST = 6;
  const NO_ANSWER = 30000;
  const NO_DATA = 15000;
  // So many episodes start by themselves until somebody touches the remote control.
  const ALONE = 3;

  const KEY = {
    LEFT: 37, UP: 38, RIGHT: 39, DOWN: 40, OK: 13, BACK: 10009, ESCAPE: 27,
    PLAY: 415, PAUSE: 19, PLAY_PAUSE: 10252, STOP: 413, REWIND: 412, FORWARD: 417, EARLIER: 10232, NEXT: 10233,
    CHANNEL_UP: 427, CHANNEL_DOWN: 428, LAST_CHANNEL: 10190, INFO: 457, TOOLS: 10135, CAPTION: 10221, GUIDE: 458
  };
  const NAMED = ['MediaPlay', 'MediaPause', 'MediaPlayPause', 'MediaStop', 'MediaRewind', 'MediaFastForward', 'MediaTrackPrevious',
    'MediaTrackNext', 'ChannelUp', 'ChannelDown', 'PreviousChannel', 'Info', 'Tools', 'Caption', 'Guide'];

  // Where the TV draws the picture: over everything, or in the corner beside the lists (as in app.css).
  const WHOLE = [0, 0, 1920, 1080];
  const CORNER = [1368, 24, 512, 288];

  // Some TVs leave a small picture black although the sound goes on. Which ones show, only the TV itself can tell.
  const TRIALS = [
    { rect: [440, 24, 1440, 810] },
    { rect: [920, 24, 960, 540] },
    { rect: [1240, 24, 640, 360] },
    { rect: CORNER },
    { rect: CORNER, how: 'PLAYER_DISPLAY_MODE_FULL_SCREEN', name: 'stretched' },
    { rect: CORNER, anew: true, name: 'opened anew' }
  ];

  const SHAPES = [
    { id: 'own', name: 'Original' },
    { id: 'fill', name: 'Fill screen, cuts the edges' },
    { id: 'stretch', name: 'Stretch to fill screen' }
  ];

  // Stays from one title to the next, until the app is closed.
  let shape = 'own';

  // What plays now. All of it is set anew by `take`, and the second part by `begin`.
  let p = null;
  let around = null;
  let session = 0;
  let taken = 0;
  let turn = 0;
  let link = '';
  let position = 0;
  let length = 0;
  let paused = false;
  let still = 0;
  let good = 0;           // it has really played, at this time
  let saved = 0;
  let guard = 0;          // nothing is written down until then, because the place to go on from was not found
  let target = -1;        // where a jump goes
  let jumped = false;     // the jump has been given to the TV
  let byUser = false;
  let tries = 0;
  let again = 0;
  let message = '';
  let told = '';
  let telling = 0;
  let after = 0;          // when the next episode starts or the player closes, after the end of this one
  let alone = 0;
  let on = null;          // what the guide tells about the channel
  let asked = 0;
  let away = '';          // what to do when the app is seen again
  let secrets = [];
  let picked = {};
  let toldPicture = false;
  let toldSound = false;
  let code = 0;           // the provider's answer, such as 403
  let small = false;      // it is in the corner beside the lists
  let base = 0;           // where in a programme of the past the address begins
  let aired = null;       // what is told about that place, and how far one can go
  let airedAt = -1;
  let ahead = 0;          // how much of a channel is fetched ahead
  let flowed = 0;
  let lighter = null;     // copies of the channel that need less, once nothing else is a help
  let sleep = 0;          // when it closes by itself
  let sleepAtEnd = false;

  let opened = false;
  let began = 0;
  let started = 0;
  let first = 0;
  let since = 0;
  let arrive = null;      // the place that it was opened for, until it is known to be there
  let seeking = 0;
  let patience = 0;
  let seekDone = null;
  let sought = 0;
  let buffering = 0;
  let percent = -1;
  let running = 0;
  let moving = 0;
  let beat = 0;
  let clockAt = -1;
  let ticks = 0;
  let tracks = [];
  let tracksRaw = '';
  let looked = 0;
  let current = {};
  let want = { audio: -1, text: -1 };
  let have = { audio: null, text: null };
  let fails = { audio: 0, text: 0 };
  let failedAt = 0;

  // What is on screen
  let ui = null;
  let until = 0;
  let button = -1;
  let buttons = [];
  let offers = {};
  let menu = null;
  let detailsOpen = false;
  let trial = -1;         // the picture test is at this one of TRIALS, or past the last
  let detailsDrawn = 0;
  let timer = 0;
  let goTimer = 0;
  let cues = [];
  let cueTimer = 0;
  let frozen = false;
  let steps = 0;
  let stepped = 0;
  let keyAt = 0;
  let keyLast = 0;
  let repeats = false;
  let waitingFor = false;

  // Changing channels quickly
  let zapTodo = 0;
  let zapBusy = false;
  let zapNext = null;
  let zapTimer = 0;
  let zapAt = 0;
  let zapQuick = false;

  // For the details page
  let log = [];
  let heard = {};

  function now() { return performance.now(); }

  // AVPlay

  function player() {
    try { return window.webapis && window.webapis.avplay || null; } catch (e) { return null; }
  }

  function fault(e) {
    if (!e) return 'unknown';
    if (typeof e === 'string') return e;
    return (e.name || 'Error') + (e.message ? ': ' + e.message : '');
  }

  /** Whether the TV took it. What goes wrong is noted for the details page. */
  function call(name) {
    const args = Array.prototype.slice.call(arguments, 1);
    try {
      const a = player();
      a[name].apply(a, args);
      return true;
    } catch (e) {
      note(name + ' refused', fault(e));
      return false;
    }
  }

  function ask(name, arg) {
    try {
      const a = player();
      return arg === undefined ? a[name]() : a[name](arg);
    } catch (e) {
      return undefined;
    }
  }

  function state() { return String(ask('getState') || 'NONE'); }

  /** Nothing but stopping is allowed while it seeks, or before it is prepared. */
  function free() { return opened && started > 0 && !seeking && away === ''; }

  function saver(allowed) {
    try {
      const c = window.webapis.appcommon;
      const s = c.AppCommonScreenSaverState;
      c.setScreenSaver(allowed ? s.SCREEN_SAVER_ON : s.SCREEN_SAVER_OFF, function () {}, function (e) { note('Screen saver', fault(e)); });
    } catch (e) { /* An old TV without it only shows its own picture after some time. */ }
  }

  function promise(what) {
    try { return Promise.resolve(what()); } catch (e) { return Promise.reject(e); }
  }

  /** Ends the stream and its connection. Has to be safe at any moment. */
  function shut() {
    clearLines();
    seeking = 0;
    seekDone = null;
    started = 0;
    buffering = 0;
    if (!opened) return;
    opened = false;
    call('stop');
    call('close');
    note('Closed');
    saver(true);
  }

  /** Opens the stream where it was left. A channel always begins at the live moment. */
  function begin(fresh) {
    const mine = ++turn;
    shut();
    message = '';
    again = 0;
    first = 0;
    since = 0;
    began = now();
    buffering = 0;
    percent = -1;
    clockAt = -1;
    ticks = 0;
    beat = now();
    arrive = null;
    tracks = [];
    tracksRaw = '';
    current = {};
    want = { audio: -1, text: -1 };
    have = { audio: null, text: null };
    fails = { audio: 0, text: 0 };
    code = 0;
    if (document.hidden) { away = 'anew'; return; }
    around.flow(2);
    if (!fresh) return start(mine);
    if (p.past) return replay(mine);
    promise(function () { return around.source ? around.source(p.key, p.url) : link; }).then(function (url) {
      if (mine !== turn || !p) return;
      if (url) {
        link = String(url);
        hide(link);
      }
      start(mine);
    }, function () {
      if (mine === turn && p) broken('PLAYER_ERROR_CONNECTION_FAILED');
    });
    paint();
  }

  /** Another place in a programme of the past needs another address. */
  function replay(mine) {
    promise(function () { return around.replayAt(p.key, position, target >= 0 ? target : position); }).catch(function () { return null; }).then(function (it) {
      if (mine !== turn || !p) return;
      if (it) {
        link = it.url;
        hide(link);
        base = it.from;
      }
      position = base;
      target = -1;
      start(mine);
    });
    paint();
  }

  function start(mine) {
    if (!player()) return broken('NO_PLAYER');
    const s = state();
    if (s !== 'NONE') {
      call('stop');
      call('close');
    }
    note('Opening', p.live ? 'channel' : 'film or episode');
    opened = true;
    if (!call('open', link)) return broken('PLAYER_ERROR_INVALID_URI');
    call('setListener', listener(mine));
    method = '';
    place(spot());
    if (p.agent) call('setStreamingProperty', 'USER_AGENT', p.agent);
    // AVPlay takes no less than 4 seconds.
    const seconds = Math.max(4, Math.round((p.live ? ahead : 0) / 1000));
    call('setBufferingParam', 'PLAYER_BUFFER_FOR_PLAY', 'PLAYER_BUFFER_SIZE_IN_SECOND', seconds);
    call('setBufferingParam', 'PLAYER_BUFFER_FOR_RESUME', 'PLAYER_BUFFER_SIZE_IN_SECOND', seconds);
    try {
      player().prepareAsync(function () {
        if (mine === turn && p) prepared();
      }, function (e) {
        if (mine !== turn || !p) return;
        note('Prepare failed', fault(e));
        broken(kind(e));
      });
    } catch (e) {
      note('prepareAsync refused', fault(e));
      broken(kind(e));
    }
    paint();
  }

  /** The name of an error, whichever way this TV tells it. */
  function kind(e) {
    const found = /PLAYER_ERROR_[A-Z_]+/.exec(fault(e));
    return found ? found[0] : fault(e).split(':')[0];
  }

  function prepared() {
    note('Prepared', 'after ' + seconds(now() - began));
    learnLength();
    learnTracks();
    applyShape();
    const from = target >= 0 ? target : position;
    if (p.live || p.past || from <= 0) return run();
    target = from;
    jumped = true;
    arrive = { to: from, tries: 0 };
    seek(from, 6000, run);
  }

  function run() {
    started = now();
    beat = now();
    if (!call('play')) return broken('PLAYER_ERROR_INVALID_STATE');
    note('Play');
    saver(false);
    settle();
    paint();
  }

  function seek(to, wait, then) {
    const mine = turn;
    seeking = now();
    patience = wait;
    clearLines();
    const done = function (how) {
      if (mine !== turn || seekDone !== done) return;
      seekDone = null;
      seeking = 0;
      sought = now();
      beat = now();
      note('Seek to ' + clock(to), how);
      if (then) then();
      settle();
      // Asked for while it was still seeking.
      if (target >= 0 && !jumped && !goTimer) go();
    };
    seekDone = done;
    try {
      player().seekTo(Math.round(to), function () { done('done'); }, function (e) { done('failed, ' + fault(e)); });
    } catch (e) {
      done('refused, ' + fault(e));
    }
  }

  function learnLength() {
    if (p.live || p.past) return;
    const ms = Number(ask('getDuration'));
    if (ms > 0 && isFinite(ms)) length = ms;
  }

  function listener(mine) {
    const own = function (f) {
      return function (a, b, c, d) {
        if (mine !== turn || !p) return;
        try { f(a, b, c, d); } catch (e) { note('Own mistake', fault(e)); }
      };
    };
    return {
      onbufferingstart: own(function () {
        note('onbufferingstart');
        buffering = moving = now();
        percent = 0;
        running = 0;
        freeze();
      }),
      onbufferingprogress: own(function (n) {
        n = Number(n);
        if (n !== percent) moving = now();
        percent = n;
      }),
      onbufferingcomplete: own(function () {
        note('onbufferingcomplete', buffering ? 'after ' + seconds(now() - buffering) : '');
        buffering = 0;
        beat = now();
        thaw();
      }),
      onstreamcompleted: own(function () {
        note('onstreamcompleted', 'at ' + clock(position));
        completed();
      }),
      oncurrentplaytime: own(moved),
      onerror: own(function (e) {
        note('onerror', fault(e));
        broken(kind(e));
      }),
      onerrormsg: own(function (e, text) { note('onerrormsg', fault(e) + ' ' + (text || '')); }),
      onevent: own(function (type, data) {
        note('onevent ' + type, shown(data));
        const n = /HTTP/.test(String(type)) && /\b([45]\d\d)\b/.exec(shown(data));
        if (n) code = Number(n[1]);
        if (/RESOLUTION|BITRATE/.test(String(type))) looked = 0;
      }),
      ondrmevent: own(function (type, data) { note('ondrmevent ' + type, shown(data)); }),
      onsubtitlechange: own(line)
    };
  }

  /** The time that the TV tells while it plays. */
  function moved(ms) {
    ms = Number(ms);
    if (!started || seeking || away || !(ms >= 0)) return;
    if (ms !== clockAt) beat = now();
    // Some don't tell that the waiting is over.
    if (buffering && ms > clockAt && clockAt >= 0 && ++running > 3) {
      buffering = 0;
      thaw();
    }
    clockAt = ms;
    ticks++;
    if (!first) {
      if (buffering || !p.live && ms <= 0) return;
      picture();
    }
    if (p.live) return;
    if (target >= 0) {
      // Until a jump has taken effect the TV can still tell the earlier place.
      if (!jumped || Math.abs(ms - target) > 5000 && now() - sought < 1500) return;
      if (arrive && ms < arrive.to - 30000) {
        if (arrive.tries < 2) {
          arrive.tries++;
          return seek(arrive.to, 12000);
        }
        // The place that was kept must not be lost by watching the beginning for a moment.
        guard = now() + 120000;
        tell('This TV could not go to where you stopped, so it plays from ' + clock(ms));
      }
      arrive = null;
      target = -1;
      position = base + ms;
      if (byUser) remember();
      byUser = false;
      return;
    }
    position = base + ms;
  }

  /** The first picture, or the first sound if there is no picture. */
  function picture() {
    first = Math.max(1, now() - began);
    since = now();
    if (!good) {
      good = now();
      if (p.past) around.replayed(p.key, true);
    }
    note('First picture', 'after ' + seconds(first));
    learnLength();
    learnTracks();
    settle();
    paint();
  }

  function completed() {
    const at = target >= 0 && jumped ? target : position;
    // It came to the end while the user was looking for another place.
    if (!p.live && good && target >= 0 && !jumped) return begin(true);
    if (p.live || !good || (length > 0 && at < length * 0.95)) return broken('');
    if (length > 0) position = length;
    target = -1;
    guard = 0;
    remember();
    turn++;
    shut();
    message = '';
    if (!p.next || sleepAtEnd) return Player.close();
    // A night's sleep must not mark a whole season as watched.
    after = now() + (p.autoNext && alone < ALONE ? 8000 : p.autoNext ? 600000 : 20000);
    button = -1;
    menu = null;
    paint();
  }

  /** It did not start, or the connection was lost. */
  function broken(why) {
    if (!p || again || after || message) return;
    remember();
    turn++;
    shut();
    tries++;
    if (p.live) around.flow(3);
    const unable = /NOT_SUPPORTED/.test(why);
    // Nothing of a programme of the past has ever come.
    if (p.past && !good && tries === 2) around.replayed(p.key, false);
    if (p.past && !good && tries >= 3) {
      message = 'No catch-up available for this programme. Press down to go to live';
    } else if (tries >= (unable ? 2 : why === 'NO_PLAYER' ? 1 : MOST)) {
      message = words(why);
    } else {
      message = good ? 'The stream stopped. Reconnecting…' : unable ? 'This did not start. Trying again…' : 'No answer from the provider. Trying again…';
      again = now() + (p.live && tries === 1 && good ? 500 : tries * 2000);
    }
    note('Broken off', (why || 'the stream ended') + ', try ' + tries);
    paint();
  }

  /** What happened, and what to do next. */
  function words(why) {
    const retry = 'press OK to try again';
    if (why === 'NO_PLAYER') return 'The TV’s own player does not answer. Restart the TV, then ' + retry + '.';
    if (code === 401 || code === 403) return 'The provider refused this (' + code + '). Stop it on your other devices, then ' + retry + '.';
    if (code === 404 || /NO_SUCH_FILE|INVALID_URI/.test(why)) return 'The provider does not have this any more. Refresh the playlist, or ' + retry + '.';
    if (code >= 500) return 'The provider has a problem (' + code + '). Wait a moment, then ' + retry + '.';
    if (/NOT_SUPPORTED/.test(why)) return 'This TV can’t play this kind of video. Try another version of it, or ' + retry + '.';
    if (/CONNECTION/.test(why) || !why) return 'The provider does not answer. Check the internet connection, then ' + retry + '.';
    return 'This can’t be played right now. Choose something else, or ' + retry + '.';
  }

  /** Writes down the place, if there was anything to watch. */
  function remember() {
    if (!p || !good || arrive || now() < guard) return;
    saved = now();
    try { around.record(p, p.live ? 0 : Math.round(position), p.live ? 0 : Math.round(length)); } catch (e) { note('Own mistake', fault(e)); }
  }

  /** Makes the TV do what is wanted, as soon as it can be asked. */
  function settle() {
    if (!free()) return;
    const s = state();
    if (s !== 'PLAYING' && s !== 'PAUSED' && s !== 'READY') return;
    choose('AUDIO', 'audio');
    choose('TEXT', 'text');
    if (paused && s === 'PLAYING' && first) {
      if (call('pause')) {
        note('Pause');
        saver(true);
        freeze();
      }
    } else if (!paused && s !== 'PLAYING') {
      if (call('play')) {
        note('Play');
        saver(false);
        beat = now();
        if (!buffering) thaw();
      }
    }
  }

  function choose(type, what) {
    const id = want[what];
    if (id < 0 || have[what] === id || now() - failedAt < 900) return;
    if (call('setSelectTrack', type, id)) {
      note('Chosen ' + type, 'track ' + id);
      have[what] = id;
      if (what === 'text') {
        clearLines();
        const h = heardOf(id);
        if (!h.since) h.since = now();
      } else current.audio = id;
      return;
    }
    failedAt = now();
    // Some TVs only take it once it plays.
    if (first && !paused && ++fails[what] >= 4) {
      const t = track(id);
      have[what] = id;
      if (what === 'text') want.text = -1;
      tell('This TV could not change to ' + (t ? t.name : 'that') + '. Choose another one');
    }
  }

  function setPaused(to) {
    paused = to;
    still = now();
    settle();
    remember();
    show();
  }

  // Where the picture was put last. A TV may leave a small picture black if it is told more than has changed, or
  // before the page has made room for it.
  let method = '', lies = '';
  function place(rect) {
    lies = rect.join(' ');
    return call('setDisplayRect', rect[0], rect[1], rect[2], rect[3]);
  }

  function spot() { return trial >= 0 ? (TRIALS[trial] || { rect: WHOLE }).rect : small ? CORNER : WHOLE; }

  /** The picture test: what plays is shown small in several ways, one after the other. -1 ends it. */
  function tryOut(n) {
    clearTimeout(trialTimer);
    trial = n;
    const t = TRIALS[n];
    const old = document.getElementById('pv-trial');
    if (old) old.parentNode.removeChild(old);
    const video = ui.root.firstChild;
    ['left', 'top', 'width', 'height'].forEach(function (k, i) { video.style[k] = t ? t.rect[i] + 'px' : ''; });
    if (n >= 0) {
      const page = make('div', '', ui.root);
      page.id = 'pv-trial';
      const hole = make('div', t ? 'pv-hole' : 'pv-hole pv-none', page);
      if (t) ['left', 'top', 'width', 'height'].forEach(function (k, i) { hole.style[k] = t.rect[i] + 'px'; });
      const letter = 'ABCDEF'.charAt(n);
      make('div', 'pv-trial-name', page).textContent = t ? 'Picture ' + letter + ' of A–F' : 'Which letters had a moving picture?';
      make('div', '', page).textContent = t ? t.rect[2] + ' × ' + t.rect[3] + (t.name ? ', ' + t.name : '') + '. Does the picture move in the frame? Note the letter.  OK: next  ·  Back: end' : 'Send the letters to the maker of IPanaTV.  Back: end';
      if (t) trialTimer = setTimeout(function () { tryOut(n + 1); }, 12000);
    }
    if (t && t.anew) begin(true); else if (free()) applyShape();
    paint();
  }
  let trialTimer = 0;

  // The trial of live subtitles: the app reads the channel by itself, and the web engine plays it.
  let live = null, liveTimer = 0;
  function tryLive(yes) {
    if (!yes === !live) return;
    if (!yes) {
      clearInterval(liveTimer);
      live.page.parentNode.removeChild(live.page);
      live.it.stop();
      live = null;
      // Some providers take a moment until the connection counts as ended.
      if (p) { const mine = turn; paint(); setTimeout(function () { if (mine === turn && p) begin(true); }, 400); }
      return;
    }
    turn++;
    clearTimeout(goTimer);
    goTimer = 0;
    again = 0;
    message = '';
    shut();
    saver(false);
    note('Trial of live subtitles');
    const page = make('div', '', ui.root);
    page.id = 'pv-live';
    make('div', 'pv-frame', page);
    const video = make('video', '', page), canvas = make('canvas', '', page);
    canvas.width = 1152;
    canvas.height = 648;
    live = { page: page, told: make('div', 'pv-told', page), asked: make('div', 'pv-asked', page), it: null };
    live.it = Stream.watch(link, video, canvas);
    liveTimer = setInterval(drawLive, 1000);
    drawLive();
    paint();
  }
  function drawLive() {
    const s = live.it.state, t = live.it.time(), lines = [], e = Stream.engine();
    const head = function (x) { lines.push([x]); }, say = function (x) { lines.push(['', x]); };
    head('TV');
    say((device() || 'unknown') + '  ·  ' + Math.round(t) + ' s');
    say('Plays: ' + (e.yes.join(', ') || 'nothing'));
    say('Not: ' + (e.no.join(', ') || '–') + (window.tizentvwasm ? '.  Samsung’s other player is there' : ''));
    head('Reading');
    say(s.status + (s.answered ? ', after ' + s.answered.toFixed(1) + ' s' : ''));
    say((s.bytes / 1e6).toFixed(1) + ' MB, ' + (s.bytes * 8 / 1e6 / Math.max(t, 1)).toFixed(1) + ' Mbit/s, lost ' + s.lost + ', work ' + (s.work / t / 10).toFixed(0) + ' %');
    say('In it: ' + (s.tracks.map(function (x) { return (x.kind || 'kind ' + x.type) + (x.language ? ' ' + x.language : '') + (x.hard ? ' (hard of hearing)' : ''); }).join(', ') || 'nothing yet'));
    head('Picture and sound');
    say(s.shape ? s.shape.width + ' × ' + s.shape.height + (s.shape.interlaced ? ', interlaced' : '') + ', ' + s.codec.slice(-12, -1) : s.kind ? s.kind : 'none yet');
    say((s.first ? 'Moves since ' + s.first.toFixed(1) + ' s' : 'Doesn’t move yet') + ', at ' + (s.at || 0).toFixed(1) + ' s, ahead ' + (s.ahead || 0).toFixed(1) + ' s');
    if (s.frames) say('Pictures: ' + s.frames[0] + ', left out ' + s.frames[1] + ', stops ' + s.stalls);
    say('Sound: ' + (s.way || 'none') + (s.sound && s.sound.layer ? ', layer ' + s.sound.layer : '') + (s.heard === undefined ? '' : ', decoded ' + Math.round(s.heard / 1000) + ' kB'));
    s.ways.slice(-4).forEach(function (w) { say('Not with ' + w); });
    if (s.refused) say('Start refused: ' + s.refused);
    head('Subtitles');
    if (!s.subtitles.length) say(s.tracks.length ? 'This channel has none' : 'not known yet');
    s.subtitles.forEach(function (x, n) { const r = (s.readers || [])[n] || [0, 0]; say((n === s.chosen ? '✓ ' : '') + x.kind + ' ' + (language(x.language) || '?') + ': ' + r[0] + ' packets, ' + r[1] + ' changes'); });
    say('Shown: ' + s.drawn);
    if (s.problem) { head('Problem'); say(s.problem); }
    live.told.textContent = '';
    lines.forEach(function (l) { if (l[0]) make('div', 'pv-section', live.told).textContent = l[0]; else make('div', 'pv-line', live.told).textContent = clean(l[1]); });
    live.asked.textContent = '';
    make('div', 'pv-trial-name', live.asked).textContent = 'Trial of live subtitles';
    make('div', '', live.asked).textContent = 'Wait 30 seconds, then take a photo of this page. Does the picture move smoothly? Is there sound? Are there subtitles at the right time?';
    make('div', '', live.asked).textContent = (s.subtitles.length > 1 ? 'Up and down: other subtitles.  ' : '') + 'Back: end';
  }

  function applyShape() {
    if (!opened) return;
    // As large as it has to be for the picture to reach all edges, with what is too much outside of the screen.
    const own = !small && trial < 0;
    let rect = spot();
    const v = tracks.filter(function (t) { return t.type === 'VIDEO' && t.width > 0 && t.height > 0; })[0];
    if (shape === 'fill' && own) {
      const wide = v ? v.width / v.height : 16 / 9;
      // Pictures of 720 by 576 or 480 are made for 4:3.
      const ratio = v && v.width <= 720 && wide < 1.6 ? 4 / 3 : wide;
      if (ratio > 16 / 9 + 0.01) {
        const w = Math.round(1080 * ratio);
        rect = [Math.round((1920 - w) / 2), 0, w, 1080];
      } else if (ratio < 16 / 9 - 0.01) {
        const h = Math.round(1920 / ratio);
        rect = [0, Math.round((1080 - h) / 2), 1920, h];
      }
    }
    // Keeping the shape of a small picture, some TVs (Tizen 6.5) move it twice as far as they are told, out of the
    // screen. So there it fills its place, which gets the shape of the picture. Of 720 pixels the shape is not known.
    const boxed = small && trial < 0;
    if (boxed && v && v.width > 720) {
      const by = Math.min(CORNER[2] / v.width, CORNER[3] / v.height), w = Math.round(v.width * by), h = Math.round(v.height * by);
      rect = [CORNER[0] + Math.round((CORNER[2] - w) / 2), CORNER[1] + Math.round((CORNER[3] - h) / 2), w, h];
    }
    const how = boxed || shape === 'stretch' && own || (TRIALS[trial] || {}).how ? 'PLAYER_DISPLAY_MODE_FULL_SCREEN' : 'PLAYER_DISPLAY_MODE_LETTER_BOX';
    if (how !== method && call('setDisplayMethod', how)) method = how;
    if (!place(rect) && shape === 'fill') {
      shape = 'own';
      place(WHOLE);
      tell('This TV can’t cut the edges. Try “Stretch to fill screen”');
    }
  }

  // Tracks

  // ISO 639: the short code, the long ones, and the name in English.
  const LANGUAGES = {};
  ('sq sqi alb Albanian|ar ara Arabic|hy hye arm Armenian|az aze Azerbaijani|eu eus baq Basque|be bel Belarusian|bn ben Bangla|bs bos Bosnian|bg bul Bulgarian|' +
    'my mya bur Burmese|ca cat Catalan|zh zho chi Chinese|hr hrv scr Croatian|cs ces cze Czech|da dan Danish|nl nld dut Dutch|en eng English|et est Estonian|fo fao Faroese|' +
    'fil tl tgl Filipino|fi fin Finnish|fr fra fre French|gl glg Galician|ka kat geo Georgian|de deu ger German|el ell gre Greek|gu guj Gujarati|he iw heb Hebrew|hi hin Hindi|' +
    'hu hun Hungarian|is isl ice Icelandic|id in ind Indonesian|ga gle Irish|it ita Italian|ja jpn Japanese|kn kan Kannada|kk kaz Kazakh|km khm Khmer|ko kor Korean|ku kur Kurdish|' +
    'ky kir Kyrgyz|lo lao Lao|la lat Latin|lv lav Latvian|lt lit Lithuanian|lb ltz Luxembourgish|mk mkd mac Macedonian|ms msa may Malay|ml mal Malayalam|mt mlt Maltese|' +
    'mr mar Marathi|mn mon Mongolian|ne nep Nepali|no nor Norwegian|nb nob Norwegian Bokmål|nn nno Norwegian Nynorsk|fa fas per Persian|pl pol Polish|pt por Portuguese|pa pan Punjabi|' +
    'ro ron rum mo mol Romanian|ru rus Russian|se sme Northern Sami|smn Inari Sami|sms Skolt Sami|sr srp scc Serbian|si sin Sinhala|sk slk slo Slovak|sl slv Slovenian|so som Somali|' +
    'es spa Spanish|sw swa Swahili|sv swe Swedish|ta tam Tamil|te tel Telugu|th tha Thai|tr tur Turkish|uk ukr Ukrainian|ur urd Urdu|uz uzb Uzbek|vi vie Vietnamese|cy cym wel Welsh')
    .split('|').forEach(function (entry) {
      const name = /[A-Z].*$/.exec(entry)[0];
      entry.slice(0, -name.length).trim().split(' ').forEach(function (c) { LANGUAGES[c] = name; });
    });

  /** "fin", "fi-FI" and "Finnish" are all Finnish. Nothing if it is not known. */
  function language(c) {
    const text = String(c === undefined || c === null ? '' : c).replace(/[\u0000-\u001f]/g, '').trim();
    if (!text) return '';
    const known = LANGUAGES[text.toLowerCase()] || LANGUAGES[text.toLowerCase().split(/[-_]/)[0]];
    if (known) return known;
    // Written out, or a code that is not in the list.
    if (/^(und|unk|unknown|undefined|null|none|mis|mul|zxx|qaa|0|n\/a)$/i.test(text)) return '';
    return text.length > 3 ? text.charAt(0).toUpperCase() + text.slice(1, 40) : text.toUpperCase();
  }

  const CODECS = {
    h264: 'H.264', avc: 'H.264', avc1: 'H.264', hevc: 'HEVC', hvc1: 'HEVC', hev1: 'HEVC', h265: 'HEVC', av01: 'AV1', av1: 'AV1', vp9: 'VP9', vp09: 'VP9',
    mpgv: 'MPEG-2', mp2v: 'MPEG-2', mpeg2: 'MPEG-2', mpg2: 'MPEG-2', mp4v: 'MPEG-4', aac: 'AAC', aacl: 'AAC', aach: 'AAC', mp4a: 'AAC', a52: 'Dolby Digital', ac3: 'Dolby Digital', 'ac-3': 'Dolby Digital',
    eac3: 'Dolby Digital Plus', 'ec-3': 'Dolby Digital Plus', ec3: 'Dolby Digital Plus', mpga: 'MPEG audio', mp2: 'MPEG audio', mp3: 'MP3', dts: 'DTS', dca: 'DTS', dtsc: 'DTS', trhd: 'Dolby TrueHD', opus: 'Opus', vorbis: 'Vorbis', flac: 'FLAC'
  };

  function codec(name) {
    const n = String(name || '').replace(/[\u0000-\u001f]/g, '').trim();
    return CODECS[n.toLowerCase()] || n.toUpperCase();
  }

  /** What the TV says about a track. Its fields and even its form differ between years. */
  function facts(info) {
    const all = {};
    const put = function (k, v) {
      if (v === null || v === undefined || typeof v === 'object') return;
      all[String(k).toLowerCase().replace(/[^a-z0-9]/g, '')] = String(v).replace(/[\u0000-\u001f]/g, '').trim();
    };
    let o = info;
    const text = typeof info === 'string' ? info.replace(/\u0000/g, '') : '';
    if (text) {
      try { o = JSON.parse(text); } catch (e) { o = null; }
      if (typeof o === 'string') { try { o = JSON.parse(o); } catch (e) { o = null; } }
    }
    if (o && typeof o === 'object') {
      Object.keys(o).forEach(function (k) { put(k, o[k]); });
    } else {
      const pair = /["']?([A-Za-z_][\w ]*?)["']?\s*[:=]\s*(?:"([^"]*)"|'([^']*)'|([^,;}\]"']+))/g;
      let m;
      while ((m = pair.exec(text))) put(m[1], m[2] !== undefined ? m[2] : m[3] !== undefined ? m[3] : m[4]);
    }
    return function () {
      for (let i = 0; i < arguments.length; i++) if (all[arguments[i]]) return all[arguments[i]];
      return '';
    };
  }

  function sounds(channels) {
    const n = parseFloat(channels);
    if (!(n > 0)) return '';
    return n === 1 ? 'mono' : n === 2 ? 'stereo' : n === 6 || n === 5.1 ? '5.1' : n === 8 || n === 7.1 ? '7.1' : n + ' channels';
  }

  function learnTracks() {
    looked = now();
    if (!opened || seeking) return;
    const all = list(ask('getTotalTrackInfo'));
    const playing = list(ask('getCurrentStreamInfo'));
    playing.forEach(function (t) {
      const type = typeOf(t);
      if (type === 'AUDIO') current.audio = Number(t.index);
      if (type === 'TEXT') current.text = Number(t.index);
    });
    let raw = '';
    try { raw = JSON.stringify(all.map(function (t) { return [t.index, t.type, t.extra_info]; })); } catch (e) { raw = String(all.length); }
    if (!all.length || raw === tracksRaw) return;
    tracksRaw = raw;
    const count = {};
    tracks = all.map(function (t) {
      const type = typeOf(t);
      const f = facts(t.extra_info);
      const n = count[type] = (count[type] || 0) + 1;
      const lang = language(f('tracklang', 'language', 'lang', 'tracklanguage', 'subtitlelang'));
      const own = f('trackname', 'title', 'label', 'name');
      const known = lang || own || 'Track ' + n;
      const kind = codec(f('fourcc', 'codecfourcc', 'codec', 'codectype', 'mimetype'));
      const more = [known];
      if (own && own !== known) more.push(own);
      const wide = sounds(f('channels', 'channel', 'numchannels'));
      if (type === 'AUDIO') {
        if (wide) more.push(wide);
        if (/^DTS/.test(kind)) more.push('DTS');
      }
      return {
        id: Number(t.index), type: type, language: known, name: more.join(', '), codec: kind, wide: wide,
        width: Number(f('width', 'videowidth')) || 0, height: Number(f('height', 'videoheight')) || 0, rate: Number(f('bitrate')) || 0,
        kind: f('subtitletype'), raw: clean(shown(t.extra_info))
      };
    });
    // The same language twice needs telling apart.
    tracks.forEach(function (t) {
      const same = tracks.filter(function (o) { return o.type === t.type && o.name === t.name; });
      if (same.length > 1 && t.type !== 'VIDEO') same.forEach(function (o, i) { o.name += ' ' + (i + 1); });
    });
    note('Tracks', Object.keys(count).map(function (k) { return count[k] + ' ' + k; }).join(', '));
    wishes();
  }

  function list(x) {
    if (!x || typeof x.length !== 'number') return [];
    return Array.prototype.slice.call(x).filter(function (t) { return t && t.index !== undefined; });
  }

  function typeOf(t) {
    const s = String(t.type).toUpperCase();
    return /TEXT|SUBTITLE/.test(s) ? 'TEXT' : /AUDIO/.test(s) ? 'AUDIO' : 'VIDEO';
  }

  function ofType(type) { return tracks.filter(function (t) { return t.type === type; }); }
  function track(id) { return tracks.filter(function (t) { return t.id === id; })[0] || null; }

  /** What was chosen last is chosen again, as soon as the tracks are known. */
  function wishes() {
    const find = function (type, wish, was) {
      if (!wish || wish.length < 2) return -1;
      const same = ofType(type).filter(function (t) { return t.language === wish.slice(1); });
      const again = same.filter(function (t) { return t.id === was; })[0];
      return again ? again.id : same.length ? same[0].id : -1;
    };
    want.audio = find('AUDIO', p.audio, picked.audio);
    if (want.audio === current.audio) have.audio = want.audio;
    want.text = find('TEXT', p.subtitle, picked.text);
    const all = ofType('AUDIO');
    const plays = track(want.audio >= 0 ? want.audio : current.audio) || all[0];
    if (plays && plays.codec === 'DTS') {
      const other = all.filter(function (t) { return t.codec !== 'DTS'; });
      const like = other.filter(function (t) { return t.language === plays.language; })[0];
      if (like) want.audio = like.id;
      else if (!toldSound) {
        toldSound = true;
        tell(other.length ? 'Samsung TVs play no DTS sound. Choose another language under Sound' : 'This only has DTS sound, which Samsung TVs don’t play. Try another version of it');
      }
    }
  }

  // Subtitles

  /**
   * A subtitle as text in lines, each of pieces { text, slanted }. Out of SRT, WebVTT or ASS, whatever
   * the TV hands on: { top, lines }.
   */
  function cleanLine(raw) {
    let s = String(raw === undefined || raw === null ? '' : raw).replace(/\u0000/g, '').replace(/\r\n?/g, '\n').replace(/^\ufeff/, '');
    // A whole line of ASS, as it is in a file or in an MKV.
    s = s.replace(/^Dialogue:\s*[^,]*,[^,]*,[^,]*,[^,]*,[^,]*,\s*\d+,\s*\d+,\s*\d+,[^,]*,/, '').replace(/^\d+,\d+,[^,\n]*,[^,\n]*,\s*\d+,\s*\d+,\s*\d+,[^,\n]*,/, '');
    // A whole entry of SRT.
    s = s.replace(/^\s*(?:\d+\s*\n)?\s*\d+:\d+(?::\d+)?[.,]\d+\s*-->\s*[^\n]*\n/, '');
    let top = false;
    // Tags that came as entities.
    s = s.replace(/&lt;(\/?(?:i|b|u|font|br|span|c|v)\b.*?)&gt;/gi, '<$1>');
    // Shapes that ASS draws.
    s = s.replace(/\{[^}]*\\p[1-9][^}]*\}[\s\S]*?(?=\{[^}]*\\p0[^}]*\}|$)/g, '');
    s = s.replace(/\{([^}]*\\[^}]*)\}/g, function (all, inside) {
      const an = /\\an([1-9])/.exec(inside);
      const old = /\\a(\d+)/.exec(inside);
      if (an) top = Number(an[1]) >= 7;
      else if (old) top = Number(old[1]) >= 5 && Number(old[1]) <= 7;
      const i = /\\i([01])(?!\w)/.exec(inside);
      return i ? (i[1] === '1' ? '<i>' : '</i>') : '';
    });
    s = s.replace(/\{y:([^}]*)\}/gi, function (all, how) { return how.indexOf('i') >= 0 ? '<i>' : ''; }).replace(/\{[a-z]:[^}]*\}/gi, '');
    s = s.replace(/\\N|\\n|<br\s*\/?>|<\/p>/gi, '\n').replace(/\\h/g, ' ');
    const lines = [[]];
    let slanted = 0;
    const add = function (text) {
      text = entities(text);
      if (!text) return;
      text.split('\n').forEach(function (part, i) {
        if (i) lines.push([]);
        const l = lines[lines.length - 1];
        if (!part) return;
        const last = l[l.length - 1];
        if (last && last.slanted === slanted > 0) last.text += part; else l.push({ text: part, slanted: slanted > 0 });
      });
    };
    const tag = /<(\/?)([a-z][a-z0-9]*|\d\d:\d\d[^<>]*)(?:[^<>]*)>/gi;
    let at = 0;
    let m;
    while ((m = tag.exec(s))) {
      add(s.slice(at, m.index));
      at = tag.lastIndex;
      if (/^(i|em)$/i.test(m[2])) slanted = Math.max(0, slanted + (m[1] ? -1 : 1));
    }
    add(s.slice(at));
    const kept = lines.map(function (l) {
      l.forEach(function (r) { r.text = r.text.replace(/[\t\u00a0 ]+/g, ' ').replace(/[\u0001-\u001f]/g, ''); });
      if (l.length) {
        l[0].text = l[0].text.replace(/^ +/, '');
        l[l.length - 1].text = l[l.length - 1].text.replace(/ +$/, '');
      }
      return l.filter(function (r) { return r.text; });
    }).filter(function (l) { return l.some(function (r) { return r.text.trim(); }); });
    return { top: top, lines: kept };
  }

  const ENTITIES = { amp: '&', lt: '<', gt: '>', quot: '"', apos: "'", nbsp: ' ', lrm: '\u200e', rlm: '\u200f', hellip: '…', ndash: '–', mdash: '—', lsquo: '‘', rsquo: '’', ldquo: '“', rdquo: '”' };

  function entities(s) {
    return s.replace(/&(#x[0-9a-f]+|#\d+|[a-z]+);/gi, function (all, name) {
      if (name.charAt(0) !== '#') return ENTITIES[name.toLowerCase()] || all;
      const n = /^#x/i.test(name) ? parseInt(name.slice(2), 16) : parseInt(name.slice(1), 10);
      return n > 0 && n < 0x110000 && (n < 0xd800 || n > 0xdfff) ? String.fromCodePoint(n) : all;
    });
  }

  /** An address that an image of the page can show, if the subtitle is a picture: "" if it is one that can't be shown, null for text. */
  function pictureOf(text, type, attributes) {
    let told = '';
    try { told = JSON.stringify(attributes) || ''; } catch (e) { /* Then it says nothing. */ }
    const s = String(text === undefined || text === null ? '' : text).trim();
    if (/^data:image\/(png|jpeg|gif|bmp|webp)[;,]/i.test(s)) return s;
    const begins = { iVBORw0KGgo: 'png', '/9j/': 'jpeg', R0lGOD: 'gif', Qk: 'bmp' };
    if (s.length > 100 && /^[A-Za-z0-9+/=\s]+$/.test(s)) for (const b in begins) if (s.indexOf(b) === 0) return 'data:image/' + begins[b] + ';base64,' + s;
    // A file on the TV. Never one from the network.
    if (/^(file:\/\/)?\/[^\n]*\.(png|jpe?g|bmp|gif)$/i.test(s)) return s.indexOf('file:') === 0 ? s : 'file://' + s;
    if (Number(type) === 1 || /pic|image|bitmap/i.test(String(type)) || /"?(picture|bitmap|image)/i.test(told)) return '';
    return null;
  }

  /** A line of subtitles from the TV. */
  function line(duration, text, type, attributes) {
    const key = have.text !== null && have.text >= 0 ? have.text : 'own';
    const h = heardOf(key);
    h.count++;
    h.last = now();
    if (h.first.length < 2) {
      h.first.push(clean(shown(text)).slice(0, 110) + '  [' + shown(duration) + ' ms, type ' + shown(type) + (list2(attributes).length ? ', ' + clean(shown(attributes)).slice(0, 90) : '') + ']');
    }
    // Off is decided here. Some TVs send lines all the same.
    if (want.text < 0 || have.text !== want.text || seeking) return;
    let ms = parseFloat(duration);
    const known = ms > 0 && isFinite(ms);
    const image = pictureOf(text, type, attributes);
    if (image === '') return noPictures();
    const c = image ? { top: false, lines: [], image: image } : cleanLine(text);
    if (!c.lines.length && !image) return clearLines();
    if (!known) ms = image ? 5000 : Math.min(7000, Math.max(2000, 65 * c.lines.reduce(function (n, l) { return n + l.reduce(function (k, r) { return k + r.text.length; }, 0); }, 0)));
    addLine(c, Math.min(ms, 60000), known);
  }

  function list2(x) { return x && typeof x === 'object' && x.length ? x : []; }

  function noPictures() {
    if (toldPicture) return;
    toldPicture = true;
    note('Subtitles are pictures', 'can’t be shown');
    tell('This TV can’t show this kind of subtitle' + (ofType('TEXT').length > 1 ? '. Choose another one under Subtitles' : ''));
  }

  function heardOf(key) {
    return heard[key] || (heard[key] = { count: 0, first: [], last: 0, since: 0 });
  }

  function addLine(c, ms, known) {
    const plain = c.image || c.lines.map(function (l) { return l.map(function (r) { return r.text; }).join(''); }).join('\n');
    const time = now();
    // Two people can speak at once, but what was there is only kept if it is sure how long it lasts.
    cues.slice().forEach(function (o) {
      const left = frozen ? o.left : o.until - time;
      if (o.plain === plain || left < 400 || !o.known || p.live || o.long > 10000 || o.image) drop(o);
    });
    while (cues.length > 2) drop(cues[0]);
    const box = make('div', 'pv-cue', c.top ? ui.top : ui.lines);
    if (c.image) {
      const img = make('img', 'pv-cue-image', box);
      img.onerror = function () { noPictures(); drop(cue); };
      img.src = c.image;
    }
    c.lines.forEach(function (l) {
      const row = make('div', '', box);
      row.dir = 'auto';
      l.forEach(function (r) { make('span', r.slanted ? 'pv-slanted' : '', row).textContent = r.text; });
    });
    const cue = { box: box, plain: plain, left: ms, until: time + ms, long: ms, known: known, image: !!c.image };
    cues.push(cue);
    if (paused || buffering) freeze();
    plan();
  }

  function drop(cue) {
    cues = cues.filter(function (c) { return c !== cue; });
    if (cue.box.parentNode) cue.box.parentNode.removeChild(cue.box);
  }

  function clearLines() {
    cues.slice().forEach(drop);
    clearTimeout(cueTimer);
    frozen = false;
  }

  /** While the picture stands still, its subtitle stays too. */
  function freeze() {
    if (frozen) return;
    frozen = true;
    cues.forEach(function (c) { c.left = Math.max(100, c.until - now()); });
    clearTimeout(cueTimer);
  }

  function thaw() {
    if (!frozen || paused) return;
    frozen = false;
    cues.forEach(function (c) { c.until = now() + c.left; });
    plan();
  }

  function plan() {
    clearTimeout(cueTimer);
    if (frozen || !cues.length) return;
    const next = Math.min.apply(null, cues.map(function (c) { return c.until; }));
    cueTimer = setTimeout(function () {
      cues.slice().forEach(function (c) { if (c.until <= now() + 5) drop(c); });
      plan();
    }, Math.max(0, next - now()));
  }

  // Following it

  function tick() {
    if (!p) return;
    const time = now();
    if (sleep && time >= sleep) return Player.close();
    if (live) return;
    if (after && time >= after) {
      after = 0;
      if (p.autoNext && alone < ALONE) {
        alone++;
        other('beside', true, true);
      } else Player.close();
      return;
    }
    if (again && time >= again) return begin(true);
    if (p.live && time - asked > 30000) guide();
    if (seeking && time - seeking > patience && seekDone) seekDone('no answer');
    if (!message && !after && !waitingFor) watch(time);
    if (!p) return;
    if (detailsOpen && time - detailsDrawn > 950) drawDetails();
    paint();
  }

  function watch(time) {
    if (!first) {
      // Some tell no time for a channel, or for sound without a picture.
      if (free() && !buffering && time - started > 3000 && state() === 'PLAYING' && p.live) picture();
      else if (time - began > NO_ANSWER) broken('PLAYER_ERROR_CONNECTION_FAILED');
      return;
    }
    if (tries && time - since > 30000) tries = 0;
    if (seeking) return;
    if (buffering && !paused && time - moving > NO_DATA) return broken('PLAYER_ERROR_CONNECTION_FAILED');
    // Not every TV says that it waits.
    if (!buffering && !paused && clockAt > 0 && ticks > 2 && time - beat > NO_DATA) return broken('PLAYER_ERROR_CONNECTION_FAILED');
    if (time - looked > (time - since < 15000 ? 3000 : 30000)) learnTracks();
    if (want.audio >= 0 && have.audio !== want.audio || want.text >= 0 && have.text !== want.text) settle();
    if (!paused && time - saved >= 4700) remember();
    if (p.live && clockAt > 0 && ticks > 2 && time - flowed > 950) follow(time);
  }

  /** Helps a channel that keeps stopping. */
  function follow(time) {
    flowed = time;
    const mine = turn;
    promise(function () { return around.flow(1, clockAt, ahead); }).then(function (more) {
      more = Number(more);
      if (mine !== turn || !p || !more) return;
      // It would cover the picture all the time if every stop were told.
      if (more < 0 && lighter && now() - telling < 300000) return;
      if (more > 0) {
        ahead = more;
        begin(true);
        return tell('The channel kept stopping, so the buffer is now ' + more / 1000 + ' s', 20000);
      }
      const no = 'The channel keeps stopping, even with a larger buffer';
      const say = function () { tell(lighter.length ? no + '. Hold OK for a lighter version' : no, 20000); };
      if (lighter) return say();
      lighter = [];
      const key = p.key;
      promise(function () { return around.lighter(key); }).then(function (all) {
        if (!p || p.key !== key) return;
        lighter = all || [];
        say();
      }, say);
    }, function () {});
  }

  function guide() {
    asked = now();
    if (!around.onNow) return;
    const mine = session;
    const key = p.key;
    promise(function () { return around.onNow(key); }).then(function (it) {
      if (mine !== session || !p) return;
      on = it && it.title ? it : null;
      if (it && it.waiting) asked = now() - 29500;
      paint();
    }, function () {});
  }

  // Other titles

  /** Takes over a new title, and lets go of the one before. */
  function take(play) {
    tryLive(false);
    remember();
    session++;
    taken = now();
    p = play;
    link = play.url;
    secrets = [];
    hide(link);
    position = play.live ? 0 : Math.max(0, Number(play.start) || 0);
    length = play.live ? 0 : Math.max(0, Number(play.length) || 0);
    paused = false;
    base = play.from || 0;
    aired = null;
    airedAt = -1;
    ahead = Math.max(4000, around.buffer || 0);
    flowed = 0;
    lighter = null;
    around.flow(0);
    good = 0;
    saved = 0;
    guard = 0;
    target = -1;
    jumped = false;
    byUser = false;
    tries = 0;
    told = '';
    after = 0;
    on = null;
    asked = -1e9;
    away = '';
    picked = {};
    toldPicture = toldSound = false;
    button = -1;
    menu = null;
    offers = {};
    refresh();
    steps = 0;
    clearTimeout(goTimer);
    clearTimeout(zapTimer);
    goTimer = zapTimer = 0;
    zapTodo = 0;
    zapBusy = false;
    zapNext = null;
    waitingFor = false;
    log = [];
    heard = {};
    until = now() + 6000;
    looked = 0;
    begin(false);
    paint();
  }

  /** The next or the earlier episode, or the channel before this one. `over` tells that this one has ended. */
  function other(what, forward, over) {
    if (waitingFor) return;
    waitingFor = true;
    const mine = session;
    after = 0;
    promise(function () { return what === 'last' ? around.lastChannel() : around.beside(p, forward); }).catch(function () { return null; }).then(function (next) {
      if (mine !== session || !p) return;
      waitingFor = false;
      if (next) return take(next);
      if (over) return Player.close();
      tell(what === 'last' ? 'There is no earlier channel yet' : 'That episode could not be opened. Choose it in the list');
    });
  }

  /** Another channel. Whoever presses quickly passes channels without opening each. */
  function zap(way, held) {
    if (held && now() - zapAt < 200) return;
    zapQuick = now() - zapAt < 700;
    zapAt = now();
    zapTodo += way;
    clearTimeout(zapTimer);
    show();
    zapOn();
  }

  function zapOn() {
    if (zapBusy) return;
    if (!zapTodo) {
      if (!zapNext) return;
      const go = function () { if (p && zapNext) take(zapNext); };
      clearTimeout(zapTimer);
      if (zapQuick) zapTimer = setTimeout(go, 400); else go();
      return;
    }
    const forward = zapTodo > 0;
    zapTodo -= forward ? 1 : -1;
    zapBusy = true;
    const mine = session;
    const from = zapNext || p;
    promise(function () { return around.step(from, forward); }).catch(function () { return null; }).then(function (next) {
      if (mine !== session || !p) return;
      zapBusy = false;
      if (next) zapNext = next; else zapTodo = 0;
      show();
      zapOn();
    });
  }

  // Going to the background and back

  function visible() {
    if (!p) return;
    if (document.hidden) {
      if (away) return;
      tryLive(false);
      remember();
      clearInterval(timer);
      clearTimeout(goTimer);
      goTimer = 0;
      freeze();
      note('Into the background');
      if (after) away = 'card';
      else if (message && !again) away = 'message';
      else if (!p.live && !p.past && first && free() && call('suspend')) {
        away = 'suspended';
        saver(true);
      } else {
        turn++;
        shut();
        again = 0;
        away = 'anew';
      }
      return;
    }
    const was = away;
    away = '';
    if (!was) return;
    note('Back from the background');
    clearInterval(timer);
    timer = setInterval(tick, 250);
    show();
    if (was === 'card') after = now() + 8000;
    if (was === 'anew') { message = ''; begin(true); }
    if (was === 'suspended') restore();
  }

  function restore() {
    const mine = turn;
    // Nothing else may be asked of the TV until it is back.
    seeking = now();
    patience = 20000;
    const done = function (how) {
      if (mine !== turn || seekDone !== done) return;
      seekDone = null;
      seeking = 0;
      note('Restore', how);
      if (how !== 'done') return begin(true);
      sought = beat = now();
      buffering = 0;
      have = { audio: null, text: null };
      learnTracks();
      if (want.audio < 0 && current.audio !== undefined) have.audio = current.audio;
      if (!paused) saver(false);
      settle();
      if (!paused) thaw();
    };
    seekDone = done;
    promise(function () { return around.source ? around.source(p.key, p.url) : link; }).catch(function () { return ''; }).then(function (url) {
      if (mine !== turn || seekDone !== done || away) return;
      if (url) {
        link = String(url);
        hide(link);
      }
      const place = target >= 0 ? target : position;
      target = place;
      jumped = true;
      arrive = { to: place, tries: 0 };
      try {
        player().restoreAsync(link, Math.round(place), false, function () { done('done'); }, function (e) { done('failed, ' + fault(e)); });
      } catch (e) {
        done('refused, ' + fault(e));
      }
    });
  }

  // Moving in a film

  /** Ten seconds back or forward, and more while the key is held. The stream only jumps when the
   *  place is found, because each jump costs the provider a new connection. */
  function jump(way, held) {
    show();
    if (after || !good || length <= 0) return;
    if (!held) steps = 0; else if (now() - stepped < 200) return;
    stepped = now();
    const by = steps++ < 5 ? 10000 : steps < 20 ? 30000 : 60000;
    target = Math.min(Math.max(0, (target >= 0 ? target : position) + way * by), Math.max(0, Math.min(length - 5000, p.past && aired ? aired.most : length)));
    jumped = false;
    clearTimeout(goTimer);
    goTimer = setTimeout(go, 500);
    paint();
  }

  function go() {
    clearTimeout(goTimer);
    goTimer = 0;
    if (target < 0 || !free()) return; // Otherwise it goes there when the seek is over, or when it is open again.
    jumped = true;
    byUser = true;
    guard = 0;
    arrive = null;
    if (p.past) return begin(true);
    seek(target, 12000);
  }

  function to(place) {
    if (!good) return;
    target = place;
    jumped = false;
    button = -1;
    go();
    show();
  }

  // The remote control

  function key(c) {
    if (!p) return false;
    const time = now();
    // A held key comes again and again. Not every TV says so.
    const held = keyLast === c && (repeats || time - keyAt < 110);
    keyLast = c;
    keyAt = time;
    alone = 0;
    still = time;
    if (c === KEY.ESCAPE) c = KEY.BACK;
    if (live) {
      const s = live.it.state, n = s.subtitles.length;
      if (!held && (c === KEY.BACK || c === KEY.STOP)) tryLive(false);
      if (!held && n > 1 && (c === KEY.UP || c === KEY.DOWN)) { live.it.choose((s.chosen + (c === KEY.DOWN ? 1 : n - 1)) % n); drawLive(); }
      return true;
    }
    if (trial >= 0) {
      if (!held && (c === KEY.BACK || c === KEY.OK)) tryOut(c === KEY.OK && trial < TRIALS.length ? trial + 1 : -1);
      return true;
    }
    if (c === KEY.INFO) { if (!held) openDetails(!detailsOpen); return true; }
    if (detailsOpen) {
      if (c === KEY.UP || c === KEY.DOWN) { ui.details.scrollTop += c === KEY.UP ? -200 : 200; return true; }
      if (c === KEY.BACK || c === KEY.OK) { if (!held) openDetails(false); return true; }
      if (c === KEY.RIGHT && !held && free()) { openDetails(false); tryOut(0); return true; }
      if (c === KEY.LEFT && !held && p.live && window.Stream) { openDetails(false); tryLive(true); return true; }
      if (c === KEY.LEFT || c === KEY.RIGHT) return true;
    }
    if (menu) {
      if (c === KEY.UP || c === KEY.DOWN) { menuMove(c === KEY.UP ? -1 : 1); return true; }
      if (c === KEY.OK) { if (!held) menuPress(); return true; }
      if (c === KEY.BACK || c === KEY.LEFT) { if (!held) menuBack(); return true; }
      // Right goes where the arrow points, and left goes back.
      if (c === KEY.RIGHT) { if (!held && menu.entries[menu.at] && menu.entries[menu.at].more) menuPress(); return true; }
      menu = null;
    }
    if (after) {
      if (c === KEY.OK || c === KEY.PLAY || c === KEY.PLAY_PAUSE || c === KEY.NEXT) { if (!held) other('beside', true, true); return true; }
      if (c === KEY.BACK || c === KEY.STOP) { if (!held) Player.close(); return true; }
      return c >= 37 && c <= 40;
    }
    if (button >= 0) {
      if (c === KEY.LEFT || c === KEY.RIGHT) {
        const to = button + (c === KEY.LEFT ? -1 : 1);
        // Round to "More" with one press, but a held key stops at the end.
        if (to >= 0 && to < buttons.length) button = to; else if (!held) button = to < 0 ? buttons.length - 1 : 0;
        show();
        return true;
      }
      if (c === KEY.UP || c === KEY.BACK) { button = -1; show(); return true; }
      if (c === KEY.DOWN) { show(); return true; }
      if (c === KEY.OK) { if (!held && buttons[button]) buttons[button].press(); return true; }
    }
    switch (c) {
      case KEY.OK: if (!held) press(); return true;
      case KEY.BACK: if (!held) around.back(p); return true;
      case KEY.STOP: if (!held) Player.close(); return true;
      case KEY.LEFT: if (!p.live) jump(-1, held); else if (!held) around.channels(p); return true;
      case KEY.GUIDE: if (p.live && !held) around.channels(p); return true;
      case KEY.RIGHT: if (!p.live) jump(1, held); else if (!held) other('last'); return true;
      case KEY.REWIND: if (p.live) show(); else jump(-1, held); return true;
      case KEY.FORWARD: if (p.live) show(); else jump(1, held); return true;
      case KEY.UP: if (p.live) zap(-1, held); else show(); return true;
      case KEY.DOWN: if (p.live) zap(1, held); else if (!held) toButtons(); return true;
      case KEY.CHANNEL_UP: if (p.live) zap(1, held); else if (!held && p.next) other('beside', true); else show(); return true;
      case KEY.CHANNEL_DOWN: if (p.live) zap(-1, held); else if (!held && p.earlier) other('beside', false); else show(); return true;
      case KEY.NEXT: if (p.live) zap(1, held); else if (!held && p.next) other('beside', true); return true;
      case KEY.EARLIER: if (p.live) zap(-1, held); else if (!held && p.earlier) other('beside', false); return true;
      case KEY.LAST_CHANNEL: if (p.live && !held) other('last'); return true;
      case KEY.PLAY_PAUSE: if (!held) playPause(!paused); return true;
      case KEY.PLAY: if (!held) playPause(false); return true;
      case KEY.PAUSE: if (!held) playPause(true); return true;
      case KEY.TOOLS: if (!held) toButtons(); return true;
      case KEY.CAPTION: if (!held) { button = -1; if (ofType('TEXT').length) openMenu(texts); else tell('There are no subtitles here'); } return true;
      default: return false;
    }
  }

  function retry() {
    if (!message || again) return false;
    tries = 0;
    begin(true);
    show();
    return true;
  }

  function playPause(to) {
    if (retry()) return;
    if (p.live) return to ? tell('Channels can’t be paused here') : show();
    if (good && to !== paused) setPaused(to); else show();
  }

  function press() {
    if (retry()) return;
    if (p.live) {
      if (now() < until && !zapNext) toButtons(); else show();
      return;
    }
    if (good) setPaused(!paused); else show();
  }

  function show() {
    until = now() + (button >= 0 ? 10000 : 5000);
    paint();
  }

  function tell(what, ms) {
    told = what;
    telling = now() + (ms || 8000);
    paint();
  }

  // What can be chosen

  /** The row of buttons below the picture, which holding OK and pressing down lead to. */
  function toButtons() {
    if (after || detailsOpen) return;
    menu = null;
    button = 0;
    buttons = row();
    show();
    refresh();
  }

  /** Asks the core for its buttons again. The one that is chosen stays so. */
  function refresh() {
    if (!around.buttons) return;
    const key = p.key;
    promise(function () { return around.buttons(p); }).then(function (all) { if (p && p.key === key) { offers = all; paint(); } }, function () {});
  }

  /** All that there is a button for, in the order that they always have. */
  function everyButton() {
    const all = [], episode = !!(p.next || p.earlier), text = track(want.text), sound = track(playingSound());
    const add = function (when, kind, icon, name, state, press, more) { if (when) all.push({ kind: kind, icon: icon, name: name, state: state || '', press: press, more: more }); };
    const core = function (kind, icon, name, state, more) { add(offers[kind], kind, icon, name, state, function () { around.pressButton(p, kind, name); }, more); };
    const star = /^★/.test(offers.star || '');
    const favourite = function () { core('star', star ? 'starFull' : 'star', 'Favourite', star ? 'On' : 'Off'); };
    const begin = function () { if (!p.live && good && length > 0) add(true, 'begin', 'start', 'From start', '', function () { button = -1; to(0); }); else core('begin', 'start', 'From start'); };
    const menuOf = function (what) { return function () { openMenu(what); }; };
    add(p.past && aired, 'live', 'live', 'Go to live', '', function () { around.channel(aired.channel); });
    add(lighter && lighter.length, 'lighter', 'speed', 'Lighter version', '', menuOf(function () { return { name: 'Lighter version', entries: lighter.map(function (l) { return { name: l.name, press: function () { around.channel(l.key); } }; }) }; }), true);
    add(p.next, 'next', 'next', 'Next episode', '', function () { other('beside', true); });
    add(ofType('TEXT').length, 'text', 'subtitles', 'Subtitles', text ? text.name : 'Off', menuOf(texts), true);
    add(ofType('AUDIO').length > 1, 'sound', 'sound', 'Sound', sound ? sound.name : 'None', menuOf(voices), true);
    if (p.live) { favourite(); begin(); }
    add(true, 'shape', 'shape', 'Picture', SHAPES.filter(function (s) { return s.id === shape; })[0].name.split(',')[0], menuOf(shapes), true);
    add(p.earlier, 'earlier', 'previous', 'Previous', '', function () { other('beside', false); });
    if (!p.live && !episode) { begin(); favourite(); }
    add(true, 'sleep', 'sleep', 'Sleep timer', sleepAtEnd ? 'When this ends' : sleep ? Math.ceil((sleep - now()) / 60000) + ' min' : 'Off', menuOf(sleeps), true);
    if (episode) { begin(); favourite(); }
    return all;
  }

  /** One row: seven and the way to all others. Those that are needed least give way. */
  function row() {
    var all = everyButton();
    const without = function (kind) { all = all.filter(function (b) { return b.kind !== kind; }); };
    if (p.next || p.earlier) { without('begin'); without('star'); }
    ['sleep', 'shape', 'star', 'begin', 'earlier'].forEach(function (kind) { if (all.length > 7) without(kind); });
    all = all.slice(0, 7);
    all.push({ kind: 'more', icon: 'others', name: 'More', state: '', press: function () { around.menu(p); } });
    return all;
  }

  /** `out` opens the app's menu again that led here. */
  function openMenu(what, back, out) {
    const m = what();
    m.back = back || null;
    m.out = out || null;
    m.at = 0;
    m.entries.forEach(function (e, i) { if (e.on) m.at = i; });
    menu = m;
    drawMenu();
    paint();
  }

  function texts() {
    return {
      name: 'Subtitles',
      entries: [{ name: 'Off', on: want.text < 0, press: function () { setText(null); } }].concat(ofType('TEXT').map(function (t) {
        return { name: t.name, on: want.text === t.id, press: function () { setText(t); } };
      }))
    };
  }

  function setText(t) {
    clearLines();
    want.text = t ? t.id : -1;
    // Asked for once more, even if the TV had it chosen before: that has to bring the lines back.
    if (t) have.text = null;
    fails.text = 0;
    failedAt = 0;
    p.subtitle = '=' + (t ? t.language : '');
    picked.text = t ? t.id : undefined;
    if (around.prefer) around.prefer(true, t ? t.language : '');
    settle();
  }

  function playingSound() {
    return want.audio >= 0 ? want.audio : current.audio !== undefined ? current.audio : (ofType('AUDIO')[0] || { id: -1 }).id;
  }

  function voices() {
    return {
      name: 'Sound',
      entries: ofType('AUDIO').map(function (t) {
        return {
          name: t.name, on: playingSound() === t.id, press: function () {
            want.audio = t.id;
            fails.audio = 0;
            failedAt = 0;
            p.audio = '=' + t.language;
            picked.audio = t.id;
            if (around.prefer) around.prefer(false, t.language);
            settle();
          }
        };
      })
    };
  }

  function shapes() {
    return {
      name: 'Picture',
      entries: SHAPES.map(function (s) {
        return { name: s.name, on: s.id === shape, press: function () { shape = s.id; if (free()) applyShape(); } };
      })
    };
  }

  function sleeps() {
    const set = function (ms, end) { return function () { sleep = ms ? now() + ms : 0; sleepAtEnd = end; }; };
    const all = [{ name: 'Off', on: !sleep && !sleepAtEnd, press: set(0, false) }];
    if (!p.live) all.push({ name: 'When this ends', on: sleepAtEnd, press: set(0, true) });
    return { name: 'Sleep timer', entries: all.concat([15, 30, 60, 90].map(function (m) { return { name: 'After ' + m + ' minutes', press: set(m * 60000, false) }; })) };
  }

  function more() {
    const entries = (lighter || []).map(function (l) { return { name: 'Play the lighter version: ' + l.name, press: function () { around.channel(l.key); } }; });
    const sound = track(playingSound());
    const text = track(want.text);
    const picture = SHAPES.filter(function (s) { return s.id === shape; })[0].name.split(',')[0].toLowerCase();
    if (ofType('TEXT').length) entries.push({ name: 'Subtitles: ' + (text ? text.name : 'off'), more: texts });
    if (ofType('AUDIO').length > 1) entries.push({ name: 'Sound: ' + (sound ? sound.name : 'none'), more: voices });
    entries.push({ name: 'Picture: ' + picture, more: shapes });
    entries.push({ name: 'Sleep timer: ' + (sleepAtEnd ? 'when this ends' : sleep ? 'in ' + Math.ceil((sleep - now()) / 60000) + ' min' : 'off'), more: sleeps });
    if (p.live) entries.push({ name: 'Back to the last channel', press: function () { other('last'); } });
    entries.push({ name: 'Technical details', press: function () { openDetails(true); } });
    return { name: p.title, entries: entries };
  }

  function menuMove(way) {
    menu.at = Math.min(menu.entries.length - 1, Math.max(0, menu.at + way));
    drawMenu();
  }

  function menuPress() {
    const e = menu.entries[menu.at];
    if (!e) return;
    if (e.more) return openMenu(e.more, more);
    menu = null;
    e.press();
    show();
  }

  function menuBack() {
    const back = menu.back, out = menu.out;
    menu = null;
    if (back) return openMenu(back);
    show();
    if (out) out();
  }

  // What is over the picture

  function make(tag, name, into) {
    const e = document.createElement(tag);
    if (name) e.className = name;
    if (into) into.appendChild(e);
    return e;
  }

  /** Changes only what is different, because each change costs a slow TV time. */
  function put(e, text) { if (e.pvText !== text) { e.pvText = text; e.textContent = text; } }
  function see(e, yes) { if (e.pvSeen !== yes) { e.pvSeen = yes; e.style.display = yes ? '' : 'none'; } }

  function build() {
    const old = document.getElementById('player');
    if (old) old.parentNode.removeChild(old);
    const root = make('div', '');
    root.id = 'player';
    // The TV's own picture is behind this page, and this element is the hole for it.
    const video = make('object', 'pv-video', root);
    video.type = 'application/avplayer';
    const u = { root: root };
    u.cover = make('div', 'pv-cover', root);
    u.top = make('div', 'pv-lines pv-lines-top', root);
    u.lines = make('div', 'pv-lines', root);
    u.bar = make('div', 'pv-bar', root);
    const head = make('div', 'pv-head', u.bar);
    u.icon = make('div', 'pv-icon', head);
    u.mark = make('div', 'pv-mark', head);
    u.title = make('div', 'pv-title', head);
    u.time = make('div', 'pv-time', head);
    u.facts = make('div', 'pv-facts', u.bar);
    u.track = make('div', 'pv-track', u.bar);
    u.part = make('div', 'pv-part', u.track);
    u.text = make('div', 'pv-text', u.bar);
    u.buttons = make('div', 'pv-buttons', u.bar);
    u.foot = make('div', 'pv-foot', u.bar);
    u.say = make('div', 'pv-say', u.foot);
    u.state = make('div', 'pv-state', u.foot);
    u.dim = make('div', 'pv-dim', root);
    u.card = make('div', 'pv-card', root);
    u.cardHead = make('div', 'pv-card-head', u.card);
    u.cardTitle = make('div', 'pv-card-title', u.card);
    put(make('div', 'pv-card-foot', u.card), 'Press OK to play now, Back to go to the lists.');
    u.menu = make('div', 'pv-menu', root);
    u.panel = make('div', 'pv-panel', u.menu);
    u.details = make('div', 'pv-details', root);
    [u.dim, u.card, u.menu, u.details, u.bar].forEach(function (e) { see(e, false); });
    const c = around.colours || {};
    Object.keys(c).forEach(function (k) { root.style.setProperty('--pv-' + k.toLowerCase(), String(c[k])); });
    document.body.appendChild(root);
    document.documentElement.classList.add('pv-open');
    return u;
  }

  /** What keeps the picture from coming, or what was done about something. */
  function saying(time) {
    if (message) return message;
    if (told && time < telling) return told;
    if (zapNext) return '';
    if (waitingFor && !opened) return 'Opening the next episode…';
    if (!first) {
      const s = Math.floor((time - began) / 1000);
      const what = s >= 15 ? 'No answer from the provider yet' : tries ? 'Reconnecting…' : 'Connecting…';
      return s > 0 ? what + ' ' + s + ' s' : what;
    }
    if (buffering && !paused && time - buffering > 1500) return 'Waiting for the provider… ' + Math.floor((time - buffering) / 1000) + ' s';
    return '';
  }

  /** "1920 × 1080, H.264  ·  Dolby Digital 5.1", as the other apps say it. */
  function about() {
    const v = ofType('VIDEO')[0];
    const a = track(playingSound());
    const parts = [];
    if (v) parts.push([v.width ? v.width + ' × ' + v.height : '', v.codec].filter(Boolean).join(', '));
    if (a) parts.push([a.codec, a.wide].filter(Boolean).join(' '));
    if (first) parts.push('first picture after ' + seconds(first));
    return parts.filter(Boolean).join('  ·  ');
  }

  function paint() {
    if (!p || !ui) return;
    const time = now();
    const u = ui;
    see(u.cover, !first || !opened);
    if (small) {
      [u.menu, u.details, u.dim, u.card, u.bar].forEach(function (e) { see(e, false); });
      return around.says(after ? 'Next episode' : saying(time));
    }
    see(u.menu, !!menu);
    see(u.details, detailsOpen);
    // A picture that stands still for long can stay in some screens.
    see(u.dim, paused && time - still > 180000);
    see(u.card, after > 0);
    if (after) {
      see(u.bar, false);
      lift(false);
      put(u.cardHead, p.autoNext && alone >= ALONE ? 'Still watching?' : p.autoNext ? 'The next episode starts in ' + Math.ceil((after - time) / 1000) + ' s' : 'Next episode');
      put(u.cardTitle, p.next);
      return;
    }
    // It stays while something is being chosen from it.
    if (button >= 0 && (menu || around.asking && around.asking())) until = time + 10000;
    if (time >= until) button = -1;
    if (button >= 0) {
      const was = buttons[button] && buttons[button].kind;
      buttons = row();
      button = Math.max(0, buttons.findIndex(function (b) { return b.kind === was; }));
    }
    const say = saying(time);
    const seen = !detailsOpen && trial < 0 && (say !== '' || paused || target >= 0 && !arrive || time < until);
    see(u.bar, seen);
    if (!seen) return lift(false);
    const play = zapNext || p;
    const tells = play === p && p.live ? on : null;
    if (p.past && play === p) learnAired(target >= 0 ? target : position);
    const place = target >= 0 ? target : position;
    see(u.icon, !play.live && (paused || !say));
    if (u.icon.pvPaused !== paused) {
      u.icon.pvPaused = paused;
      u.icon.className = 'pv-icon ' + (paused ? 'pv-paused' : 'pv-playing');
    }
    see(u.mark, !!play.live);
    put(u.mark, 'LIVE');
    put(u.title, tells ? tells.title : play.title || '');
    put(u.time, play.live ? '' : length > 0 ? clock(place) + ' / ' + clock(length) : clock(place));
    const facts = tells ? tells.facts : play.past && aired ? aired.note : '';
    see(u.facts, !!facts);
    put(u.facts, facts || '');
    const part = tells ? Number(tells.part) : !play.live && length > 0 ? place / length : -1;
    see(u.track, part >= 0);
    const wide = (Math.min(1, Math.max(0, part)) * 100).toFixed(1) + '%';
    if (part >= 0 && u.part.pvWide !== wide) u.part.style.width = u.part.pvWide = wide;
    see(u.text, !!(tells && tells.text));
    if (tells) put(u.text, tells.text || '');
    const choosing = button >= 0;
    see(u.buttons, choosing);
    if (choosing) drawButtons();
    // What went wrong has to be seen, whatever is being chosen.
    see(u.foot, !choosing || say !== '');
    put(u.say, say || (play.live ? 'Up and down: channels.  OK: more' : paused ? 'OK: play.  Down: more' : 'Left and right: skip.  OK: pause.  Down: more'));
    put(u.state, say || play !== p ? '' : about());
    lift(true);
  }

  /** When this place in a programme of the past was on. */
  function learnAired(place) {
    const at = Math.floor(place / 20000);
    if (at === airedAt) return;
    airedAt = at;
    const key = p.key;
    promise(function () { return around.aired(key, Math.round(place)); }).then(function (it) {
      if (!p || p.key !== key || !it) return;
      aired = it;
    }, function () {});
  }

  /** Subtitles stand above the bar while it is there. */
  function lift(up) {
    const bottom = up ? ui.bar.offsetHeight + 22 : 54;
    if (ui.lines.pvBottom !== bottom) {
      ui.lines.pvBottom = bottom;
      ui.lines.style.bottom = bottom + 'px';
    }
  }

  function drawButtons() {
    const now = buttons.map(function (b) { return b.kind + b.icon + b.state; }).join('|') + '|' + button;
    if (ui.buttons.pvText === now) return;
    ui.buttons.pvText = now;
    ui.buttons.textContent = '';
    buttons.forEach(function (b, i) {
      const e = make('div', 'pv-button' + (i === button ? ' pv-on' : '') + (b.icon === 'starFull' || b.kind === 'text' && b.state !== 'Off' ? ' pv-lit' : ''), ui.buttons);
      if (around.icon) e.appendChild(around.icon(b.icon));
      make('div', 'pv-button-name', e).textContent = b.name;
      make('div', 'pv-button-state', e).textContent = b.state;
    });
  }

  function drawMenu() {
    ui.panel.textContent = '';
    const wide = menu.entries.some(function (e) { return e.name.length > 37; }), left = Player.chosen(wide ? 1280 : 720);
    ui.panel.className = 'pv-panel' + (wide ? ' pv-wide' : '') + (left >= 0 ? ' pv-above' : '');
    ui.panel.style.left = left >= 0 ? left + 'px' : '';
    ui.menu.style.background = left >= 0 ? 'none' : '';
    make('div', 'pv-menu-name', ui.panel).textContent = menu.name;
    // As many as fit, around the chosen one.
    const most = left >= 0 ? 9 : 12;
    const from = Math.min(Math.max(0, menu.at - most / 2 | 0), Math.max(0, menu.entries.length - most));
    menu.entries.slice(from, from + most).forEach(function (e, i) {
      const row = make('div', 'pv-entry' + (from + i === menu.at ? ' pv-on' : '') + (e.more ? ' pv-more' : ''), ui.panel);
      row.textContent = (e.on ? '✓  ' : '') + e.name;
    });
  }

  function clock(ms) {
    const s = Math.max(0, Math.floor(ms / 1000));
    const two = function (n) { return (n < 10 ? '0' : '') + n; };
    return s >= 3600 ? Math.floor(s / 3600) + ':' + two(Math.floor(s / 60) % 60) + ':' + two(s % 60) : Math.floor(s / 60) + ':' + two(s % 60);
  }

  function seconds(ms) { return (ms / 1000).toFixed(1) + ' s'; }

  // The details page

  function note(what, more) {
    const time = (now() - taken) / 1000;
    const text = what + (more ? '  ' + more : '');
    const last = log[log.length - 1];
    if (last && last.text === text) {
      last.times++;
      return;
    }
    log.push({ time: time, text: text, times: 1 });
    if (log.length > 150) log.shift();
  }

  /** Whatever a TV hands over, as text. */
  function shown(x) {
    if (x === undefined || x === null) return '';
    if (typeof x !== 'object') return String(x);
    try { return JSON.stringify(x); } catch (e) { return String(x); }
  }

  /** From here on no part of this address is ever shown. */
  function hide(url) {
    const add = function (s) {
      if (s.length > 3 && !/^(https?|live|movie|series|play|index|stream|username|password|token|m3u8|mpegts|output|type|video|player_api|get|php)$/i.test(s) && secrets.indexOf(s) < 0) secrets.push(s);
    };
    String(url).split(/[\/?&=:#@,;|+\s]+/).forEach(function (s) {
      add(s);
      add(s.replace(/\.[a-z0-9]{2,4}$/i, ''));
      try { add(decodeURIComponent(s)); } catch (e) { /* It is no such text. */ }
    });
    secrets.sort(function (a, b) { return b.length - a.length; });
  }

  /** Text from the TV can hold the address, which holds the login. The page gets photographed. */
  function clean(text) {
    let s = String(text).replace(/[\u0000-\u0008\u000b-\u001f]/g, '').replace(/\n/g, '⏎');
    s = s.replace(/[a-z][a-z0-9+.-]*:(?:\\?\/){2}[^\s"'<>]*/gi, '(address)').replace(/\b\d{1,3}(?:\.\d{1,3}){3}(?::\d+)?\b/g, '(address)');
    secrets.forEach(function (x) { if (s.indexOf(x) >= 0) s = s.split(x).join('…'); });
    return s;
  }

  function device() {
    const parts = [];
    try { parts.push(window.webapis.productinfo.getRealModel() || window.webapis.productinfo.getModel()); } catch (e) { /* Not allowed or not there. */ }
    try { parts.push('Tizen ' + window.tizen.systeminfo.getCapability('http://tizen.org/feature/platform.version')); } catch (e) { /* The same. */ }
    const web = /Chrom(?:e|ium)\/(\d+)/.exec(navigator.userAgent);
    if (web) parts.push('web engine ' + web[1]);
    const v = ask('getVersion');
    if (v) parts.push('AVPlay ' + v);
    return parts.filter(Boolean).join('  ·  ');
  }

  /** [heading, lines] of all there is to know, with nothing personal in it. */
  function report() {
    if (!p) return [];
    const time = now();
    const busy = seeking || opened && !started;
    const all = [];
    const status = opened ? state() : 'closed';
    const speed = busy || !/READY|PLAYING|PAUSED/.test(status) ? '' : ask('getStreamingProperty', 'CURRENT_BANDWIDTH');
    const stream = [
      'State: ' + status + (seeking ? ', seeking' : '') + (buffering ? ', buffering ' + percent + ' %' : '') + (paused ? ', paused by the user' : ''),
      'Place: ' + (p.live ? 'live, clock ' + (clockAt < 0 ? 'silent' : clock(clockAt)) : clock(position) + ' of ' + (length ? clock(length) : 'unknown') + (target >= 0 ? ', going to ' + clock(target) : '')),
      'First picture: ' + (first ? 'after ' + seconds(first) : 'not yet') + (tries ? ', try ' + tries : ''),
      'Place on the screen: ' + (lies || 'none yet'),
      'Picture: ' + SHAPES.filter(function (s) { return s.id === shape; })[0].name + (speed ? ', bandwidth ' + speed : '')
    ];
    all.push(['TV', [device() || 'unknown']]);
    all.push(['Stream', stream]);
    all.push(['Tracks', tracks.length ? tracks.map(function (t) {
      const plays = t.type === 'AUDIO' && t.id === playingSound() || t.type === 'TEXT' && t.id === want.text;
      return (plays ? '✓ ' : '') + t.id + ' ' + t.type + ': ' + (t.type === 'VIDEO' ? '' : t.name + '  ') + t.raw;
    }) : ['none told']]);
    const lines = ['Shown: ' + (want.text < 0 ? 'off' : 'track ' + want.text + (have.text === want.text ? '' : ', not taken by the TV yet')) + (current.text === undefined ? '' : '.  The TV’s own choice: track ' + current.text)];
    Object.keys(heard).forEach(function (k) {
      const h = heard[k];
      const t = track(Number(k));
      lines.push((k === 'own' ? 'Without a choice' : 'Track ' + k + (t ? ' ' + t.name : '')) + ': ' + h.count + (h.count === 1 ? ' line' : ' lines') +
        (h.count ? ', last ' + seconds(time - h.last) + ' ago' : ', silent for ' + seconds(time - h.since)));
      h.first.forEach(function (l) { lines.push('   ' + l); });
    });
    if (!tracks.some(function (t) { return t.type === 'TEXT'; })) lines.push('The TV tells of no subtitle track');
    all.push(['Subtitles', lines]);
    all.push(['Events, in seconds since the start', log.slice().reverse().map(function (l) {
      return l.time.toFixed(1) + '  ' + l.text + (l.times > 1 ? '  × ' + l.times : '');
    })]);
    return all.map(function (s) { return [s[0], s[1].map(clean)]; });
  }

  function openDetails(yes) {
    detailsOpen = yes;
    menu = null;
    button = -1;
    if (yes) {
      drawDetails();
      ui.details.scrollTop = 0;
    }
    paint();
  }

  function drawDetails() {
    detailsDrawn = now();
    // Seen by a camera that is held still for a moment, so it is all on one page as far as possible.
    const at = ui.details.scrollTop;
    ui.details.textContent = '';
    make('div', 'pv-details-foot', ui.details).textContent = 'No address or login is shown here.  Up and down: scroll.  Right: test small pictures.  ' + (p.live ? 'Left: test live subtitles.  ' : '') + 'Back: close';
    make('div', 'pv-details-name', ui.details).textContent = 'Technical details';
    const left = make('div', 'pv-column', ui.details);
    const right = make('div', 'pv-column pv-events', ui.details);
    report().forEach(function (s) {
      const into = /^Events/.test(s[0]) ? right : left;
      make('div', 'pv-section', into).textContent = s[0];
      s[1].forEach(function (l) { make('div', 'pv-line', into).textContent = l; });
    });
    ui.details.scrollTop = at;
  }

  // For the main page

  function repeating(e) { repeats = !!e.repeat; }

  /** Into the corner beside the lists, or over the whole screen again. */
  function box(to) {
    if (small === to && ui.root.pvBoxed === to) return;
    if (trial >= 0) tryOut(-1);
    tryLive(false);
    small = ui.root.pvBoxed = to;
    menu = null;
    detailsOpen = false;
    button = -1;
    ui.root.className = to ? 'pv-corner' : '';
    document.documentElement.classList.toggle('pv-open', !to);
    document.documentElement.classList.toggle('pv-small', to);
    if (to) clearLines(); else around.says('');
    show();
    // First the page, then the picture, and once more in case the TV was not ready for it.
    const mine = turn;
    const again = function () { if (mine === turn && p && ui && small === to && free()) applyShape(); };
    again();
    requestAnimationFrame(function () { setTimeout(again, 60); });
    setTimeout(again, 500);
  }

  // What the app around it may leave out.
  const ALONE_AROUND = {
    flow: function () { return ''; }, lighter: function () { return []; }, replayAt: function () { return null; }, replayed: function () {}, aired: function () { return null; },
    says: function () {}, back: function () { Player.close(); }, channels: function () {}, channel: function () {}, menu: function () { openMenu(more); }
  };

  window.Player = {
    isOpen: false,

    /** `corner`: beside the lists, if it is not over the whole screen already. */
    open: function (play, with_, corner) {
      if (!play) return;
      around = Object.assign({}, ALONE_AROUND, with_ || around);
      alone = 0;
      if (!Player.isOpen) {
        Player.isOpen = true;
        ui = build();
        detailsOpen = false;
        document.addEventListener('visibilitychange', visible);
        window.addEventListener('keydown', repeating, true);
        try {
          NAMED.forEach(function (n) { try { window.tizen.tvinputdevice.registerKey(n); } catch (e) { /* This remote control has no such key. */ } });
        } catch (e) { /* No TV. */ }
        timer = setInterval(tick, 250);
        sleep = 0;
        sleepAtEnd = false;
        box(!!corner);
      }
      take(play);
    },

    box: function (to) { if (p) box(to); },

    close: function () {
      if (!p) return;
      const last = p;
      remember();
      turn++;
      session++;
      clearTimeout(trialTimer);
      trial = -1;
      shut();
      p = null;
      if (live) { tryLive(false); saver(true); }
      Player.isOpen = small = false;
      clearInterval(timer);
      clearTimeout(goTimer);
      clearTimeout(zapTimer);
      goTimer = 0;
      menu = null;
      detailsOpen = false;
      after = 0;
      document.removeEventListener('visibilitychange', visible);
      window.removeEventListener('keydown', repeating, true);
      document.documentElement.classList.remove('pv-open');
      document.documentElement.classList.remove('pv-small');
      if (ui.root.parentNode) ui.root.parentNode.removeChild(ui.root);
      ui = null;
      if (around.closed) around.closed(last);
    },

    key: key,

    /** Shows the row of buttons, or the menu if there is no room for them now. */
    buttons: function () { if (live) return; if (after || detailsOpen) around.menu(p); else toButtons(); },
    refresh: function () { if (p) refresh(); },

    /** Where a menu of this width belongs, above the chosen button. -1 without one. */
    chosen: function (wide) { return !p || small || button < 0 ? -1 : Math.min(80 + button * 222, 1840 - wide); },

    /** What has a button, but not now. `press` is given what opens the app's menu again. */
    rest: function () {
      const there = row().map(function (b) { return b.kind; });
      return everyButton().filter(function (b) { return there.indexOf(b.kind) < 0; }).map(function (b) {
        return { name: b.name + (b.state ? ': ' + b.state.toLowerCase() : ''), more: !!b.more, press: function (out) { if (!p) return; b.press(); if (menu) menu.out = out; } };
      });
    },
    technical: function () { button = -1; openDetails(true); show(); },
    last: function () { other('last'); },

    /** The details page as text. */
    details: function () { return report().map(function (s) { return s[0] + '\n' + s[1].join('\n'); }).join('\n\n'); },

    // For the tests
    cleanLine: cleanLine,
    language: language
  };
  Object.defineProperty(Player, 'small', { get: function () { return small; } });
  Object.defineProperty(Player, 'play', { get: function () { return p; } });
})();
