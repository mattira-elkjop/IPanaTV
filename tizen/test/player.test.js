/*
 * Tests of the player page on a pretend TV (`avplay.js`), in a browser without a window.
 *
 *   node tizen/test/player.test.js [--old=<chrome of Chromium 69>] [--shots=<folder>] [part of a test's name]
 *
 * It needs Playwright with its browser. With `--old` it runs in that browser instead, as the TVs of 2020
 * have it. The body of each test runs inside the page: `TV` is the pretend TV and `Main` the rest of the app.
 */
'use strict';
const fs = require('fs');
const path = require('path');

const app = path.join(__dirname, '..', 'app');
const option = (name) => (process.argv.find((a) => a.startsWith('--' + name + '=')) || '').slice(name.length + 3);
const wanted = process.argv.slice(2).filter((a) => !a.startsWith('--')).join(' ');
const tests = [];
const test = (name, body) => tests.push([name, body]);

/** What every test starts with, inside the page. */
const tools = () => {
  window.K = { LEFT: 37, UP: 38, RIGHT: 39, DOWN: 40, OK: 13, BACK: 10009, PLAY: 415, PAUSE: 19, PLAY_PAUSE: 10252, STOP: 413, REWIND: 412, FORWARD: 417, CH_UP: 427, CH_DOWN: 428, INFO: 457, RED: 403, CAPTION: 10221 };
  window.ok = (yes, what) => { if (!yes) throw new Error(what || 'not so'); };
  window.same = (is, want, what) => { const [a, b] = [JSON.stringify(is), JSON.stringify(want)]; if (a !== b) throw new Error((what ? what + ': ' : '') + a + ' instead of ' + b); };
  window.near = (is, want, by, what) => { if (Math.abs(is - want) > by) throw new Error((what ? what + ': ' : '') + is + ' instead of about ' + want); };
  window.watch = async (play, plan, ms) => { if (plan) TV.plans.push(plan); Player.open(play, Main.around); await TV.pass(ms === undefined ? 3000 : ms); };
  // Fields as TVs of several years tell them, one with letters that are no JSON.
  window.TRACKS = [
    { index: 0, type: 'VIDEO', extra_info: '{"fourCC":"H264","Width":"1920","Height":"1080","Bit_rate":"5000000"}' },
    { index: 1, type: 'AUDIO', extra_info: '{"language":"eng","channels":"6","sample_rate":"48000","bit_rate":"384000","fourCC":"AC3"}' },
    { index: 2, type: 'AUDIO', extra_info: '{ "track_lang" : "fi-FI", "codec_fourCC" : "AACL", "channels" : 2 }' },
    { index: 3, type: 'TEXT', extra_info: '{"track_num":"0","track_lang":"fin","subtitle_type":"1","fourCC":"SRT"}' },
    { index: 4, type: 'TEXT', extra_info: "{'language':'swe', subtitle_type: 2}\u0000" },
    { index: 5, type: 'TEXT', extra_info: '' }
  ];
  window.WITH = { tracks: TRACKS, current: [{ index: 0, type: 'VIDEO', extra_info: '' }, { index: 1, type: 'AUDIO', extra_info: '' }, { index: 3, type: 'TEXT', extra_info: '' }] };
  window.last = () => Main.records[Main.records.length - 1];
};

test('a film starts, and writes down its place at least every 5 seconds', async () => {
  await watch(Main.film(), null, 1000);
  same(TV.calls.slice(0, 3), ['open', 'setListener', 'setDisplayRect']);
  same(TV.rect, [0, 0, 1920, 1080]);
  same(TV.saver, 0, 'screen saver');
  ok(document.querySelector('#player object[type="application/avplayer"]'));
  await TV.pass(20500);
  const all = Main.records.map((r) => r[1]);
  ok(all.length >= 4, 'records: ' + all);
  all.slice(1).forEach((x, i) => ok(x - all[i] <= 5000, 'gap ' + all));
  same(last()[2], 3600000);
  Player.close();
  same(Main.closed, ['film']);
  near(last()[1], TV.at() || 20500, 1500);
  same([TV.open, TV.state(), TV.saver, Player.isOpen, !!document.getElementById('player')], [0, 'NONE', 1, false, false]);
});

test('it resumes where it was left', async () => {
  await watch(Main.film({ start: 1500000, length: 3600000 }));
  same(TV.seeks, [1500000]);
  near(last() ? last()[1] : TV.at(), 1500000, 3000);
  await TV.pass(6000);
  ok(last()[1] >= 1500000 && last()[1] < 1510000, String(last()));
});

test('a failed start keeps the resume point', async () => {
  TV.defaults.fail = 'PLAYER_ERROR_CONNECTION_FAILED';
  await watch(Main.film({ start: 1500000, length: 3600000 }), null, 60000);
  same(TV.opened.length, 6);
  ok(/provider does not answer.*press OK/.test(said('pv-say')), said('pv-say'));
  Player.close();
  same(Main.records, []);
  same(Main.closed, ['film']);
});

test('the same when the TV tells it by onerror, or never answers', async () => {
  TV.plans.push({ fail: 'PLAYER_ERROR_CONNECTION_FAILED', failBy: 'onerror' }, { silentPrepare: true });
  await watch(Main.film({ start: 1500000 }), null, 34000);
  same(TV.opened.length, 2);
  await TV.pass(6000);
  same(TV.opened.length, 3);
  near(TV.at(), 1500000, 6000);
  same([Main.records.filter((r) => r[1] < 1500000), TV.most], [[], 1]);
});

test('a resume that the TV does not carry out is tried again, and never loses the place', async () => {
  await watch(Main.film({ start: 1500000 }), { seekIgnored: 1 }, 6000);
  ok(TV.at() > 1500000, 'second try');
  Player.close();
  Main.records.length = 0;
  await watch(Main.film({ start: 1500000 }), { seekIgnored: 99 }, 11000);
  ok(/could not go to where you stopped/.test(said('pv-say')), said('pv-say'));
  Player.close();
  same(Main.records, []);
});

test('a seek without an answer does not hold it up', async () => {
  await watch(Main.film({ start: 1500000 }), { seekSilent: true }, 12000);
  same([TV.state(), TV.wrong], ['PLAYING', []]);
  ok(TV.at() > 1500000);
});

test('one connection at a time under fast channel changes', async () => {
  TV.defaults.duration = 0;
  Main.stepTime = 120;
  await watch(Main.channel(10), null, 300);
  await press(K.CH_UP, 6, 130);
  await press(K.CH_DOWN, 2, 120);
  await press(K.UP, 1, 700);
  await press(K.DOWN, 3, 400);
  await TV.pass(5000);
  same([TV.most, TV.open, TV.wrong], [1, 1, []]);
  ok(TV.opened[TV.opened.length - 1].endsWith('/16.ts'), TV.opened.join());
  ok(TV.opened.length < 8, 'opened ' + TV.opened.length);
  same(said('pv-title'), 'Channel 16');
});

test('one press changes the channel at once, and the first one has none before it', async () => {
  await watch(Main.channel(2));
  await press(K.UP, 1, 0);
  same(TV.opened.length, 2);
  await TV.pass(3000);
  await press(K.UP);
  same(TV.opened.length, 2);
  same(TV.state(), 'PLAYING');
});

test('last channel, and the keys that are left to the main page', async () => {
  await watch(Main.channel(2));
  Main.asked = 0;
  Player.close();
  await (Player.open(Main.channel(2), Object.assign({ channels: () => Main.asked++ }, Main.around)), TV.pass(3000));
  same([await press(K.RED), await press(49), await press(K.LEFT), Main.asked], [false, false, true, 1]);
  await press(K.RIGHT);
  ok(/no earlier channel/.test(said('pv-say')), said('pv-say'));
  Main.last = Main.channel(7);
  await press(K.RIGHT);
  await TV.pass(2000);
  same([said('pv-title'), TV.most], ['Channel 7', 1]);
});

test('jumps add up and are carried out once', async () => {
  await watch(Main.film({ start: 600000 }));
  const before = TV.seeks.length;
  await press(K.RIGHT, 4);
  same(TV.seeks.length, before, 'while pressing');
  ok(/^10:4\d \//.test(said('pv-time')), said('pv-time'));
  await press(K.LEFT, 1);
  await TV.pass(1500);
  same(TV.seeks.length, before + 1);
  near(TV.seeks[before], 632500, 1500);
  near(last()[1], 633000, 2000, 'written down after the jump');
  await press(K.REWIND, 2);
  await TV.pass(3000);
  near(TV.at(), 615500, 3500);
  same(TV.wrong, []);
});

test('a held key goes faster, and stays inside the film', async () => {
  await watch(Main.film({ start: 600000 }));
  await hold(K.RIGHT, 3000);
  await TV.pass(1500);
  ok(TV.at() > 850000 && TV.at() < 1200000, String(TV.at()));
  await hold(K.FORWARD, 20000);
  await TV.pass(700);
  near(TV.seeks[TV.seeks.length - 1], 3595000, 1);
  await hold(K.LEFT, 30000);
  await TV.pass(700);
  same([TV.seeks[TV.seeks.length - 1], Player.isOpen, TV.most], [0, true, 1]);
});

test('a jump during a jump is carried out after it', async () => {
  await watch(Main.film({ start: 600000 }), { seekTime: 2000 }, 6000);
  await press(K.RIGHT, 1, 700);
  await press(K.RIGHT, 2, 200);
  await TV.pass(6000);
  same([TV.seeks.length, TV.wrong], [3, []]);
  near(TV.seeks[2] - TV.seeks[1], 20000, 1);
});

test('pause, and what comes after it', async () => {
  await watch(Main.film());
  await press(K.OK);
  same([TV.state(), TV.saver], ['PAUSED', 1]);
  near(last()[1], TV.at(), 600);
  const at = TV.at();
  await TV.pass(60000);
  same([TV.at(), TV.state(), TV.opened.length], [at, 'PAUSED', 1]);
  ok(said('pv-bar') !== null);
  await TV.pass(150000);
  ok(said('pv-dim') !== null, 'dark after three minutes');
  await press(K.PLAY_PAUSE);
  same([TV.state(), TV.saver, said('pv-dim')], ['PLAYING', 0, null]);
  await press(K.PAUSE);
  same(TV.state(), 'PAUSED');
  await press(K.PAUSE);
  same(TV.state(), 'PAUSED');
  await press(K.PLAY);
  same(TV.state(), 'PLAYING');
  // Holding OK is one press.
  await hold(K.OK, 1500);
  same(TV.state(), 'PAUSED');
});

test('from the beginning, in the buttons', async () => {
  await watch(Main.film({ start: 600000 }));
  await press(K.DOWN);
  same(named(), 'Picture, From start, Sleep timer, More');
  await press(K.RIGHT);
  await press(K.OK);
  await TV.pass(1000);
  ok(TV.at() < 3000);
  ok(last()[1] < 3000, String(last()));
});

test('a film connects again at the same place after a loss', async () => {
  await watch(Main.film({ start: 600000 }), null, 10000);
  Main.address = 'http://line.example.com:8080/movie/alice/s3cretpass/new.mkv';
  TV.lose();
  same(TV.open, 0);
  await TV.pass(300);
  ok(/stopped. Reconnecting/.test(said('pv-say')), said('pv-say'));
  await TV.pass(5000);
  same([TV.opened.length, TV.most, Main.sources], [2, 1, 1]);
  ok(TV.opened[1].endsWith('new.mkv'), 'a new address');
  near(TV.seeks[1], 608000, 3000);
  ok(Main.records.every((r) => r[1] >= 600000), JSON.stringify(Main.records));
  // It ends far before its end: that is a loss too.
  TV.finish();
  await TV.pass(6000);
  same([TV.opened.length, Player.isOpen], [3, true]);
});

test('a channel connects again by itself, waiting longer each time', async () => {
  await watch(Main.channel(3), null, 5000);
  TV.defaults.fail = 'PLAYER_ERROR_CONNECTION_FAILED';
  const from = TV.now();
  const times = [];
  const open = webapis.avplay.open;
  webapis.avplay.open = function (u) { times.push(TV.now() - from); return open(u); };
  TV.finish();
  await TV.pass(60000);
  same(times.length, 5);
  ok(times[0] < 1000, 'soon at first');
  const gaps = times.slice(1).map((t, i) => t - times[i]);
  ok(gaps.every((g, i) => !i || g > gaps[i - 1]), gaps.join());
  ok(/press OK to try again/.test(said('pv-say')), said('pv-say'));
  TV.defaults.fail = '';
  await press(K.OK);
  await TV.pass(3000);
  same([TV.state(), TV.most], ['PLAYING', 1]);
  ok(Main.records.every((r) => r[1] === 0 && r[2] === 0), 'a channel has no place');
});

test('a channel that only stands still is opened again', async () => {
  await watch(Main.channel(3), null, 5000);
  TV.stall(true);
  await TV.pass(3000);
  ok(/^Waiting for the provider… \d s/.test(said('pv-say')), said('pv-say'));
  await TV.pass(16000);
  same(TV.opened.length, 2);
  TV.stall(false);
  await TV.pass(24000);
  same([TV.opened.length, TV.most], [3, 1]);
});

test('a channel without a clock plays', async () => {
  await watch(Main.channel(3), { zeroClock: true }, 40000);
  same([TV.opened.length, TV.state(), said('pv-cover')], [1, 'PLAYING', null]);
});

test('errors tell what to do next', async () => {
  TV.defaults.fail = 'PLAYER_ERROR_NOT_SUPPORTED_FILE';
  await watch(Main.film(), null, 10000);
  same(TV.opened.length, 2);
  ok(/can’t play this kind of video/.test(said('pv-say')), said('pv-say'));
  Player.close();
  TV.defaults.fail = '';
  await watch(Main.film(), null, 3000);
  TV.defaults.fail = 'PLAYER_ERROR_CONNECTION_FAILED';
  const pass = async () => { for (let i = 0; i < 40; i++) { TV.event('PLAYER_MSG_HTTP_ERROR_CODE', '403 http://line.example.com:8080/movie/alice/s3cretpass/77001.mkv'); await TV.pass(1000); } };
  TV.lose();
  await pass();
  ok(/refused this \(403\)/.test(said('pv-say')), said('pv-say'));
  Player.close();
  const keep = webapis.avplay;
  delete webapis.avplay;
  await watch(Main.film(), null, 1000);
  ok(/own player does not answer/.test(said('pv-say')), said('pv-say'));
  await press(K.BACK);
  webapis.avplay = keep;
  same([Player.isOpen, Main.closed.length], [false, 3]);
});

test('the next episode follows by itself, and Back goes to the lists', async () => {
  await watch(Main.episode(1), null, 5000);
  TV.place(3599000);
  await TV.pass(1200);
  same(last(), ['episode 1', 3600000, 3600000]);
  same(TV.open, 0);
  ok(/starts in 8 s/.test(said('pv-card-head')), said('pv-card-head'));
  await TV.pass(9000);
  same([TV.opened.length, TV.state()], [2, 'PLAYING']);
  ok(TV.opened[1].endsWith('502.mkv'));
  TV.place(3599000);
  await TV.pass(1200);
  await press(K.OK, 1, 2000);
  ok(TV.opened[2].endsWith('503.mkv'));
  TV.place(3599000);
  await TV.pass(1200);
  await press(K.BACK);
  same([Player.isOpen, Main.closed], [false, ['episode 3']]);
});

test('after three by themselves it asks, and without autoNext it does not go on', async () => {
  await watch(Main.episode(1), null, 5000);
  for (let i = 0; i < 4; i++) { TV.place(3599000); await TV.pass(12000); }
  same([said('pv-card-head'), TV.opened.length], ['Still watching?', 4]);
  Player.close();
  await watch(Main.episode(1, { autoNext: false }), null, 5000);
  TV.place(3599000);
  await TV.pass(1200);
  same(said('pv-card-head'), 'Next episode');
  await TV.pass(21000);
  same([Player.isOpen, TV.opened.length], [false, 5]);
});

test('the end of a film closes it, and episodes by the buttons', async () => {
  await watch(Main.film(), null, 5000);
  TV.place(3599000);
  await TV.pass(1200);
  same([Player.isOpen, Main.closed, last()], [false, ['film'], ['film', 3600000, 3600000]]);
  await watch(Main.episode(2));
  await press(K.DOWN);
  same(named(), 'Next episode, Picture, Previous, Sleep timer, More');
  await press(K.RIGHT, 2);
  await press(K.OK, 1, 2000);
  ok(TV.opened[TV.opened.length - 1].endsWith('501.mkv'));
  Main.noBeside = true;
  await press(K.CH_UP);
  ok(/could not be opened/.test(said('pv-say')), said('pv-say'));
  same(TV.state(), 'PLAYING');
});

// A programme of the past: a jump needs another address, and the place counts from the programme's beginning.
test('catch-up jumps with a new address, and writes down the place in the programme', async () => {
  const asked = [], played = [];
  const around = Object.assign({}, Main.around, {
    replayAt: (key, at, to) => { asked.push([Math.round(at / 1000), Math.round(to / 1000)]); return { url: 'http://line.example.com/past/' + Math.floor(to / 60000), from: Math.floor(to / 60000) * 60000 }; },
    replayed: (key, yes) => played.push(yes), aired: () => ({ note: 'Was on at 18:00', most: 3000000, channel: 'channel 3' }), channel: (key) => { Main.went = key; }
  });
  Player.open(Main.film({ key: 'past', past: true, from: 600000, start: 630000, length: 3600000, url: 'http://line.example.com/past/10' }), around);
  await TV.pass(8000);
  same([TV.seeks || [], played], [[], [true]]);
  near(last()[1], 604000, 4000);
  await press(K.UP);
  ok(/Was on at 18:00/.test(said('pv-facts')), said('pv-facts'));
  await press(K.RIGHT, 6);
  await TV.pass(4000);
  ok(/past\/11$/.test(TV.opened[1]), TV.opened);
  same([TV.seeks || [], TV.most, TV.wrong], [[], 1, []]);
  await TV.pass(6000);
  near(last()[1], 665000, 6000);
  // Not beyond what there is yet.
  await hold(K.RIGHT, 20000);
  await TV.pass(3000);
  near(asked[asked.length - 1][1], 3000, 1);
  await press(K.DOWN);
  ok(/^Go to live/.test(said('pv-buttons')), said('pv-buttons'));
  await press(K.OK);
  same(Main.went, 'channel 3');
});

test('a programme that the provider does not have says what to do', async () => {
  TV.defaults.fail = 'PLAYER_ERROR_CONNECTION_FAILED';
  const played = [];
  Player.open(Main.film({ key: 'past', past: true, from: 0, start: 0, length: 3600000 }), Object.assign({}, Main.around, { replayed: (key, yes) => played.push(yes), aired: () => ({ note: '', most: 3600000, channel: 'c' }) }));
  await TV.pass(30000);
  ok(/No catch-up available/.test(said('pv-say')), said('pv-say'));
  same([played, Main.records, TV.opened.length], [[false], [], 3]);
});

test('it plays in the corner beside the lists, and over the whole screen again', async () => {
  const says = [];
  Player.open(Main.channel(2), Object.assign({}, Main.around, { says: (s) => says.push(s) }), true);
  await TV.pass(3000);
  same([TV.rect, Player.small, said('pv-bar')], [[1368, 24, 512, 288], true, null]);
  ok(/Connecting/.test(says.join()) && says[says.length - 1] === '', says);
  Player.box(false);
  await TV.pass(300);
  same([TV.rect, Player.small, TV.opened.length], [[0, 0, 1920, 1080], false, 1]);
  ok(said('pv-bar') !== null);
  Player.box(true);
  Player.open(Main.channel(3), Main.around, true);
  await TV.pass(3000);
  same([TV.rect, Player.small, TV.most], [[1368, 24, 512, 288], true, 1]);
  Player.close();
  same([Player.small, document.documentElement.className], [false, '']);
});

// Seen on a projector with Tizen 6.5: while it keeps the shape of the picture, a small one is put twice as far
// from the edges as it was told, and so out of the screen. Only when it fills its place, that is right.
test('a small picture is where its place is, also on TVs that move it', async () => {
  const where = () => TV.method === 'PLAYER_DISPLAY_MODE_LETTER_BOX' ? [TV.rect[0] * 2, TV.rect[1] * 2] : TV.rect.slice(0, 2);
  await watch(Main.channel(2));
  same([TV.method, where()], ['PLAYER_DISPLAY_MODE_LETTER_BOX', [0, 0]]);
  Player.box(true);
  await TV.pass(1500);
  same([where(), TV.rect], [[1368, 24], [1368, 24, 512, 288]]);
  Player.box(false);
  await TV.pass(1500);
  same([TV.method, TV.rect], ['PLAYER_DISPLAY_MODE_LETTER_BOX', [0, 0, 1920, 1080]]);
  Player.close();
  // A wide film keeps its shape there, in the middle.
  TV.plans.push({ tracks: [{ index: 0, type: 'VIDEO', extra_info: '{"Width":"1920","Height":"800"}' }] });
  Player.open(Main.channel(3), Main.around, true);
  await TV.pass(3000);
  same([where(), TV.rect], [[1368, 62], [1368, 62, 512, 213]]);
});

test('the picture test shows it small in six ways, with one connection, and ends whole', async () => {
  await watch(Main.channel(2));
  const opened = TV.opened.length;
  await press(K.INFO);
  await press(K.RIGHT);
  const name = () => (document.querySelector('.pv-trial-name') || {}).textContent;
  same([said('pv-details'), name(), TV.rect], [null, 'Picture A of A–F', [440, 24, 1440, 810]]);
  // By itself, or sooner with OK.
  await TV.pass(12500);
  same([name(), TV.rect], ['Picture B of A–F', [920, 24, 960, 540]]);
  for (const c of ['C', 'D', 'E']) { await press(K.OK); ok(name().includes(c), name()); }
  same([TV.rect, TV.opened.length], [[1368, 24, 512, 288], opened]);
  await press(K.OK);
  await TV.pass(3000);
  same([name(), TV.rect, TV.opened.length, TV.most], ['Picture F of A–F', [1368, 24, 512, 288], opened + 1, 1]);
  await press(K.OK);
  ok(/Which letters/.test(name()), name());
  await press(K.BACK);
  same([name(), TV.rect, Player.isOpen], [undefined, [0, 0, 1920, 1080], true]);
  // It can be left at any time, and closing ends it.
  await press(K.INFO);
  await press(K.RIGHT);
  await press(K.BACK);
  same([name(), TV.rect], [undefined, [0, 0, 1920, 1080]]);
  await press(K.INFO);
  await press(K.RIGHT);
  Player.close();
  await TV.pass(13000);
  same(Player.isOpen, false);
});

test('the sleep timer closes it, also after the next title', async () => {
  await watch(Main.channel(2));
  Player.buttons();
  await TV.pass(300);
  // To the left of the first one is "More", and the timer before it.
  await press(K.LEFT);
  await press(K.LEFT);
  ok(/pv-on/.test(document.querySelector('.pv-button:nth-child(2)').className) && /Sleep timerOff/.test(said('pv-buttons')), said('pv-buttons'));
  await press(K.OK);
  await press(K.DOWN);
  await press(K.OK);
  // The row stays, and tells how it is now.
  ok(/Sleep timer15 min/.test(said('pv-buttons')), said('pv-buttons'));
  await press(K.BACK);
  same([said('pv-buttons'), Player.isOpen], [null, true]);
  await press(K.CH_UP);
  await TV.pass(880000);
  ok(Player.isOpen);
  await TV.pass(30000);
  same([Player.isOpen, TV.open], [false, 0]);
});

test('a channel that keeps stopping gets a larger buffer, and then a lighter version', async () => {
  let help = '';
  const asked = [];
  Player.open(Main.channel(2), Object.assign({}, Main.around, { flow: (what, at, ahead) => { asked.push(what); const h = what === 1 ? help : ''; if (h) help = ''; return h; }, lighter: () => [{ key: 'less', name: 'Channel 2 SD' }], channel: (key) => { Main.went = key; } }));
  await TV.pass(5000);
  ok(asked[0] === 0 && asked.filter((a) => a === 1).length >= 2, asked);
  help = '8000';
  await TV.pass(3000);
  same(TV.opened.length, 2);
  ok(/buffer is now 8 s/.test(said('pv-say')), said('pv-say'));
  help = '-1';
  await TV.pass(3000);
  ok(/lighter version/.test(said('pv-say')), said('pv-say'));
  Player.buttons();
  await TV.pass(300);
  ok(named().startsWith('Lighter version, '), named());
  await press(K.OK);
  await press(K.OK);
  same([Main.went, TV.most], ['less', 1]);
});

test('tracks are named in English, whatever the TV calls their fields', async () => {
  await watch(Main.film(), WITH);
  await press(K.DOWN);
  same(named(), 'Subtitles, Sound, Picture, From start, Sleep timer, More');
  await press(K.OK);
  same([].map.call(document.querySelectorAll('.pv-entry'), (e) => e.textContent), ['✓  Off', 'Finnish', 'Swedish', 'Track 3']);
  await press(K.BACK);
  await press(K.DOWN);
  await press(K.RIGHT);
  await press(K.OK);
  same([].map.call(document.querySelectorAll('.pv-entry'), (e) => e.textContent), ['✓  English, 5.1', 'Finnish, stereo']);
  await press(K.DOWN);
  await press(K.OK);
  same([TV.chosen.AUDIO, Main.prefers], [2, [[false, 'Finnish']]]);
  same(['fin', 'fi', 'FI-fi', 'ger', 'deu', 'nb', 'und', '', undefined, 'Finnish', 'qzz', 'sr-Latn', 'smn'].map(Player.language),
    ['Finnish', 'Finnish', 'Finnish', 'German', 'German', 'Norwegian Bokmål', '', '', '', 'Finnish', 'QZZ', 'Serbian', 'Inari Sami']);
});

test('off means off', async () => {
  await watch(Main.film(), WITH);
  TV.subtitle(3000, 'Not asked for');
  same(lines(), []);
  ok(!TV.calls.includes('setSelectTrack'));
  await press(K.CAPTION);
  await press(K.DOWN);
  await press(K.OK);
  same([TV.chosen.TEXT, Main.prefers], [3, [[true, 'Finnish']]]);
  TV.subtitle(3000, 'Hei');
  same(lines(), ['Hei']);
  await press(K.CAPTION);
  await press(K.UP);
  await press(K.OK);
  same([lines(), Main.prefers[1]], [[], [true, '']]);
  TV.subtitle(3000, 'Still sent by the TV');
  same(lines(), []);
  // And it stays off when it connects again.
  TV.lose();
  await TV.pass(4000);
  TV.subtitle(3000, 'Still sent by the TV');
  same([lines(), TV.wrong], [[], []]);
});

test('the choice is remembered, for the next film and after a loss', async () => {
  await watch(Main.film({ audio: '=Finnish', subtitle: '=Swedish' }), WITH);
  same(TV.chosen, { AUDIO: 2, TEXT: 4 });
  TV.subtitle(2000, 'Hej');
  same(lines(), ['Hej']);
  TV.plans.push(WITH);
  TV.lose();
  same(lines(), []);
  await TV.pass(4000);
  same(TV.chosenNow(), { AUDIO: 2, TEXT: 4 });
  Player.close();
  await watch(Main.film({ subtitle: '=' }), WITH);
  TV.subtitle(2000, 'Hej');
  same([lines(), TV.chosenNow()], [[], {}]);
  Player.close();
  await watch(Main.film({ subtitle: '=Danish' }), WITH);
  TV.subtitle(2000, 'Hej');
  same([lines(), Main.prefers], [[], []]);
});

test('of two in one language the chosen one is kept after a loss', async () => {
  const plan = { tracks: TRACKS.concat([{ index: 6, type: 'TEXT', extra_info: '{"track_lang":"fin"}' }]) };
  await watch(Main.film({ subtitle: '=Finnish' }), plan);
  same(TV.chosen.TEXT, 3);
  await press(K.CAPTION);
  same(document.querySelectorAll('.pv-entry')[4].textContent, 'Finnish 2');
  await press(K.DOWN, 3);
  await press(K.OK);
  same(TV.chosen.TEXT, 6);
  TV.plans.push(plan);
  TV.lose();
  await TV.pass(4000);
  same(TV.chosenNow().TEXT, 6);
});

test('a choice while paused is carried out when the TV takes it, and a refused one is told', async () => {
  await watch(Main.film(), Object.assign({ stubborn: true }, WITH));
  await press(K.OK);
  await press(K.CAPTION);
  await press(K.DOWN);
  await press(K.OK, 1, 5000);
  same(TV.chosenNow(), {});
  await press(K.OK, 1, 1500);
  same(TV.chosenNow(), { TEXT: 3 });
  Player.close();
  await watch(Main.film({ subtitle: '=Swedish' }), Object.assign({ refuse: 4 }, WITH), 9000);
  ok(/could not change to Swedish/.test(said('pv-say')), said('pv-say'));
});

test('sound that Samsung TVs do not play', async () => {
  const dts = { index: 1, type: 'AUDIO', extra_info: '{"language":"eng","channels":"6","fourCC":"DTS"}' };
  await watch(Main.film(), { tracks: [TRACKS[0], dts, { index: 2, type: 'AUDIO', extra_info: '{"language":"eng","fourCC":"AC3"}' }], current: [{ index: 1, type: 'AUDIO' }] });
  same(TV.chosen.AUDIO, 2);
  Player.close();
  await watch(Main.film(), { tracks: [TRACKS[0], dts] });
  ok(/only has DTS sound/.test(said('pv-say')), said('pv-say'));
});

test('subtitles are cleaned of everything but slanted letters and the place at the top', async () => {
  const is = (raw, lines, top) => {
    const c = Player.cleanLine(raw);
    same([c.lines.map((l) => l.map((r) => (r.slanted ? '/' + r.text + '/' : r.text)).join('')), c.top], [lines, !!top], JSON.stringify(raw));
  };
  is('Hello', ['Hello']);
  is('<i>Hello</i> there', ['/Hello/ there']);
  is('<b>Hello</b> <font color="#ff0000">red</font>', ['Hello red']);
  is('One<br>Two<br/>Three', ['One', 'Two', 'Three']);
  is('One\\NTwo\\nThree\\hfour', ['One', 'Two', 'Three four']);
  is('One\r\nTwo\n\n', ['One', 'Two']);
  is('{\\an8}Up here', ['Up here'], true);
  is('{\\an2}Down here', ['Down here']);
  is('{\\a6}Up here', ['Up here'], true);
  is('{\\pos(320,40)\\fad(200,0)\\c&HFFFFFF&}{\\i1}Slanted{\\i0} not', ['/Slanted/ not']);
  is('{\\iclip(1,2,3,4)}No', ['No']);
  is('{\\p1}m 0 0 l 100 0 100 100{\\p0}Words', ['Words']);
  is('12,0,Default,,0,0,0,,A line, with a comma', ['A line, with a comma']);
  is('Dialogue: 0,0:00:01.00,0:00:02.00,Default,,0,0,0,,{\\i1}Hi', ['/Hi/']);
  is('7\n00:00:01,000 --> 00:00:02,000\nText', ['Text']);
  is('Tom &amp; Jerry &lt;3 &quot;x&quot; &#39;y&#39; &#x263A; &unknown;', ['Tom & Jerry <3 "x" \'y\' ☺ &unknown;']);
  is('&lt;i&gt;Sent twice&lt;/i&gt;', ['/Sent twice/']);
  is('I <3 you > me', ['I <3 you > me']);
  is('<i>Across\nlines</i>', ['/Across/', '/lines/']);
  is('{y:i}Old kind', ['/Old kind/']);
  is('<script>alert(1)</script>', ['alert(1)']);
  is('<img src=x onerror=alert(1)>Text', ['Text']);
  is('שלום\nمرحبا', ['שלום', 'مرحبا']);
  is('  - Yes.\n  - No.  ', ['- Yes.', '- No.']);
  is('1,000,000, he said', ['1,000,000, he said']);
  is('{\\an8}', [], true);
  is(null, []);
  is('\u0000', []);
});

test('subtitles go after their time, stay while paused, and go with a jump', async () => {
  await watch(Main.film({ subtitle: '=Finnish', start: 600000 }), WITH);
  TV.subtitle('2000', '<i>One</i>\nTwo');
  same(lines(), ['One|Two']);
  ok(document.querySelector('.pv-slanted').textContent === 'One');
  await TV.pass(1500);
  same(lines().length, 1);
  await press(K.OK);
  await TV.pass(20000);
  same(lines().length, 1, 'while paused');
  await press(K.OK, 1, 100);
  same(lines().length, 1);
  await TV.pass(500);
  same(lines(), [], 'after its time');
  TV.subtitle(5000, 'Before the jump');
  await press(K.RIGHT, 1, 550);
  same(lines(), []);
  await TV.pass(1000);
  TV.subtitle(5000, 'Before the change');
  await press(K.CAPTION);
  await press(K.DOWN);
  await press(K.OK);
  same([lines(), TV.chosen.TEXT], [[], 4]);
  TV.subtitle(0, 'No time told');
  await TV.pass(1500);
  same(lines().length, 1);
  await TV.pass(1000);
  same(lines(), []);
  TV.subtitle(4000, '{\\an8}Top');
  TV.subtitle(4000, 'Bottom');
  same([document.querySelector('.pv-lines-top').textContent, lines().length], ['Top', 2]);
  TV.subtitle(4000, 'Bottom');
  same(lines().length, 2, 'the same line twice');
  TV.subtitle(4000, '');
  same(lines(), []);
});

test('subtitles that are pictures are shown if they can be, and else told once', async () => {
  await watch(Main.film({ subtitle: '=Finnish' }), WITH);
  TV.subtitle(3000, 'data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==', '1');
  same(document.querySelectorAll('.pv-cue-image').length, 1);
  same(TV.now() && said('pv-say').includes('kind of subtitle'), false);
  await TV.pass(3500);
  TV.subtitle(3000, '\u0001\u0002', '1');
  same(lines(), []);
  await TV.pass(300);
  ok(/can’t show this kind of subtitle/.test(said('pv-say')), said('pv-say'));
  await TV.pass(9000);
  TV.subtitle(3000, 'http://line.example.com/x.png', 1);
  await TV.pass(300);
  same([said('pv-say'), document.querySelectorAll('.pv-cue-image').length], [null, 0]);
});

test('a film goes on at the same place after the app was in the background', async () => {
  await watch(Main.film({ start: 600000, audio: '=Finnish', subtitle: '=Finnish' }), WITH, 5000);
  const at = TV.at();
  TV.hide(true);
  near(last()[1], at, 600);
  same([TV.open, TV.calls[TV.calls.length - 1], TV.saver], [0, 'suspend', 1]);
  await TV.pass(100000);
  same([TV.open, TV.opened.length], [0, 1]);
  Main.address = 'http://line.example.com:8080/movie/alice/s3cretpass/new.mkv';
  TV.hide(false);
  await TV.pass(3000);
  same([TV.state(), TV.opened.length, TV.saver, TV.chosenNow()], ['PLAYING', 1, 0, { AUDIO: 2, TEXT: 3 }]);
  near(TV.restored[1], at, 600);
  ok(TV.restored[0].endsWith('new.mkv'));
  near(TV.at(), at, 4000);
  same(TV.wrong, []);
});

test('a paused film is still paused then, and a failed restore opens it anew', async () => {
  await watch(Main.film({ start: 600000 }), { restore: 'PLAYER_ERROR_CONNECTION_FAILED' }, 5000);
  await press(K.OK);
  TV.hide(true);
  await TV.pass(5000);
  TV.hide(false);
  await TV.pass(4000);
  same([TV.state(), TV.opened.length, TV.most], ['PAUSED', 2, 1]);
  near(TV.at(), 605000, 3000);
  await press(K.OK);
  TV.hide(true);
  TV.hide(false);
  await TV.pass(300);
  // Away once more before it is back.
  TV.hide(true);
  same(TV.open, 0);
  await TV.pass(5000);
  TV.hide(false);
  await TV.pass(4000);
  same([TV.state(), TV.most], ['PLAYING', 1]);
  near(TV.at(), 607000, 5000);
});

test('a channel is at the live moment again after the background, also while it was opening', async () => {
  await watch(Main.channel(3), null, 300);
  TV.hide(true);
  same(TV.open, 0);
  await TV.pass(60000);
  same(TV.opened.length, 1);
  TV.hide(false);
  await TV.pass(3000);
  same([TV.opened.length, TV.state()], [2, 'PLAYING']);
  TV.hide(true);
  TV.hide(false);
  await TV.pass(3000);
  same([TV.opened.length, TV.state(), TV.most, TV.wrong], [3, 'PLAYING', 1, []]);
});

test('the bar shows what is on, and the buttons of a channel come with a second OK', async () => {
  Main.now = { title: 'The Evening News', facts: 'Channel 3  ·  20:30 – 21:00', text: 'What happened today.', part: 0.4 };
  await watch(Main.channel(3), WITH, 9000);
  same(said('pv-bar'), null);
  await press(K.OK);
  same([said('pv-title'), said('pv-facts'), said('pv-text'), said('pv-mark')], ['The Evening News', 'Channel 3  ·  20:30 – 21:00', 'What happened today.', 'LIVE']);
  same(document.querySelector('.pv-part').style.width, '40%');
  await press(K.OK);
  same(named(), 'Subtitles, Sound, Picture, Sleep timer, More');
  await press(K.BACK);
  same([said('pv-buttons'), Player.isOpen], [null, true]);
  await press(K.PAUSE);
  ok(/can’t be paused/.test(said('pv-say')));
  same(TV.state(), 'PLAYING');
  await press(K.STOP);
  same(Player.isOpen, false);
});

test('the shape of the picture', async () => {
  const old = [{ index: 0, type: 'VIDEO', extra_info: '{"Width":"720","Height":"576"}' }];
  const choose = async (n) => { await press(10135); await press(K.OK); await press(K.UP, 3); await press(K.DOWN, n); await press(K.OK); };
  await watch(Main.film(), { tracks: old });
  await choose(1);
  same([TV.method, TV.rect], ['PLAYER_DISPLAY_MODE_LETTER_BOX', [0, -180, 1920, 1440]]);
  await choose(2);
  same([TV.method, TV.rect], ['PLAYER_DISPLAY_MODE_FULL_SCREEN', [0, 0, 1920, 1080]]);
  TV.smallOnly = true;
  await choose(1);
  ok(/can’t cut the edges/.test(said('pv-say')), said('pv-say'));
  same(TV.rect, [0, 0, 1920, 1080]);
});

test('settings go to the TV before it prepares', async () => {
  const p = Main.channel(3);
  p.agent = 'Made-up/1.0';
  Main.around.buffer = 8000;
  await watch(p);
  same([TV.sent, TV.buffer, TV.wrong], [{ USER_AGENT: 'Made-up/1.0' }, 8, []]);
  const c = TV.calls;
  ok(c.indexOf('setListener') < c.indexOf('prepareAsync') && c.indexOf('setDisplayRect') < c.indexOf('prepareAsync') && c.indexOf('prepareAsync') < c.indexOf('play'));
});

test('the trial of live subtitles has the only connection, and the channel comes back after it', async () => {
  const seen = [];
  window.Stream = {
    engine: () => ({ yes: ['H.264'], no: ['AC-3'] }),
    watch: (link) => {
      seen.push('begins with ' + TV.open);
      return { time: () => 30, choose: (n) => seen.push('chosen ' + n), stop: () => seen.push('ends with ' + TV.open),
        state: { status: 'answer 200', answered: 1, problem: 'at ' + link, tracks: [{ kind: 'dvb', language: 'swe' }, { kind: 'teletext', language: 'swe' }], subtitles: [{ kind: 'dvb', language: 'swe' }, { kind: 'teletext', language: 'swe' }], chosen: 0, bytes: 1e6, lost: 0, work: 9, ways: [], drawn: 2, stalls: 0 } };
    }
  };
  const channel = Main.channel();
  await watch(channel);
  await press(K.INFO);
  await press(K.LEFT);
  await TV.pass(2000);
  const page = document.getElementById('pv-live').textContent;
  ok(/✓ dvb Swedish/.test(page) && /teletext Swedish/.test(page), page);
  ok(!/http|\/live\//.test(page), 'it shows the address: ' + page);
  await press(K.DOWN);
  await TV.pass(20000);
  same([TV.open, TV.state()], [0, 'NONE']);
  await press(K.BACK);
  await TV.pass(4000);
  same(seen, ['begins with 0', 'chosen 1', 'ends with 0']);
  same([TV.open, TV.state(), !!document.getElementById('pv-live'), Player.isOpen], [1, 'PLAYING', false, true]);
  // And when everything is closed from within it.
  await press(K.INFO);
  await press(K.LEFT);
  Player.close();
  await TV.pass(3000);
  same([seen.length, TV.open, Player.isOpen, TV.saver], [5, 0, false, 1]);
  delete window.Stream;
});

test('the details page tells everything but the address and the login', async () => {
  const tracks = TRACKS.concat([{ index: 7, type: 'TEXT', extra_info: '{"track_lang":"eng","uri":"http:\\/\\/line.example.com:8080\\/movie\\/alice\\/s3cretpass\\/77001.mkv"}' }]);
  await watch(Main.film({ subtitle: '=Finnish' }), { tracks: tracks, current: WITH.current });
  for (const t of ['<i>First</i>', 'Second\nline', 'Third']) { TV.subtitle(1500, t); await TV.pass(300); }
  TV.event('PLAYER_MSG_HTTP_ERROR_CODE', { code: 302, url: 'http://line.example.com:8080/movie/alice/s3cretpass/77001.mkv' });
  TV.event('PLAYER_STREAMING_EVENT', 'host line.example.com at 192.0.2.17:8080 user alice');
  TV.listener().onerrormsg('PLAYER_ERROR_NONE', 'GET /movie/alice/s3cretpass/77001.mkv');
  await press(K.INFO);
  const all = document.querySelector('.pv-details').textContent;
  for (const x of ['example', 'alice', 's3cret', '77001', '192.0.2', 'http://', '8080']) ok(!all.includes(x), x + ' is shown: ' + all);
  for (const x of ['PRETEND55', 'Tizen 5.5', 'AVPlay 1.0', '3 lines', '<i>First</i>', 'Second⏎line', 'H264', 'onevent PLAYER_MSG_HTTP_ERROR_CODE', 'onbufferingcomplete', 'State: PLAYING', 'subtitle_type']) ok(all.includes(x), x + ' is missing: ' + all);
  ok(!all.includes('Third'));
  same(await press(K.INFO), true);
  same(said('pv-details'), null);
  // It can be opened for something that does not play, and stays while the channel changes.
  await press(K.DOWN);
  await press(K.RIGHT, 5);
  await press(K.OK);
  await press(K.DOWN, 6);
  await press(K.OK);
  ok(said('pv-details'));
  await press(K.BACK);
  same([said('pv-details'), Player.isOpen], [null, true]);
});

test('what was before it is not in the way, and late answers are left out', async () => {
  let late;
  Main.around.onNow = () => new Promise((done) => { late = done; });
  Player.open(Main.channel(1), Main.around);
  await TV.pass(500);
  const first = late;
  Player.open(Main.channel(2), Main.around);
  await TV.pass(100);
  first({ title: 'Of channel 1', facts: '', text: '', part: 0 });
  await TV.pass(3000);
  same([said('pv-title'), TV.most, TV.open, TV.wrong], ['Channel 2', 1, 1, []]);
  Player.close();
  Player.close();
  late({ title: 'After it was closed' });
  await TV.pass(5000);
  same([Player.isOpen, TV.open, Main.closed], [false, 0, ['channel 2']]);
  same(Player.key(13), false);
});

test('any keys at any moment leave one connection and no call in a wrong state', async () => {
  let seed = 7;
  const next = (n) => { seed = (seed * 1103515245 + 12345) % 2147483648; return Math.floor(seed / 65536) % n; };
  const keys = [37, 38, 39, 40, 13, 13, 13, 10009, 415, 19, 10252, 412, 417, 427, 428, 457, 10221, 10135, 10233];
  Object.assign(TV.defaults, WITH, { seekTime: 400 });
  Main.last = Main.channel(9);
  for (let i = 0; i < 700; i++) {
    if (!Player.isOpen) Player.open(next(2) ? Main.episode(1 + next(5), { start: next(2) * 900000, subtitle: next(2) ? '=Finnish' : '' }) : Main.channel(5 + next(5)), Main.around);
    await press(keys[next(keys.length)], 1, next(4) ? next(400) : next(6000));
    const x = next(30);
    if (x === 0) TV.lose(); else if (x === 1) { TV.hide(true); await TV.pass(next(2000)); TV.hide(false); } else if (x === 2) TV.stall(!!next(2)); else if (x === 3) TV.subtitle(2000, 'A line'); else if (x === 4 && TV.state() === 'PLAYING' && TV.plan().duration) TV.place(3599000);
    ok(TV.open <= 1 && TV.most <= 1, 'connections');
  }
  same(TV.wrong, []);
  ok(!Main.records.some((r) => !(r[1] >= 0)), 'records');
  if (Player.isOpen) Player.close();
  await TV.pass(20000);
  same([TV.open, TV.saver], [0, 1]);
});

// How it looks: screenshots, to be looked at. Only with --shots.

const behind = (light) => { document.body.style.margin = '0'; const d = document.createElement('div'); d.className = 'behind'; d.style.cssText = 'visibility:visible!important;position:fixed;left:0;top:0;width:1920px;height:1080px;background:' + (light ? 'linear-gradient(#fff, #cfe4f5 55%, #e9e2c8)' : 'linear-gradient(#10131a, #2b2520)'); document.body.appendChild(d); };
const shots = [
  ['bar-live', false, async () => { Main.now = { title: 'The Evening News', facts: 'Channel 3  ·  20:30 – 21:00  ·  18 min left  ·  then 21:00  A Made-up Film', text: 'What happened today at home and abroad, with the weather for the whole week and a report from the harbour, where the first ice of the winter has arrived earlier than in any year since anybody began to write it down.', part: 0.4 }; await watch(Main.channel(3), WITH); }],
  ['buttons-film', true, async () => { await watch(Main.episode(2, { start: 1500000, subtitle: '=Finnish' }), WITH); TV.subtitle(9000, 'Three lines are rare,\n<i>but they do come,</i>\nand the bar has to leave them room.'); await press(K.DOWN); }],
  ['subtitle-one-light', true, async () => { await watch(Main.film({ subtitle: '=Finnish' }), WITH, 9000); TV.subtitle(9000, 'Tule tänne, ennen kuin on liian myöhäistä.'); await TV.pass(300); }],
  ['subtitle-three-dark', false, async () => { await watch(Main.film({ subtitle: '=Finnish' }), WITH, 9000); TV.subtitle(9000, '{\\an8}<i>A sign at the top</i>'); TV.subtitle(9000, '- Three lines, of which this one is rather long to see it break.\n- <i>Slanted</i> and not.\n- Yes.'); await TV.pass(300); }],
  ['paused', true, async () => { await watch(Main.film({ start: 1500000 }), WITH); await press(K.OK); }],
  ['menu', false, async () => { await watch(Main.film({ subtitle: '=Swedish' }), WITH); await press(10135); }],
  ['subtitles-menu', true, async () => { await watch(Main.film({ subtitle: '=Swedish' }), WITH); await press(K.CAPTION); }],
  ['card', false, async () => { await watch(Main.episode(1)); TV.place(3599000); await TV.pass(1200); }],
  ['error', false, async () => { TV.defaults.fail = 'PLAYER_ERROR_CONNECTION_FAILED'; await watch(Main.film(), null, 60000); }],
  ['details', false, async () => {
    await watch(Main.film({ start: 1500000, subtitle: '=Finnish' }), WITH, 9000);
    for (const t of ['<i>Ensimmäinen rivi</i>', 'Toinen rivi\nkahdella rivillä', 'x', 'y']) { TV.subtitle(1500, t, 0, [{ attr_type: 'color:white', start_pos: 0, stop_pos: 5 }]); await TV.pass(700); }
    TV.event('PLAYER_MSG_BITRATE_CHANGE', '4200000');
    TV.lose();
    TV.plans.push(WITH);
    await TV.pass(9000);
    TV.stall(true);
    TV.flow(true);
    await press(K.INFO);
  }]
];

const { modern, old } = require('./browsers');

(async () => {
  const browser = option('old') ? await old(option('old')) : await modern();
  console.log(browser.name);
  const read = (f) => fs.readFileSync(f, 'utf8');
  const style = '(function(){var s=document.createElement("style");s.textContent=' + JSON.stringify(read(path.join(app, 'player.css'))) + ';document.head.appendChild(s);})();0';
  const fresh = async () => {
    const page = await browser.page();
    await page.run(style);
    for (const f of [path.join(__dirname, 'avplay.js'), path.join(app, 'player.js')]) await page.run(read(f) + '\n;0');
    await page.run('(' + tools + ')();0');
    return page;
  };
  let wrong = 0;
  for (const [name, body] of tests.filter((t) => t[0].includes(wanted))) {
    const page = await fresh();
    try {
      await page.run('(' + body + ')().then(function () { return 0; })');
      const errors = await page.run('TV.errors.join("; ")');
      if (errors) throw new Error(errors);
      console.log('ok    ' + name);
    } catch (e) {
      wrong++;
      console.log('WRONG ' + name + '\n      ' + String(e.message).split('\n').slice(0, 6).join('\n      '));
    }
    await page.close();
  }
  if (option('shots')) {
    fs.mkdirSync(option('shots'), { recursive: true });
    for (const [name, light, body] of shots.filter((s) => s[0].includes(wanted))) {
      const page = await fresh();
      await page.run('(' + behind + ')(' + light + ');(' + body + ')().then(function () { return 0; })');
      await page.shot(path.join(option('shots'), name + '.png'));
      await page.close();
    }
  }
  await browser.end();
  console.log(wrong ? wrong + ' wrong' : 'All is well');
  process.exitCode = wrong ? 1 : 0;
})().catch((e) => { console.error(e); process.exit(1); });
