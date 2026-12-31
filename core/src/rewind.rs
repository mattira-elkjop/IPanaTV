//! Pausing a live channel and going back in it, for providers that keep nothing themselves. What comes
//! goes through this device: the newest is kept in memory, and all of it, for as long as the user
//! allows, in small files at a place of the user's choice. The player gets it from there, so there is
//! still one connection only. It is deleted when the channel is left.
use crate::accounts::escape;
use crate::media::minutes;
use crate::place::{self, Eye, Pen};
use crate::recorder::{self, AT_ONCE, Awake, Recorder, Source, Stop, Taker, disk, lock};
use crate::stream::{PACKET, Stream};
use crate::{now, secret, share};
use serde::{Deserialize, Serialize};
use std::collections::{HashSet, VecDeque};
use std::io::{ErrorKind, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, LazyLock, Mutex, atomic::{AtomicBool, Ordering}};
use std::time::{Duration, Instant};

/// So much of the newest stays in memory. Watching at the live moment reads nothing from the drive.
const RECENT: usize = 8_000_000;
/// A place that is so far behind is of no use.
const BEHIND: u64 = 40_000_000;
/// Small, so that what has been watched can be deleted bit by bit.
const PART: u64 = 32_000_000 / PACKET as u64 * PACKET as u64;
/// It is not offered for less, in milliseconds.
pub const FEWEST: i64 = 10 * 60_000;
/// How far back one can go, in minutes.
pub const MINUTES: [u32; 4] = [15, 30, 60, 120];
/// How long before the room runs out the user is warned, in milliseconds.
pub const WARNING: i64 = 60_000;

#[derive(Serialize, Deserialize, Clone, Copy, Default, PartialEq, Debug)]
pub enum Mode {
    #[default]
    Off,
    /// Written only from the pause on.
    Pause,
    /// Everything goes to the drive, all the time.
    Both,
}

pub const MODES: [(Mode, &str); 3] = [(Mode::Off, "Off"), (Mode::Pause, "Pause only"), (Mode::Both, "Pause and rewind")];

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Want {
    pub channel: String,
    pub url: String,
    pub folder: PathBuf,
    pub minutes: u32,
}

/// How it is doing. Times are in milliseconds since it was begun.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Now {
    /// The live moment.
    pub length: i64,
    /// The first moment that is still there.
    pub oldest: i64,
    /// How long it can be paused from now on.
    pub left: i64,
    /// What keeps more from coming, or nothing.
    pub problem: String,
    /// Why nothing can be kept any more, or nothing.
    pub lost: String,
}

/// So far behind it still counts as live, in milliseconds: every player is some seconds late.
const LIVE: i64 = 20_000;

impl Now {
    /// How far behind the live moment this is, in milliseconds, if that is worth telling.
    pub fn behind(&self, at: i64) -> Option<i64> {
        Some(self.length - at).filter(|b| *b >= LIVE)
    }

    /// What a paused channel tells.
    pub fn paused(&self) -> String {
        if !self.lost.is_empty() {
            return format!("Paused. Nothing more can be kept: {}", self.lost);
        }
        if self.left <= WARNING {
            return format!("Paused. It plays on in {} s, because no more can be kept", self.left / 1000);
        }
        let problem = if self.problem.is_empty() { String::new() } else { format!(". {}", self.problem) };
        format!("Paused, for up to another {}{problem}", minutes(self.left as f64 / 1000.0))
    }
}

/// "3 minutes behind live"
pub fn behind_text(ms: i64) -> String {
    if ms < 60_000 { format!("{} s behind live", ms / 1000) } else { format!("{} behind live", minutes(ms as f64 / 1000.0)) }
}

/// What a player is to open, and which moment that begins with.
#[derive(Clone, PartialEq, Debug)]
pub struct Place {
    pub url: String,
    pub from: i64,
}

struct Part {
    path: PathBuf,
    from: u64,
}

#[derive(Default)]
struct State {
    parts: VecDeque<Part>,
    /// The newest bytes, and where they begin.
    recent: VecDeque<u8>,
    recent_from: u64,
    written: u64,
    /// So much is in the files.
    stored: u64,
    length: i64,
    /// Where a player can begin: the byte and the moment.
    marks: VecDeque<(u64, i64)>,
    /// They are whole pictures. A radio channel has none.
    pictures: bool,
    /// What tells a player what the stream consists of.
    tables: Tables,
    /// The moment that is being watched.
    seen: i64,
    /// Bytes that may still be written.
    room: Option<i64>,
    rate: f64,
    problem: String,
    lost: String,
    /// A connection of the provider's is open.
    connected: bool,
    /// How many connections have ended before anything came.
    failed: u32,
    /// The files are gone too.
    over: bool,
}

struct Job {
    id: u64,
    /// When it was begun, for the names of its files.
    begun: i64,
    /// It does not wait for a player: the one before has let go of the connection.
    alone: bool,
    want: Want,
    part: u64,
    recorder: Recorder,
    stop: AtomicBool,
    /// A player has asked. Not before, because another one may still use the connection.
    go: AtomicBool,
    /// A recording of this channel is to have the connection.
    yields: AtomicBool,
    state: Mutex<State>,
    news: Condvar,
}

#[derive(Default)]
struct Inner {
    job: Mutex<Option<Arc<Job>>>,
    /// Those that have not let go of everything yet.
    ending: Mutex<Vec<Arc<Job>>>,
    /// Channels that come in a form that can't be kept.
    refused: Mutex<HashSet<String>>,
}

/// The one of this program.
#[derive(Clone, Default)]
pub struct Rewind(Arc<Inner>);

impl Rewind {
    pub fn the() -> Self {
        static ONE: LazyLock<Rewind> = LazyLock::new(Default::default);
        ONE.clone()
    }

    fn job(&self) -> Option<Arc<Job>> {
        lock(&self.0.job).clone()
    }

    fn its(&self, channel: &str) -> Option<Arc<Job>> {
        self.job().filter(|j| j.want.channel == channel)
    }

    pub fn holds(&self, channel: &str) -> bool {
        self.its(channel).is_some()
    }

    /// Whether this channel can't be kept, as was found out before.
    pub fn is_refused(&self, channel: &str) -> bool {
        lock(&self.0.refused).contains(channel)
    }

    /// Makes ready to keep a channel. The provider is asked when a player opens the address, or at once
    /// with `go`, when no player uses the connection any more. An error tells why it can't be done.
    pub fn begin(&self, want: Want, recorder: &Recorder, go: bool) -> Result<(), String> {
        self.begin_with(want, recorder, go, PART)
    }

    pub(crate) fn begin_with(&self, want: Want, recorder: &Recorder, go: bool, part: u64) -> Result<(), String> {
        if let Some(job) = self.its(&want.channel).filter(|j| j.want.folder == want.folder && j.want.minutes == want.minutes) {
            job.go.fetch_or(go, Ordering::Relaxed);
            job.news.notify_all();
            return Ok(());
        }
        // What the one before still has there will be free.
        self.end();
        self.check(&want, recorder)?;
        let rate = recorder.usual_rate(&want.channel);
        static NUMBER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let job = Arc::new(Job {
            id: NUMBER.fetch_add(1, Ordering::Relaxed), begun: now(), alone: go, want, part, recorder: recorder.clone(), stop: AtomicBool::new(false), go: AtomicBool::new(go), yields: AtomicBool::new(false),
            state: Mutex::new(State { rate: rate as f64, ..Default::default() }), news: Condvar::new(),
        });
        *lock(&self.0.job) = Some(job.clone());
        let all = self.clone();
        std::thread::spawn(move || {
            let awake = Awake::new();
            let keeper = { let job = job.clone(); std::thread::spawn(move || job.keep()) };
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| job.fetch(&all)));
            job.stop.store(true, Ordering::Relaxed);
            lock(&job.state).connected = false;
            job.news.notify_all();
            let _ = keeper.join();
            lock(&job.state).over = true;
            job.news.notify_all();
            lock(&all.0.ending).retain(|j| j.id != job.id);
            let mut now = lock(&all.0.job);
            if now.as_ref().is_some_and(|j| j.id == job.id) {
                *now = None;
            }
            drop(awake);
        });
        Ok(())
    }

    /// Whether a channel can be kept, as far as is known, or why not.
    pub fn check(&self, want: &Want, recorder: &Recorder) -> Result<(), String> {
        if self.is_refused(&want.channel) {
            return Err("This channel comes in a form that can't be paused".into());
        }
        // What is there of the one before will be free.
        let held = self.job().iter().chain(lock(&self.0.ending).iter()).filter(|j| j.want.folder == want.folder).map(|j| lock(&j.state).held()).sum();
        fits(&want.folder, recorder.usual_rate(&want.channel), held)
    }

    /// The channel was left. Everything is deleted.
    pub fn end(&self) {
        let job = lock(&self.0.job).take();
        if let Some(job) = job {
            // In this order, so that whoever comes next waits for it.
            lock(&self.0.ending).push(job.clone());
            job.stop.store(true, Ordering::Relaxed);
            job.news.notify_all();
            if lock(&job.state).over {
                lock(&self.0.ending).retain(|j| j.id != job.id);
            }
        }
    }

    /// Before the program ends: waits until the files are gone, but not for long.
    pub fn end_now(&self, most: Duration) {
        self.end();
        let end = Instant::now() + most;
        while !lock(&self.0.ending).is_empty() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// One that was ended still uses the provider's connection.
    pub(crate) fn is_connected(&self) -> bool {
        lock(&self.0.ending).iter().any(|j| lock(&j.state).connected)
    }

    /// What a player is to open for something else: the way there, once the connection is free.
    pub(crate) fn after(&self, url: &str, recorder: &Recorder) -> Option<String> {
        let ours = recorder.door("").is_some_and(|d| url.starts_with(&d));
        if ours && url.contains("/later/") {
            return None;
        }
        self.end();
        if !ours && self.is_connected() { recorder.door(&format!("after/{}", escape(url))) } else { None }
    }

    /// A recording of this channel begins: it gets the connection, and what is kept comes from there.
    pub(crate) fn make_way(&self, channel: &str) {
        let Some(job) = self.its(channel) else { return };
        job.yields.store(true, Ordering::Relaxed);
        job.news.notify_all();
        job.wait(Duration::from_secs(5), |s| !s.connected);
    }

    // --- playing ---

    /// The channel at the live moment.
    pub fn live(&self, channel: &str) -> Option<Place> {
        let job = self.its(channel)?;
        let s = lock(&job.state);
        let at = s.live();
        drop(s);
        job.place(at)
    }

    /// The same at another moment. `at` is where it is now: a jump ahead must not lead back.
    pub fn jump(&self, channel: &str, at: i64, to: i64) -> Option<Place> {
        let job = self.its(channel)?;
        let s = lock(&job.state);
        let live = s.live();
        let place = if to >= live.1 {
            live
        } else {
            let first = s.marks.partition_point(|m| m.0 < s.oldest_byte());
            let n = s.marks.partition_point(|m| m.1 <= to).saturating_sub(1).max(first);
            let next = to > at && s.marks.get(n).is_some_and(|m| m.1 <= at + 1000);
            s.marks.get(n + next as usize).or(s.marks.get(n)).copied().unwrap_or(live)
        };
        drop(s);
        job.place(place)
    }

    /// The moment that an address begins with, if it is one of these.
    pub fn begins(&self, url: &str) -> Option<i64> {
        let (id, byte) = read_address(url.split_once("/later/")?.1)?;
        let job = self.job().filter(|j| j.id == id)?;
        let s = lock(&job.state);
        Some(s.moment(byte))
    }

    /// How a channel is doing while this moment of it is watched.
    pub fn now(&self, channel: &str, seen: i64) -> Option<Now> {
        let job = self.its(channel)?;
        let mut s = lock(&job.state);
        s.seen = seen;
        let limit = job.want.minutes as i64 * 60_000;
        let by_time = limit - (s.length - seen);
        // What was watched is deleted when the room is needed.
        let watched = s.byte_of(seen).saturating_sub(s.oldest_byte()) as i64;
        let by_room = s.room.map_or(i64::MAX, |r| ((r + watched) as f64 / s.rate.max(1.0) * 1000.0) as i64);
        Some(Now { length: s.length, oldest: s.moment(s.oldest_byte()), left: if s.lost.is_empty() { by_time.min(by_room).max(0) } else { 0 }, problem: s.problem.clone(), lost: s.lost.clone() })
    }

    /// Sends a player what it wants, and goes on at the live moment.
    pub(crate) fn serve(&self, mut guest: TcpStream, what: &str, head: bool) -> std::io::Result<()> {
        let Some((job, mut at)) = read_address(what).and_then(|(id, byte)| Some((self.job().filter(|j| j.id == id)?, byte))) else {
            return guest.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        };
        guest.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: video/mp2t\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n")?;
        if head {
            return Ok(());
        }
        // One that is paused reads nothing for as long.
        guest.set_write_timeout(Some(Duration::from_secs(5 * 3600)))?;
        let failed = lock(&job.state).failed;
        job.go.store(true, Ordering::Relaxed);
        job.news.notify_all();
        let (mut open, mut begun): (Option<(PathBuf, Eye)>, bool) = (None, false);
        loop {
            // With nothing at all the player shall know that the connection has ended, and try again.
            job.wait(Duration::from_secs(1), |s| s.written > at || s.written == 0 && s.failed != failed);
            if job.stop.load(Ordering::Relaxed) {
                return Ok(());
            }
            let from = {
                let s = lock(&job.state);
                if s.written == 0 && s.failed != failed {
                    return Ok(());
                }
                if s.written <= at {
                    continue;
                }
                if !begun {
                    begun = true;
                    guest.write_all(&s.tables.packets())?;
                }
                if at < s.oldest_byte() {
                    at = s.marks.get(s.marks.partition_point(|m| m.0 < s.oldest_byte())).map_or(s.oldest_byte(), |m| m.0);
                }
                let most = ((s.written - at) as usize).min(64 * 1024);
                if at >= s.recent_from {
                    let n = (at - s.recent_from) as usize;
                    Ok(s.recent.range(n..n + most).copied().collect::<Vec<u8>>())
                } else {
                    let n = s.parts.partition_point(|p| p.from <= at) - 1;
                    let end = s.parts.get(n + 1).map_or(s.stored, |p| p.from);
                    Err((s.parts[n].path.clone(), at - s.parts[n].from, most.min((end - at) as usize)))
                }
            };
            let bytes = match from {
                Ok(b) => b,
                Err((path, at, most)) => {
                    let stale = match &open { Some((p, Eye::Share(f))) => *p != path || f.size() < at + most as u64, Some((p, _)) => *p != path, None => true };
                    if stale {
                        open = Eye::open(&path).ok().map(|e| (path, e));
                    }
                    let got = open.as_mut().and_then(|o| o.1.read_at(at, most).ok()).unwrap_or_default();
                    if got.is_empty() {
                        // It was deleted just now, or the place is away.
                        open = None;
                        std::thread::sleep(Duration::from_millis(200));
                    }
                    got
                }
            };
            at += bytes.len() as u64;
            guest.write_all(&bytes)?;
        }
    }
}

/// "12/3400.ts": which one, and from which byte.
fn read_address(what: &str) -> Option<(u64, u64)> {
    let (id, byte) = what.strip_suffix(".ts")?.split_once('/')?;
    Some((id.parse().ok()?, byte.parse().ok()?))
}

impl State {
    fn oldest_byte(&self) -> u64 {
        self.parts.front().map_or(self.recent_from, |p| p.from.min(self.recent_from))
    }
    fn held(&self) -> u64 {
        self.parts.front().map_or(0, |p| self.stored - p.from)
    }
    fn moment(&self, byte: u64) -> i64 {
        self.marks.partition_point(|m| m.0 <= byte).checked_sub(1).map_or_else(|| if byte == 0 { 0 } else { self.marks.front().map_or(0, |m| m.1) }, |n| self.marks[n].1)
    }
    fn byte_of(&self, moment: i64) -> u64 {
        self.marks.partition_point(|m| m.1 <= moment).checked_sub(1).map_or(0, |n| self.marks[n].0)
    }
    /// Where to begin so that it plays at once: not too near, and with something to read at first.
    fn live(&self) -> (u64, i64) {
        let enough = |m: &&(u64, i64)| self.length - m.1 >= 2500 && (self.written - m.0 >= AT_ONCE || self.length - m.1 >= 8000);
        let first = self.oldest_byte();
        self.marks.iter().rev().take_while(|m| m.0 >= first).find(enough).or(self.marks.iter().find(|m| m.0 >= first)).copied().unwrap_or((first, self.moment(first)))
    }
}

impl Job {
    fn place(&self, (byte, from): (u64, i64)) -> Option<Place> {
        Some(Place { url: self.recorder.door(&format!("later/{}/{byte}.ts", self.id))?, from })
    }

    /// Until that is so, or it is ended, or for so long.
    fn wait(&self, most: Duration, done: impl Fn(&State) -> bool) {
        let end = Instant::now() + most;
        let mut s = lock(&self.state);
        while !done(&s) && !self.stop.load(Ordering::Relaxed) {
            let Some(left) = end.checked_duration_since(Instant::now()) else { return };
            // What is no part of the state is looked at now and then.
            s = self.news.wait_timeout(s, left.min(Duration::from_millis(200))).unwrap_or_else(|e| e.into_inner()).0;
        }
    }

    fn over(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    /// Follows the channel, over as many connections as that takes.
    fn fetch(&self, all: &Rewind) {
        let channel = &self.want.channel;
        let mut line = Line { job: self, stream: Stream::default(), mark: (Instant::now(), 0), measured: false };
        let (mut source, mut failures) = (Source::default(), 0u32);
        while !self.over() {
            if !self.go.load(Ordering::Relaxed) || all.is_connected() {
                self.wait(Duration::from_millis(50), |_| false);
                continue;
            }
            // While it is being recorded it comes from there. A recording that ends or begins has the
            // connection for another moment.
            let recorded = self.recorder.live_address(channel);
            if recorded.is_none() && self.recorder.has_connection(channel) || recorded.is_some() && self.recorder.is_empty_yet() {
                self.wait(Duration::from_millis(50), |_| false);
                continue;
            }
            self.yields.store(false, Ordering::Relaxed);
            lock(&self.state).connected = true;
            let before = lock(&self.state).written;
            let why = source.follow(recorded.as_deref().unwrap_or(&self.want.url), &mut line);
            let mut s = lock(&self.state);
            s.connected = false;
            let any = s.written > before;
            let (why, never) = match why {
                Stop::Done => (String::new(), false),
                Stop::Lost(why) => (why, false),
                Stop::Never(why) => (why, true),
            };
            if !why.is_empty() {
                if s.written == 0 {
                    // The player asks again, if it wants to.
                    s.failed += 1;
                    self.go.store(self.alone, Ordering::Relaxed);
                    if never {
                        lock(&all.0.refused).insert(channel.clone());
                        drop(s);
                        self.news.notify_all();
                        return;
                    }
                }
                s.problem = format!("{}{}", why[..1].to_uppercase(), &why[1..]);
            }
            let goes_on = s.written > 0 || self.alone;
            drop(s);
            self.news.notify_all();
            failures = if any || why.is_empty() { 0 } else { failures + 1 };
            line.stream.reconnected();
            if goes_on && !why.is_empty() {
                let wait = Duration::from_millis(if failures == 0 { 300 } else { (1000 << failures.min(4)).min(10_000) });
                let end = Instant::now() + wait;
                while Instant::now() < end && !self.over() && !self.yields.load(Ordering::Relaxed) {
                    self.wait(Duration::from_millis(100), |_| false);
                }
            }
        }
    }

    /// Brings what comes to its place, and deletes there what is not needed any more.
    fn keep(&self) {
        let folder = &self.want.folder;
        let floor = |space: (u64, u64)| space.0 as i64 - left_free(space.1) as i64;
        let (mut pen, mut looked): (Option<(Pen, u64)>, Option<Instant>) = (None, None);
        let (mut number, mut made) = (0u32, false);
        while !self.over() {
            self.wait(Duration::from_secs(1), |s| s.written > s.stored);
            let chunk: Vec<u8> = {
                let s = lock(&self.state);
                let from = (s.stored - s.recent_from) as usize;
                let to = s.recent.len().min(from + 5000 * PACKET);
                s.recent.range(from..to).copied().collect()
            };
            if looked.is_none_or(|t| t.elapsed() > Duration::from_secs(5)) {
                looked = Some(Instant::now());
                let room = space(folder).map(floor);
                let mut s = lock(&self.state);
                s.room = room.or(s.room);
            }
            if chunk.is_empty() {
                continue;
            }
            let done = (|| {
                if !made {
                    place::make_folder(folder)?;
                    made = true;
                }
                if pen.as_ref().is_none_or(|p| p.1 >= self.part) {
                    if let Some((old, _)) = pen.take() {
                        old.finish()?;
                    }
                    number += 1;
                    let path = folder.join(format!("{}-{number}.ts", self.begun));
                    let _ = place::remove(&path);
                    pen = Some((Pen::create(&path)?, 0));
                    let mut s = lock(&self.state);
                    let from = s.stored;
                    s.parts.push_back(Part { path, from });
                }
                let (to, size) = pen.as_mut().unwrap();
                to.write(&chunk)?;
                to.sent()?;
                *size += chunk.len() as u64;
                std::io::Result::Ok(())
            })();
            let mut s = lock(&self.state);
            match done {
                Ok(()) => {
                    s.stored += chunk.len() as u64;
                    s.room = s.room.map(|r| r - chunk.len() as i64);
                    let much = s.recent.len().saturating_sub(RECENT).min((s.stored - s.recent_from) as usize);
                    s.recent.drain(..much);
                    s.recent_from += much as u64;
                }
                Err(e) => {
                    // Another file at the next try. An empty one before it is never read.
                    pen = None;
                    if s.written - s.stored > BEHIND || !matches!(e.kind(), ErrorKind::TimedOut | ErrorKind::HostUnreachable | ErrorKind::ConnectionAborted | ErrorKind::ConnectionReset | ErrorKind::NotFound | ErrorKind::NotConnected | ErrorKind::BrokenPipe) {
                        s.lost = disk(&e);
                    }
                    let from = s.stored;
                    if s.parts.back().is_some_and(|p| p.from == from) {
                        let path = s.parts.pop_back().unwrap().path;
                        drop(s);
                        let _ = place::remove(&path);
                    } else {
                        drop(s);
                    }
                    self.wait(Duration::from_secs(1), |_| false);
                    s = lock(&self.state);
                }
            }
            if !s.lost.is_empty() {
                // From here on it is only what is in memory, which is enough to go on watching.
                let old: Vec<Part> = s.parts.drain(..).collect();
                drop(s);
                self.news.notify_all();
                drop(pen.take());
                old.iter().for_each(|p| drop(place::remove(&p.path)));
                return self.only_memory();
            }
            let old = s.surplus(self.want.minutes as i64 * 60_000);
            drop(s);
            self.news.notify_all();
            for p in old {
                let _ = place::remove(&p.path);
            }
        }
        drop(pen);
        let old: Vec<Part> = lock(&self.state).parts.drain(..).collect();
        old.iter().for_each(|p| drop(place::remove(&p.path)));
        if !place::far(folder) {
            // Only if it is empty.
            let _ = std::fs::remove_dir(folder);
        }
    }

    fn only_memory(&self) {
        while !self.over() {
            self.wait(Duration::from_secs(1), |s| s.recent.len() > RECENT + RECENT / 4);
            let mut s = lock(&self.state);
            let much = s.recent.len().saturating_sub(RECENT) / PACKET * PACKET;
            s.recent.drain(..much);
            s.recent_from += much as u64;
            s.stored = s.written;
            s.forget_marks();
        }
    }
}

impl State {
    fn forget_marks(&mut self) {
        let first = self.oldest_byte();
        while self.marks.get(1).is_some_and(|m| m.0 <= first) {
            self.marks.pop_front();
        }
    }

    /// Takes out the files that are to be deleted: too old or in the way, and watched. The oldest first.
    fn surplus(&mut self, limit: i64) -> Vec<Part> {
        let mut out = vec![];
        while let Some(next) = self.parts.get(1).map(|p| p.from) {
            let (end, long) = (self.moment(next), next - self.parts[0].from);
            let room = self.room.unwrap_or(i64::MAX);
            let watched = end + 5000 <= self.seen;
            // The player goes on by itself before that. This is for when it does not, or when something
            // else fills the drive.
            let forced = self.length - end > limit + 10 * 60_000 || room < -200_000_000;
            if !(watched && (self.length - end > limit || room < 0) || forced) {
                break;
            }
            self.room = self.room.map(|r| r + long as i64);
            out.extend(self.parts.pop_front());
        }
        if !out.is_empty() {
            self.forget_marks();
        }
        out
    }
}

struct Line<'a> {
    job: &'a Job,
    stream: Stream,
    mark: (Instant, u64),
    measured: bool,
}

impl Taker for Line<'_> {
    fn over(&self) -> bool {
        self.job.over() || self.job.yields.load(Ordering::Relaxed)
    }

    fn take(&mut self, bytes: &[u8]) -> Result<(), Stop> {
        let mut out = vec![];
        let begins = self.stream.take(bytes, &mut out);
        let mut s = lock(&self.job.state);
        if s.written == 0 && self.stream.junk > 2_000_000 {
            return Err(Stop::Never("this channel comes in a form that can't be kept".into()));
        }
        if out.is_empty() {
            return Ok(());
        }
        let before = s.written;
        s.tables.look(&out);
        s.recent.extend(&out);
        s.written += out.len() as u64;
        s.length = self.stream.length();
        s.problem.clear();
        let length = s.length;
        if !begins.is_empty() && !s.pictures {
            s.pictures = true;
            s.marks.clear();
        }
        s.marks.extend(begins.iter().map(|b| (before + *b as u64, length)));
        if !s.pictures && s.marks.back().is_none_or(|m| length - m.1 >= 1000) {
            s.marks.push_back((before, length));
        }
        // At first the provider sends some seconds at once, which would look like a heavy picture.
        let spent = self.mark.0.elapsed().as_secs_f64();
        if spent > 10.0 {
            let new = (s.written - self.mark.1) as f64 / spent;
            if self.measured {
                s.rate = s.rate * 0.8 + new * 0.2;
            }
            self.measured = true;
            self.mark = (Instant::now(), s.written);
        }
        drop(s);
        self.job.news.notify_all();
        Ok(())
    }
}

/// The newest packets that tell what the stream consists of. A player that begins with a picture would
/// not know what it is, and wait for the next one.
#[derive(Default)]
struct Tables {
    first: Option<Vec<u8>>,
    second: Option<(u16, Vec<u8>)>,
}

impl Tables {
    fn look(&mut self, bytes: &[u8]) {
        for p in bytes.chunks_exact(PACKET).filter(|p| p[1] & 0x40 != 0 && p[3] & 0x30 == 0x10) {
            let pid = (p[1] as u16 & 0x1f) << 8 | p[2] as u16;
            if pid == 0 {
                // The programme that comes first and is none that only tells about the network.
                let at = 5 + p[4] as usize + 8;
                let long = p.get(at - 6).map_or(0, |b| *b as usize);
                let of = p.get(at..(at + long.saturating_sub(9)).min(PACKET)).unwrap_or(&[]).chunks_exact(4).find(|c| c[0] != 0 || c[1] != 0);
                let Some(c) = of else { continue };
                let its = (c[2] as u16 & 0x1f) << 8 | c[3] as u16;
                self.first = Some(p.to_vec());
                if self.second.as_ref().is_none_or(|s| s.0 != its) {
                    self.second = Some((its, vec![]));
                }
            } else if let Some(s) = self.second.as_mut().filter(|s| s.0 == pid) {
                s.1 = p.to_vec();
            }
        }
    }
    fn packets(&self) -> Vec<u8> {
        match (&self.first, &self.second) {
            (Some(a), Some((_, b))) if !b.is_empty() => [&a[..], b].concat(),
            _ => vec![],
        }
    }
}

// --- the place ---

/// For the tests: what a drive has free, and its size.
#[cfg(test)]
pub(crate) static DRIVE: Mutex<Option<(u64, u64)>> = Mutex::new(None);

fn space(folder: &Path) -> Option<(u64, u64)> {
    #[cfg(test)]
    if let Some(s) = *lock(&DRIVE) {
        return Some(s);
    }
    recorder::space(folder)
}

/// Always left free on a drive of this size: a gigabyte or a tenth of it.
pub fn left_free(total: u64) -> u64 {
    (total / 10).max(1_000_000_000)
}

/// How many milliseconds of a channel with so many bytes per second have room there, if that is known.
fn room_for(folder: &Path, rate: u64, held: u64) -> Option<i64> {
    // A place in the network is not waited for. What it has is found out when it is used.
    let (free, total) = if place::far(folder) { (recorder::free(folder)?, 0) } else { space(folder)? };
    Some(((free + held).saturating_sub(left_free(total)) as f64 / rate.max(1) as f64 * 1000.0) as i64)
}

fn fits(folder: &Path, rate: u64, held: u64) -> Result<(), String> {
    match room_for(folder, rate, held) {
        None if !place::far(folder) => Err("The place for paused television can't be reached. Is the drive connected?".into()),
        Some(ms) if ms < FEWEST => Err(format!("There is too little room to pause: {} stay free, and what is left is enough for less than 10 minutes", recorder::size(left_free(if place::far(folder) { 0 } else { space(folder).map_or(0, |s| s.1) })))),
        _ => Ok(()),
    }
}

/// What to tell about a place in the settings.
pub fn about(folder: &Path, minutes: u32) -> String {
    const HD: u64 = 750_000;
    let need = recorder::size(HD * minutes as u64 * 60);
    match room_for(folder, HD, 0) {
        None if place::far(folder) => format!("{minutes} minutes in HD take about {need}"),
        None => "This place can't be reached now".into(),
        Some(ms) if ms < FEWEST => "There is too little room here, so it is not offered".into(),
        Some(ms) if ms < minutes as i64 * 60_000 => format!("There is room for about {} minutes in HD", ms / 60_000),
        Some(_) => format!("There is room. {minutes} minutes in HD take about {need}"),
    }
}

/// The folder of this device at a place. Others may use the same one in the network.
pub fn folder(place: &Path, device: &str) -> PathBuf {
    place.join(format!(".ipanatv-pause-{device}"))
}

/// A name for this device that says nothing about it.
pub fn device() -> String {
    secret::word()[..8].into()
}

/// Deletes what a crash or a power cut has left there. In the background.
pub fn clean(folder: PathBuf) {
    let before = now();
    std::thread::spawn(move || {
        if place::far(&folder) {
            for name in share::files(&folder).unwrap_or_default().iter().filter(|n| is_old(n, before)) {
                let _ = place::remove(&folder.join(name));
            }
            return;
        }
        for f in std::fs::read_dir(&folder).into_iter().flatten().flatten().filter(|f| is_old(&f.file_name().to_string_lossy(), before)) {
            let _ = std::fs::remove_file(f.path());
        }
        // Only if nothing is in it.
        let _ = std::fs::remove_dir(&folder);
    });
}

/// "1700000000-12.ts", from before this moment. What has been made meanwhile stays.
fn is_old(name: &str, before: i64) -> bool {
    name.strip_suffix(".ts").and_then(|n| n.split_once('-')).is_some_and(|(at, n)| at.parse().is_ok_and(|at: i64| at < before) && n.parse::<u32>().is_ok())
}
