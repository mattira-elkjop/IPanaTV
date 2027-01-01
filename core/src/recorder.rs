//! Recording a channel into a folder or onto a USB drive, and playing what was recorded, also while it
//! is still being written. The stream goes to the disk as it comes, so it costs the device hardly any
//! work. Many providers allow one connection only, so whoever watches the channel meanwhile gets it
//! from the recording: through an address on this device that no other device can reach.
use crate::accounts::{escape, unescape};
use crate::rewind::Rewind;
use crate::{data, media::minutes, net, now, place::{self, Far, View}, portal, secret, share, store, stream::{self, Stream, PACKET}};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet, VecDeque};
use std::fs::{File, OpenOptions};
use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, atomic::{AtomicBool, Ordering}};
use std::time::{Duration, Instant};

/// So much is sent at once to a player that comes to the running recording.
pub(crate) const AT_ONCE: u64 = 200_000;
/// So much room is always left free.
pub const LEAVE: u64 = 500_000_000;
/// Just below what the usual format of USB drives (FAT32) allows for a file.
const PART: u64 = (4_000_000_000 / PACKET as u64) * PACKET as u64;
/// How long it goes on trying without a stream, if no end was chosen.
const PATIENCE: Duration = Duration::from_secs(1800);
/// The same before anything has come at all.
const FIRST: Duration = Duration::from_secs(75);
/// A provider that sends nothing for so long has lost the connection.
pub(crate) const SILENCE: Duration = Duration::from_secs(20);

#[derive(Serialize, Deserialize, Clone, Default, PartialEq, Debug)]
pub enum How {
    /// Also after the app or the device has died: see `mend`.
    #[default]
    Running,
    Whole,
    /// It ended too soon, and why.
    Broken(String),
}

#[derive(Serialize, Deserialize, Clone, Default, PartialEq, Debug)]
#[serde(default)]
pub struct Recording {
    /// Its key in the watch history: "account/rec/number".
    pub key: String,
    /// The key of the channel, and its name.
    pub channel: String,
    pub name: String,
    pub title: String,
    pub start: i64,
    /// 0 without a chosen end.
    pub until: i64,
    pub folder: PathBuf,
    /// Names in the folder. The last one can be a whole path: what never got to a folder in the network.
    pub parts: Vec<String>,
    /// Where each part begins, if they do not simply follow each other.
    pub starts: Vec<u64>,
    /// In milliseconds and bytes.
    pub length: i64,
    pub size: u64,
    pub how: How,
    /// Made by another device of the user's, and found by its files. Its channel is known once the sync has told it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub found: bool,
}

impl Recording {
    fn files(&self) -> impl Iterator<Item = PathBuf> {
        self.parts.iter().map(|p| self.folder.join(p))
    }
    /// Its files can be reached: the drive may have been taken out. For a folder in the network this is
    /// what is known by now, because asking takes a while.
    pub fn there(&self) -> bool {
        !self.parts.is_empty() && self.files().all(|f| place::there(&f))
    }
    fn view(&self) -> View {
        View::of(self.files().collect(), &self.starts)
    }
    /// The one file that it is, for a player that reads it by itself.
    pub fn one_file(&self) -> Option<PathBuf> {
        Some(self.files().next()?).filter(|_| self.parts.len() == 1 && !place::far(&self.folder))
    }
}

/// What to record.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Order {
    pub account: String,
    pub channel: String,
    pub name: String,
    /// The programme, or nothing.
    pub title: String,
    pub url: String,
    /// 0 to go on until it is stopped.
    pub until: i64,
    pub folder: PathBuf,
    /// A folder on the device, for what a folder in the network can't take now.
    pub spare: PathBuf,
    /// Nobody may be there to try again, so it tries until the end, also if nothing comes at first.
    pub patient: bool,
}

/// What became of a recording.
#[derive(Clone, PartialEq, Debug)]
pub enum Fate {
    Running,
    /// To its end, or until the user stopped it.
    Whole,
    Broken(String),
    /// Nothing ever came, and why.
    Nothing(String),
    /// It was deleted, or stopped before anything came.
    Gone,
}

/// How the running one is doing.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Status {
    pub length: i64,
    pub size: u64,
    /// Bytes per second.
    pub rate: f64,
    /// What keeps it from going on, or nothing.
    pub problem: String,
    /// When the place will be full, if that comes before the end.
    pub full: i64,
    over: bool,
    /// The provider's connection is closed.
    closed: bool,
}

struct Job {
    key: String,
    channel: String,
    account: String,
    stop: AtomicBool,
    /// The end by the clock, and by one that nobody can set.
    until: Mutex<(i64, Option<Instant>)>,
    status: Mutex<Status>,
    /// Places where a player can begin: bytes from the start, and milliseconds.
    begins: Mutex<VecDeque<(u64, i64)>>,
    news: Condvar,
}

#[derive(Default)]
struct Inner {
    list: Mutex<Vec<Recording>>,
    job: Mutex<Option<Arc<Job>>>,
    door: Mutex<Option<(u16, String)>>,
    /// The running one, if it goes to a folder in the network.
    far: Mutex<Option<(String, Arc<Far>)>>,
    /// What to tell the user.
    told: Mutex<Vec<String>>,
    /// The user wants to watch something else at the same time.
    both: AtomicBool,
    /// Something in the list has changed.
    changed: AtomicBool,
    /// Files that were deleted here, which must not be found again meanwhile.
    deleted: Mutex<HashSet<PathBuf>>,
    /// Folders are being looked through, or when that was done last.
    looking: AtomicBool,
    looked: Mutex<Option<(Vec<PathBuf>, Instant)>>,
    /// The latest that nothing came of, and why.
    nothing: Mutex<Option<(String, String)>>,
}

/// All recordings, and the one that is running. Copies share everything.
#[derive(Clone, Default)]
pub struct Recorder(Arc<Inner>);

pub(crate) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Why it goes no further.
pub(crate) enum Stop {
    /// As the user wanted.
    Done,
    /// It is worth another try.
    Lost(String),
    Never(String),
}

/// What the name of a file tells that `start_with` has made: the title, when it began, and which part it is.
fn read_name(file: &str) -> Option<(String, i64, usize)> {
    let name = file.strip_suffix(".ts")?;
    // " (2)" was added where there was such a file already.
    let plain = |s: &str| s.strip_suffix(')').and_then(|t| t.rsplit_once(" (")).filter(|(_, n)| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())).map_or(s.to_string(), |(t, _)| t.to_string());
    let name = plain(name);
    let (base, part) = name.rsplit_once(" part ").and_then(|(b, n)| Some((plain(b), n.parse().ok()?))).unwrap_or((name.clone(), 1));
    let at = base.len().checked_sub(16).filter(|n| base.is_char_boundary(*n))?;
    let start = chrono::NaiveDateTime::parse_from_str(&base[at..], "%Y-%m-%d %H.%M").ok()?;
    let start = start.and_local_timezone(chrono::Local).earliest()?.timestamp();
    Some((base[..at].trim().to_string(), start, part)).filter(|n| !n.0.is_empty())
}

/// The minute in which a recording began, from its key. Every device can tell this much, also from the files alone.
pub(crate) fn minute(key: &str) -> Option<i64> {
    let mut parts = key.split('/').skip(1);
    let number: i64 = parts.next().filter(|p| *p == "rec").and(parts.next())?.parse().ok()?;
    Some(number / 60 * 60)
}

/// Marks the key of a recording: "account/rec/number".
pub fn is_key(key: &str) -> bool {
    key.split('/').nth(1) == Some("rec")
}

impl Recorder {
    /// The one of this program. It goes on when the screens of the app are made anew.
    pub fn the() -> Self {
        static ONE: std::sync::OnceLock<Recorder> = std::sync::OnceLock::new();
        ONE.get_or_init(Self::open).clone()
    }

    /// With all that is saved. What was cut off by a crash or a power cut is made playable.
    pub fn open() -> Self {
        let mut list = store::load_recordings();
        let mut any = false;
        // Also those whose drive was not there the last time.
        let mut away = vec![];
        for r in list.iter_mut().filter(|r| r.how == How::Running || r.size == 0 && (place::far(&r.folder) || r.there())) {
            any = true;
            // The network may take a while, or not be there yet.
            if place::far(&r.folder) { away.push(r.key.clone()) } else { mend(r) }
            if r.how == How::Running {
                r.how = How::Broken("the app or the device was closed".into());
            }
        }
        let before = list.len();
        list.retain(|r| {
            let nothing = r.size == 0 && if place::far(&r.folder) { r.parts.is_empty() } else { r.folder.exists() };
            if nothing {
                r.files().for_each(|f| drop(std::fs::remove_file(f)));
            }
            !nothing
        });
        if any || list.len() != before {
            store::save_recordings(&list);
        }
        let all = Self(Arc::new(Inner { list: Mutex::new(list), ..Default::default() }));
        if !away.is_empty() {
            let one = all.clone();
            std::thread::spawn(move || one.mend_far(&away));
        }
        all
    }

    /// The same as `mend` for those in the network. One that can't be reached now is left for the next time.
    fn mend_far(&self, keys: &[String]) {
        for mut r in keys.iter().filter_map(|k| self.get(k)) {
            if !r.files().all(|f| (0..3).any(|n| {
                std::thread::sleep(Duration::from_secs(n * 5));
                place::size(&f).is_ok()
            })) {
                continue;
            }
            mend(&mut r);
            if r.size > 0 {
                self.change(&r.key, |old| (old.size, old.length) = (r.size, r.length));
            } else {
                r.files().for_each(|f| drop(place::remove(&f)));
                lock(&self.0.list).retain(|o| o.key != r.key);
                self.save();
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn add(&self, r: Recording) {
        lock(&self.0.list).push(r);
    }

    pub fn list(&self) -> Vec<Recording> {
        lock(&self.0.list).clone()
    }

    pub fn count(&self) -> usize {
        lock(&self.0.list).len()
    }

    pub fn get(&self, key: &str) -> Option<Recording> {
        lock(&self.0.list).iter().find(|r| r.key == key).cloned()
    }

    fn job(&self) -> Option<Arc<Job>> {
        lock(&self.0.job).clone().filter(|j| !lock(&j.status).over)
    }

    /// The recording that is running, and how it is doing.
    pub fn running(&self) -> Option<(Recording, Status)> {
        let job = self.job()?;
        let mut status = lock(&job.status).clone();
        if let Some(why) = self.far(&job.key).and_then(|f| f.problem()).filter(|_| status.problem.is_empty()) {
            status.problem = format!("{}{}. Saving on this device for now", why[..1].to_uppercase(), &why[1..]);
        }
        Some((self.get(&job.key)?, status))
    }

    /// Whether a recording of this channel uses the provider's connection.
    pub(crate) fn has_connection(&self, channel: &str) -> bool {
        self.job().is_some_and(|j| j.channel == channel && !lock(&j.status).closed)
    }

    /// The running one has got nothing yet.
    pub(crate) fn is_empty_yet(&self) -> bool {
        self.job().is_some_and(|j| lock(&j.status).size == 0)
    }

    fn far(&self, key: &str) -> Option<Arc<Far>> {
        lock(&self.0.far).as_ref().filter(|f| f.0 == key).map(|f| f.1.clone())
    }

    /// All bytes of one, also of what has not reached its place yet.
    fn view(&self, key: &str) -> Option<View> {
        self.far(key).map(|f| f.view()).or_else(|| Some(self.get(key)?.view()))
    }

    /// Whether this channel is being recorded.
    pub fn records(&self, channel: &str) -> bool {
        self.job().is_some_and(|j| j.channel == channel)
    }

    pub fn is_running(&self, key: &str) -> bool {
        self.job().is_some_and(|j| j.key == key)
    }

    pub fn fate(&self, key: &str) -> Fate {
        // In this order, because the list is written before it is over.
        if self.is_running(key) {
            return Fate::Running;
        }
        match self.get(key).map(|r| r.how) {
            Some(How::Whole) => Fate::Whole,
            Some(How::Broken(why)) => Fate::Broken(why),
            Some(How::Running) => Fate::Broken("the app was closed".into()),
            None => lock(&self.0.nothing).clone().filter(|n| n.0 == key).map_or(Fate::Gone, |n| Fate::Nothing(n.1)),
        }
    }

    /// Bytes per second that this channel had before, or any other, or what is usual.
    pub fn usual_rate(&self, channel: &str) -> u64 {
        const USUAL: u64 = 750_000;
        let list = lock(&self.0.list);
        let long = |r: &&Recording| r.length > 60_000 && r.size > 0;
        let of = |r: &Recording| (r.size as f64 / (r.length as f64 / 1000.0)) as u64;
        list.iter().rev().filter(long).find(|r| r.channel == channel).map(of).or_else(|| list.iter().filter(long).map(of).max()).unwrap_or(USUAL)
    }

    /// Whether another stream of this playlist would take the connection away, as far as is known.
    pub fn needs_connection(&self, account: &str) -> bool {
        self.job().is_some_and(|j| j.account == account) && !self.0.both.load(Ordering::Relaxed)
    }

    /// The user wants to try two streams at once, as long as this recording runs.
    pub fn allow_both(&self) {
        self.0.both.store(true, Ordering::Relaxed);
    }

    /// Looks in these folders for what the user's other devices have recorded there, in the background. What they
    /// have deleted goes from the list. `soon`: the user is looking at the list. A sleeping drive is not woken for
    /// nothing otherwise.
    pub fn look_in(&self, folders: Vec<PathBuf>, account: &str, soon: bool) {
        let good = Duration::from_secs(if soon { 20 } else { 3600 });
        if folders.is_empty() || account.is_empty() || self.job().is_some() || lock(&self.0.looked).as_ref().is_some_and(|(f, t)| *f == folders && t.elapsed() < good) || self.0.looking.swap(true, Ordering::Relaxed) {
            return;
        }
        *lock(&self.0.looked) = Some((folders.clone(), Instant::now()));
        let (all, account) = (self.clone(), account.to_string());
        crate::aside::aside(move || {
            folders.iter().for_each(|f| all.look_at(f, &account));
            all.0.looking.store(false, Ordering::Relaxed);
        });
    }

    pub(crate) fn look_at(&self, folder: &Path, account: &str) {
        // One that is away says nothing about what is in it.
        let Ok(names) = place::files(folder) else { return };
        let mut groups: BTreeMap<(i64, String), Vec<(usize, String)>> = BTreeMap::new();
        for name in names {
            if let Some((title, start, part)) = read_name(&name) {
                groups.entry((start, title)).or_default().push((part, name));
            }
        }
        let mut any = false;
        for ((start, title), mut files) in groups.clone() {
            files.sort();
            // Without one in the middle, only what is before it can be played.
            let parts: Vec<String> = files.into_iter().enumerate().take_while(|(n, f)| f.0 == n + 1).map(|(_, f)| f.1).collect();
            if parts.is_empty() || parts.iter().any(|p| lock(&self.0.deleted).contains(&folder.join(p))) {
                continue;
            }
            let known = self.list().into_iter().find(|r| r.folder == folder && (r.parts.iter().any(|p| parts.contains(p)) || !r.found && r.start / 60 * 60 == start));
            let mut r = match known {
                // It may have been found while it was still growing.
                Some(r) if r.found && (r.parts != parts || start > now() - 86_400 && parts.last().is_some_and(|p| place::size(&folder.join(p)).is_ok_and(|s| parts.len() > 1 || s != r.size))) => Recording { parts, ..r },
                Some(_) => continue,
                None => Recording { title, start, folder: folder.into(), parts, how: How::Whole, found: true, ..Default::default() },
            };
            let before = (r.size, r.length);
            mend(&mut r);
            if r.size == 0 || (r.size, r.length) == before {
                continue;
            }
            let mut list = lock(&self.0.list);
            // One of its own may have begun meanwhile.
            if list.iter().any(|o| !o.found && o.folder == r.folder && o.start / 60 * 60 == start) {
                continue;
            }
            if r.key.is_empty() {
                let mut number = start;
                while list.iter().any(|o| o.key.ends_with(&format!("/rec/{number}"))) {
                    number += 1;
                }
                r.key = format!("{account}/rec/{number}");
            }
            list.retain(|o| o.key != r.key);
            let at = list.partition_point(|o| o.start <= r.start);
            list.insert(at, r);
            any = true;
        }
        let there: HashSet<&String> = groups.values().flatten().map(|f| &f.1).collect();
        let mut list = lock(&self.0.list);
        let before = list.len();
        list.retain(|r| !r.found || r.folder != folder || r.parts.first().is_some_and(|p| there.contains(p)));
        any |= list.len() != before;
        drop(list);
        if any {
            self.save();
        }
    }

    /// What the sync tells about one that was found here. True if that is new.
    pub(crate) fn learn(&self, key: &str, channel: &str, name: &str, title: &str, length: i64) -> bool {
        let news = |r: &Recording| r.found && (&*r.channel, &*r.name, &*r.title, r.length) != (channel, name, title, length);
        if !self.get(key).is_some_and(|r| news(&r)) {
            return false;
        }
        self.change(key, |r| (r.channel, r.name, r.title, r.length) = (channel.into(), name.into(), title.into(), length));
        true
    }

    /// What there is to tell since the last call.
    pub fn take_news(&self) -> Option<String> {
        let mut told = lock(&self.0.told);
        if told.is_empty() { None } else { Some(told.drain(..).collect::<Vec<_>>().join(". ")) }
    }

    /// Whether the list has changed since the last call.
    pub fn take_changed(&self) -> bool {
        self.0.changed.swap(false, Ordering::Relaxed)
    }

    fn save(&self) {
        self.0.changed.store(true, Ordering::Relaxed);
        store::save_recordings(&lock(&self.0.list));
    }

    fn change(&self, key: &str, change: impl FnOnce(&mut Recording)) {
        if let Some(r) = lock(&self.0.list).iter_mut().find(|r| r.key == key) {
            change(r);
        }
        self.save();
    }

    /// Begins at once. Nothing else may use the provider's connection by then.
    pub fn start(&self, order: Order, wake: impl Fn() + Send + 'static) -> Result<String, String> {
        self.start_with(order, PART, wake)
    }

    pub(crate) fn start_with(&self, order: Order, part: u64, wake: impl Fn() + Send + 'static) -> Result<String, String> {
        if self.job().is_some() {
            return Err("Another recording is running".into());
        }
        let far = place::far(&order.folder);
        // A folder in the network may be away now, and come back.
        let here = if far { &order.spare } else { &order.folder };
        std::fs::create_dir_all(here).map_err(|_| "The recordings folder isn't available. Check that the drive is connected")?;
        if let Some(free) = free_now(here).filter(|f| !far && *f < LEAVE + 50_000_000) {
            return Err(format!("Not enough space to record: only {} free", size(free)));
        }
        let start = now();
        let title = if order.title.trim().is_empty() { order.name.clone() } else { order.title.clone() };
        // The time has to stay in the name, for it is what other devices know the recording by.
        let shape = format!("{} {}", title.chars().take(90).collect::<String>().trim(), crate::when(start, "%Y-%m-%d %H.%M"));
        // Never over a file that is there already.
        let base = (1..).map(|n| if n == 1 { shape.clone() } else { format!("{shape} ({n})") }).find(|b| far || !order.folder.join(data::safe_file_name(b, "ts")).exists()).unwrap();
        let mut number = start;
        let key = loop {
            // The number alone has to do for the player's address.
            if !lock(&self.0.list).iter().any(|r| r.key.ends_with(&format!("/rec/{number}"))) {
                break format!("{}/rec/{number}", order.account);
            }
            number += 1;
        };
        let end = (order.until > 0).then(|| Instant::now() + Duration::from_secs((order.until - start).max(1) as u64));
        let job = Arc::new(Job { key: key.clone(), channel: order.channel.clone(), account: order.account.clone(), stop: AtomicBool::new(false), until: Mutex::new((order.until, end)), status: Default::default(), begins: Default::default(), news: Condvar::new() });
        let mut out = Out { folder: order.folder.clone(), base, far: None, limit: if part < PART || splits(&order.folder) { part } else { u64::MAX }, parts: vec![], file: None, written: 0 };
        // The first file is made at once, so that a place that can't be written to is found out now.
        if far { Ok(()) } else { out.next() }.map_err(|e| format!("Can't save there: {}", disk(&e)))?;
        lock(&self.0.list).push(Recording { key, channel: order.channel.clone(), name: order.name.clone(), title, start, until: order.until, folder: order.folder.clone(), parts: out.parts.clone(), ..Default::default() });
        self.save();
        if far {
            let (all, its) = (Arc::downgrade(&self.0), job.key.clone());
            let way = Far::begin(order.folder.clone(), out.base.clone(), order.spare.clone(), Box::new(move |parts, rest| {
                let Some(all) = all.upgrade() else { return };
                Recorder(all).change(&its, |r| {
                    (r.parts, r.starts) = parts.into_iter().chain(rest.map(|(path, from)| (path.to_string_lossy().into_owned(), from))).unzip();
                });
            }));
            out.far = Some(way.clone());
            *lock(&self.0.far) = Some((job.key.clone(), way));
        }
        self.0.both.store(false, Ordering::Relaxed);
        *lock(&self.0.job) = Some(job.clone());
        let all = self.clone();
        let made = job.key.clone();
        std::thread::spawn(move || {
            let awake = Awake::new();
            Rewind::the().make_way(&order.channel);
            let how = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| all.record(&job, &order, &mut out, &wake))).unwrap_or(Stop::Never("an error in the app".into()));
            lock(&job.status).closed = true;
            all.finish(&job, out, how);
            job.news.notify_all();
            drop(awake);
            wake();
        });
        Ok(made)
    }

    /// Ends it as soon as possible.
    pub fn stop(&self) {
        if let Some(j) = self.job() {
            j.stop.store(true, Ordering::Relaxed);
            j.news.notify_all();
        }
    }

    /// Waits until the provider's connection is free again, and everything is saved.
    pub fn await_end(&self, most: Duration) -> bool {
        let end = Instant::now() + most;
        while self.job().is_some() {
            if Instant::now() > end {
                return false;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        true
    }

    /// Another end for the running one. 0 to go on until it is stopped.
    pub fn set_end(&self, until: i64) {
        let Some(job) = self.job() else { return };
        *lock(&job.until) = (until, (until > 0).then(|| Instant::now() + Duration::from_secs((until - now()).max(0) as u64)));
        self.change(&job.key, |r| r.until = until);
    }

    /// Deletes it with its files. One that is running is stopped before.
    pub fn delete(&self, key: &str) -> Result<(), String> {
        if self.job().is_some_and(|j| j.key == key) {
            self.stop();
            self.await_end(SILENCE);
        }
        let Some(r) = self.get(key) else { return Ok(()) };
        if place::far(&r.folder) {
            if !r.there() {
                return Err("The network folder isn't available now".into());
            }
            // That it is gone is seen at once, and if it could not be deleted it comes back.
            lock(&self.0.deleted).extend(r.files());
            let all = self.clone();
            std::thread::spawn(move || {
                if r.files().any(|f| place::remove(&f).is_err_and(|e| e.kind() != ErrorKind::NotFound)) {
                    lock(&all.0.told).push(format!("{} couldn't be deleted from the network folder", r.title));
                    lock(&all.0.deleted).retain(|d| !r.files().any(|f| f == *d));
                    lock(&all.0.list).push(r);
                    all.save();
                }
            });
        } else if r.folder.exists() {
            for f in r.files() {
                match std::fs::remove_file(&f) {
                    Err(e) if e.kind() != ErrorKind::NotFound => return Err("The file couldn't be deleted. Stop playing it first".into()),
                    _ => {}
                }
            }
        }
        lock(&self.0.list).retain(|r| r.key != key);
        self.save();
        Ok(())
    }

    /// Follows the stream until the end, over as many connections as that takes.
    fn record(&self, job: &Job, order: &Order, out: &mut Out, wake: &dyn Fn()) -> Stop {
        let mut line = Line { job, all: self, out, stream: Stream::default(), saved: Instant::now(), looked: None, mark: (Instant::now(), 0), rate: 0.0, wake };
        let mut source = Source::default();
        let (mut good, mut failures, mut told) = (Instant::now(), 0u32, false);
        loop {
            let before = line.out.written;
            let why = match source.follow(&order.url, &mut line) {
                Stop::Lost(why) => why,
                other => return other,
            };
            if line.out.written > before {
                (good, failures) = (Instant::now(), 0);
            }
            failures += 1;
            let (ends, any) = (lock(&job.until).1.is_some(), line.out.written > 0);
            if !any && !order.patient && good.elapsed() > FIRST {
                return Stop::Never(why);
            }
            if any && !ends && good.elapsed() > PATIENCE {
                return Stop::Never(why);
            }
            lock(&job.status).problem = format!("{}{}", why[..1].to_uppercase(), &why[1..]);
            if !told || failures == 1 {
                told = true;
                wake();
            }
            let wait = Instant::now() + Duration::from_secs((1u64 << failures.min(5)).min(20) - 1);
            while Instant::now() < wait {
                if job.over() {
                    return Stop::Done;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            if job.over() {
                return Stop::Done;
            }
            line.stream.reconnected();
        }
    }

    fn finish(&self, job: &Job, mut out: Out, how: Stop) {
        out.close();
        // What waits for the network gets some time. Nothing else needs the provider's connection meanwhile.
        let rest = out.far.as_ref().map(|f| f.end(if cfg!(test) { Duration::from_secs(3) } else { Duration::from_secs(45) }));
        let status = lock(&job.status).clone();
        let mut left = String::new();
        let title = self.get(&job.key).map_or(String::new(), |r| r.title);
        if status.size == 0 {
            // Nothing came, so nothing is kept.
            out.files().for_each(|f| drop(std::fs::remove_file(f)));
            lock(&self.0.list).retain(|r| r.key != job.key);
            self.save();
            let why = match how {
                Stop::Lost(why) | Stop::Never(why) => Some(why),
                Stop::Done => Some(status.problem).filter(|p| !p.is_empty() && !job.stop.load(Ordering::Relaxed)),
            };
            left = why.as_ref().map_or("Nothing was recorded".into(), |why| format!("{title} was not recorded: {why}"));
            *lock(&self.0.nothing) = why.map(|w| (job.key.clone(), w));
        } else {
            let how = match how {
                Stop::Done => How::Whole,
                Stop::Lost(why) | Stop::Never(why) => {
                    left = format!("The recording of {title} ended early: {why}. You can watch what was recorded");
                    How::Broken(why)
                }
            };
            if left.is_empty() {
                left = format!("Recorded: {title}, {}", minutes(status.length as f64 / 1000.0));
            }
            match rest {
                Some(Ok(true)) => left += ". The network folder wasn't available, so the rest is on this device",
                Some(Err(_)) => left += ". The end couldn't be saved to the network folder",
                _ => {}
            }
            self.change(&job.key, |r| (r.how, r.length, r.size) = (how, status.length, status.size));
        }
        lock(&self.0.told).push(left);
        *lock(&self.0.far) = None;
        lock(&job.status).over = true;
    }

    // --- playing ---

    /// Where the player gets this recording from.
    pub fn address(&self, key: &str) -> Option<String> {
        self.get(key).filter(|r| r.there() || self.job().is_some_and(|j| j.key == r.key))?;
        self.door(&format!("file/{}.ts", key.rsplit('/').next()?))
    }

    /// The same for a player that goes to a part of the whole: what is recorded later does not change
    /// this one, or it would come to another place. Also how many bytes it has.
    pub fn address_now(&self, key: &str) -> Option<(String, u64)> {
        let size = self.bytes(key);
        Some((self.address(key)?.replace(".ts", &format!("-{size}.ts")), size))
    }

    /// Where it gets the channel from that is being recorded, at the live moment.
    pub fn live_address(&self, channel: &str) -> Option<String> {
        self.job().filter(|j| j.channel == channel && !j.stop.load(Ordering::Relaxed))?;
        self.door("live.ts")
    }

    /// What a player is to open for this address. A portal's is found out when the player asks here.
    pub fn for_player(&self, url: &str) -> String {
        let rewind = Rewind::the();
        if let Some(way) = rewind.after(url, self) {
            return way;
        }
        if portal::is(url) { self.door(&format!("portal/{}", escape(url))).unwrap_or_default() } else { url.into() }
    }

    /// How big a recording is by now, in bytes.
    pub fn bytes(&self, key: &str) -> u64 {
        // One that has ended does not change, and asking the network takes a while.
        match self.get(key) {
            Some(r) if place::far(&r.folder) && r.size > 0 && !self.is_running(key) => r.size - r.size % PACKET as u64,
            Some(_) => self.view(key).map_or(0, |v| v.size()),
            None => 0,
        }
    }

    /// The byte from which a player shows a moment of a recording, for those that can't find it
    /// themselves. The picture is not equally heavy all the time, so the clock inside is looked at.
    /// Also tells which moment that is.
    pub fn byte_at(&self, key: &str, ms: i64) -> Option<(u64, i64)> {
        // VLC misses a whole picture that is right where it lands, and shows none until the next.
        self.picture_at(key, ms).map(|(b, ms)| (b.saturating_sub(65_536 / PACKET as u64 * PACKET as u64), ms))
    }

    /// The same for a window that must not stand still: the network has a moment to answer.
    pub fn byte_soon(&self, key: &str, ms: i64) -> Option<(u64, i64)> {
        let r = self.get(key)?;
        if !place::far(&r.folder) {
            return self.byte_at(key, ms);
        }
        if !r.there() {
            return None;
        }
        let (done, answer) = std::sync::mpsc::channel();
        let (all, key) = (self.clone(), key.to_string());
        std::thread::spawn(move || done.send(all.byte_at(&key, ms)));
        answer.recv_timeout(Duration::from_millis(1500)).ok()?
    }

    /// The byte at which the whole picture for a moment begins, and its own moment.
    pub(crate) fn picture_at(&self, key: &str, ms: i64) -> Option<(u64, i64)> {
        const PIECE: u64 = 2048 * PACKET as u64;
        let view = std::cell::RefCell::new(self.view(key)?);
        let read = |at: u64| view.borrow_mut().read_at(at, PIECE as usize).ok();
        let size = view.borrow().size();
        let byte = stream::find_moment(ms, size, PIECE, read)?;
        // The packet at the moment itself can be the one.
        let byte = stream::picture_before(byte + PACKET as u64, PIECE, read).unwrap_or(byte);
        let its = stream::moments(&read(byte)?).next().map_or(ms, |m| m.1);
        Some((byte, its))
    }

    /// How long a recording is by now, in milliseconds.
    pub fn length(&self, key: &str) -> i64 {
        match self.job().filter(|j| j.key == key) {
            Some(j) => lock(&j.status).length,
            None => self.get(key).map_or(0, |r| r.length),
        }
    }

    pub(crate) fn door(&self, what: &str) -> Option<String> {
        let mut door = lock(&self.0.door);
        if door.is_none() {
            // Only this device can come in, and only who knows the word.
            let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).ok()?;
            let word: String = secret::word();
            *door = Some((listener.local_addr().ok()?.port(), word.clone()));
            let all = Arc::downgrade(&self.0);
            std::thread::spawn(move || {
                for guest in listener.incoming().flatten() {
                    let Some(all) = all.upgrade() else { return };
                    let word = word.clone();
                    std::thread::spawn(move || drop(Recorder(all).serve(guest, &word)));
                }
            });
        }
        let (port, word) = door.as_ref()?;
        Some(format!("http://127.0.0.1:{port}/{word}/{what}"))
    }

    fn serve(&self, mut guest: TcpStream, word: &str) -> std::io::Result<()> {
        guest.set_read_timeout(Some(Duration::from_secs(10)))?;
        guest.set_write_timeout(Some(Duration::from_secs(600)))?;
        let (mut head, mut b) = (vec![], [0u8; 1024]);
        while !head.windows(4).any(|w| w == b"\r\n\r\n") {
            let n = guest.read(&mut b)?;
            if n == 0 || head.len() > 16_000 {
                return Ok(());
            }
            head.extend_from_slice(&b[..n]);
        }
        let head = String::from_utf8_lossy(&head);
        let mut first = head.lines().next().unwrap_or("").split(' ');
        let (method, path) = (first.next().unwrap_or(""), first.next().unwrap_or(""));
        let range = head.lines().find_map(|l| l.split_once(':').filter(|(n, _)| n.trim().eq_ignore_ascii_case("range")).map(|(_, v)| v.trim().to_string()));
        let what = path.strip_prefix('/').and_then(|p| p.strip_prefix(word)).and_then(|p| p.strip_prefix('/')).unwrap_or("");
        if what == "live.ts" && let Some(job) = self.job() {
            guest.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: video/mp2t\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n")?;
            return if method == "HEAD" { Ok(()) } else { self.serve_live(guest, &job) };
        }
        if let Some(what) = what.strip_prefix("later/") {
            return Rewind::the().serve(guest, what, method == "HEAD");
        }
        // Another one may still have to let go of the provider's connection.
        let after = what.strip_prefix("after/");
        let end = Instant::now() + Duration::from_secs(5);
        while after.is_some() && Rewind::the().is_connected() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(10));
        }
        if let Some(url) = after.or(what.strip_prefix("portal/")) {
            // A new address each time, because it is good for a short while or for one use only.
            let answer = match portal::real(&unescape(url)) {
                Ok(at) => format!("302 Found\r\nLocation: {at}"),
                Err(_) => "502 Bad Gateway".into(),
            };
            return guest.write_all(format!("HTTP/1.1 {answer}\r\nCache-Control: no-store\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").as_bytes());
        }
        let number = what.strip_prefix("file/").and_then(|w| w.strip_suffix(".ts")).unwrap_or("");
        // It can say how much of it is wanted.
        let (number, most) = number.split_once('-').map_or((number, None), |(n, m)| (n, m.parse::<u64>().ok()));
        let found = lock(&self.0.list).iter().find(|r| !number.is_empty() && r.key.rsplit('/').next() == Some(number)).cloned();
        let Some(r) = found else { return guest.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n") };
        let Some(mut view) = self.view(&r.key) else { return Ok(()) };
        let all = view.size().min(most.unwrap_or(u64::MAX));
        let (from, to) = match range.as_deref().and_then(|r| read_range(r, all)) {
            Some((from, to)) if from >= all || to < from => return guest.write_all(format!("HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{all}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").as_bytes()),
            Some(r) => r,
            None => (0, all.saturating_sub(1)),
        };
        let long = (to + 1).saturating_sub(from).min(all);
        let state = if range.is_some() { format!("206 Partial Content\r\nContent-Range: bytes {from}-{to}/{all}") } else { "200 OK".into() };
        guest.write_all(format!("HTTP/1.1 {state}\r\nContent-Type: video/mp2t\r\nAccept-Ranges: bytes\r\nContent-Length: {long}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n").as_bytes())?;
        if method == "HEAD" {
            return Ok(());
        }
        let (mut at, mut left) = (from, long);
        while left > 0 {
            let b = view.read_at(at, left.min(256 * 1024) as usize)?;
            if b.is_empty() {
                break;
            }
            guest.write_all(&b)?;
            (at, left) = (at + b.len() as u64, left - b.len() as u64);
        }
        Ok(())
    }

    /// Sends what is recorded as it comes, from a few seconds back, so that it plays at once.
    fn serve_live(&self, mut guest: TcpStream, job: &Job) -> std::io::Result<()> {
        let mut at = {
            let (length, size) = { let s = lock(&job.status); (s.length, s.size) };
            // From a whole picture, not too near and not too far. A player also wants to have something to
            // read at first, which takes a while on a radio channel.
            let begins = lock(&job.begins);
            let enough = |b: &&(u64, i64)| (2500..15_000).contains(&(length - b.1)) && size.saturating_sub(b.0) >= AT_ONCE;
            match begins.iter().rev().find(enough).or(begins.iter().find(|b| length - b.1 < 15_000)) {
                Some(b) => b.0,
                // Only sound: anywhere will do.
                None => {
                    let back = (size as f64 * 4000.0 / length.max(4000) as f64) as u64;
                    let from = size.saturating_sub(back.max(AT_ONCE));
                    from - from % PACKET as u64
                }
            }
        };
        let Some(mut view) = self.view(&job.key) else { return Ok(()) };
        loop {
            let (size, over) = {
                let mut s = lock(&job.status);
                while s.size <= at && !s.over && !s.closed && !job.stop.load(Ordering::Relaxed) {
                    s = job.news.wait_timeout(s, Duration::from_secs(1)).unwrap_or_else(|e| e.into_inner()).0;
                }
                (s.size, s.size <= at)
            };
            if over {
                return Ok(());
            }
            // The files have grown since they were looked at.
            if at >= view.size() {
                view = match self.view(&job.key) { Some(v) => v, None => return Ok(()) };
            }
            let got = view.read_at(at, (size - at).min(64 * 1024) as usize)?;
            if got.is_empty() {
                std::thread::sleep(Duration::from_millis(20));
                continue;
            }
            guest.write_all(&got)?;
            at += got.len() as u64;
        }
    }
}

impl Job {
    fn over(&self) -> bool {
        self.stop.load(Ordering::Relaxed) || lock(&self.until).1.is_some_and(|t| Instant::now() >= t)
    }
}

/// "bytes=5-" and "bytes=-5", as the first and last byte.
fn read_range(text: &str, all: u64) -> Option<(u64, u64)> {
    let (from, to) = text.strip_prefix("bytes=")?.split(',').next()?.split_once('-')?;
    let last = all.saturating_sub(1);
    match (from.trim().parse::<u64>(), to.trim().parse::<u64>()) {
        (Ok(from), Ok(to)) => Some((from, to.min(last))),
        (Ok(from), _) => Some((from, last)),
        (_, Ok(n)) => Some((all.saturating_sub(n), last)),
        _ => None,
    }
}

/// The files that it is written to.
struct Out {
    folder: PathBuf,
    base: String,
    limit: u64,
    parts: Vec<String>,
    file: Option<(File, u64)>,
    written: u64,
    /// The way to a folder in the network, instead of a file.
    far: Option<Arc<Far>>,
}

impl Out {
    fn next(&mut self) -> std::io::Result<()> {
        self.close();
        let n = self.parts.len() + 1;
        let name = data::safe_file_name(&if n == 1 { self.base.clone() } else { format!("{} part {n}", self.base) }, "ts");
        let file = OpenOptions::new().write(true).create_new(true).open(self.folder.join(&name))?;
        self.parts.push(name);
        self.file = Some((file, 0));
        Ok(())
    }
    fn close(&mut self) {
        if let Some((f, _)) = self.file.take() {
            let _ = f.sync_all();
        }
    }
    fn files(&self) -> impl Iterator<Item = PathBuf> {
        self.parts.iter().map(|p| self.folder.join(p))
    }
}

/// What a write to the disk failed for.
pub(crate) fn disk(e: &std::io::Error) -> String {
    match e.kind() {
        ErrorKind::StorageFull | ErrorKind::FileTooLarge => "the drive is full",
        ErrorKind::PermissionDenied => "the folder does not allow it",
        _ => "the drive can't be written to. Check that it is connected",
    }.into()
}

/// The way from the provider to the disk.
struct Line<'a> {
    job: &'a Job,
    all: &'a Recorder,
    out: &'a mut Out,
    stream: Stream,
    /// When the disk was last told to keep what it has.
    saved: Instant,
    /// When the free room was looked at.
    looked: Option<Instant>,
    mark: (Instant, u64),
    rate: f64,
    wake: &'a dyn Fn(),
}

/// What the provider's connection leads to.
pub(crate) trait Taker {
    /// Nothing more is wanted.
    fn over(&self) -> bool;
    fn take(&mut self, bytes: &[u8]) -> Result<(), Stop>;
}

/// The one connection to the provider.
#[derive(Default)]
pub(crate) struct Source {
    /// The next piece of a stream that comes in pieces (HLS).
    segment: Option<u64>,
}

impl Source {
    pub(crate) fn follow(&mut self, url: &str, to: &mut dyn Taker) -> Stop {
        let (from, mut body) = match net::stream(url, SILENCE) {
            Ok(s) => s,
            Err(why) => return Stop::Lost(why),
        };
        let mut buf = vec![0u8; 64 * 1024];
        let mut start = vec![];
        // A few bytes tell which kind it is.
        while start.len() < 7 {
            match body.read(&mut buf) {
                Ok(0) => return Stop::Lost("the provider sent nothing".into()),
                Ok(n) => start.extend_from_slice(&buf[..n]),
                Err(_) => return Stop::Lost("the provider sent nothing".into()),
            }
            if to.over() {
                return Stop::Done;
            }
        }
        if start.trim_ascii_start().starts_with(b"#EXTM3U") {
            return match body.take(2_000_000).read_to_end(&mut start) {
                Ok(_) => self.pieces(from, String::from_utf8_lossy(&start).into_owned(), to),
                Err(_) => Stop::Lost("the connection was lost".into()),
            };
        }
        if let Err(stop) = to.take(&start) {
            return stop;
        }
        loop {
            if to.over() {
                return Stop::Done;
            }
            match body.read(&mut buf) {
                Ok(0) => return Stop::Lost("the provider ended the stream".into()),
                Ok(n) => {
                    if let Err(stop) = to.take(&buf[..n]) {
                        return stop;
                    }
                }
                Err(_) => return Stop::Lost("the connection was lost".into()),
            }
        }
    }

    /// A stream in pieces: a list of them that the provider keeps up to date.
    fn pieces(&mut self, mut base: String, mut list: String, to: &mut dyn Taker) -> Stop {
        if let Some(best) = best_variant(&list) {
            base = join(&base, &best);
            (base, list) = match text(&base) {
                Ok(l) => l,
                Err(why) => return Stop::Lost(why),
            };
        }
        let list_at = base.clone();
        let mut moved = Instant::now();
        loop {
            let l = match Pieces::read(&list) {
                Ok(l) => l,
                Err(why) => return Stop::Never(why),
            };
            // At the live moment first, and later where it was left, as far as that is still there.
            let live = l.first + l.links.len().saturating_sub(3) as u64;
            let next = self.segment.filter(|s| (l.first..=l.first + l.links.len() as u64).contains(s)).unwrap_or(live);
            self.segment = Some(next);
            for link in &l.links[(next - l.first) as usize..] {
                if to.over() {
                    return Stop::Done;
                }
                let (_, mut body) = match net::stream(&join(&base, link), SILENCE) {
                    Ok(b) => b,
                    Err(why) => return Stop::Lost(why),
                };
                let mut buf = vec![0u8; 64 * 1024];
                loop {
                    match body.read(&mut buf) {
                        Ok(0) => break,
                        Ok(n) => {
                            if let Err(stop) = to.take(&buf[..n]) {
                                return stop;
                            }
                        }
                        Err(_) => return Stop::Lost("the connection was lost".into()),
                    }
                    if to.over() {
                        return Stop::Done;
                    }
                }
                self.segment = self.segment.map(|s| s + 1);
                moved = Instant::now();
            }
            if l.ended || moved.elapsed() > SILENCE + Duration::from_secs(l.seconds) {
                return Stop::Lost("the provider ended the stream".into());
            }
            let wait = Instant::now() + Duration::from_millis((l.seconds * 500).clamp(1000, 5000));
            while Instant::now() < wait {
                if to.over() {
                    return Stop::Done;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            (base, list) = match text(&list_at) {
                Ok(l) => l,
                Err(why) => return Stop::Lost(why),
            };
        }
    }
}

impl Taker for Line<'_> {
    fn over(&self) -> bool {
        self.job.over()
    }

    /// Writes what came.
    fn take(&mut self, bytes: &[u8]) -> Result<(), Stop> {
        let mut out = vec![];
        let begins = self.stream.take(bytes, &mut out);
        if self.out.written == 0 && self.stream.junk > 2_000_000 {
            return Err(Stop::Never("this channel's format can't be recorded".into()));
        }
        if !out.is_empty() {
            let wrong = |e: std::io::Error| Stop::Never(disk(&e));
            let before = self.out.written;
            let mut rest = &out[..];
            if let Some(far) = &self.out.far {
                far.write(&out).map_err(|_| Stop::Never("the network folder isn't available and this device is full".into()))?;
                self.out.written += out.len() as u64;
                rest = &[];
            }
            while !rest.is_empty() {
                if self.out.file.as_ref().is_none_or(|f| f.1 >= self.out.limit) {
                    self.out.next().map_err(wrong)?;
                    let parts = self.out.parts.clone();
                    self.all.change(&self.job.key, |r| r.parts = parts);
                }
                let f = self.out.file.as_mut().unwrap();
                let n = rest.len().min((self.out.limit - f.1).min(1 << 30) as usize);
                f.0.write_all(&rest[..n]).map_err(wrong)?;
                f.1 += n as u64;
                self.out.written += n as u64;
                rest = &rest[n..];
            }
            // So that a power cut costs seconds at most.
            if self.saved.elapsed() > Duration::from_secs(10)
                && let Some(f) = &self.out.file
            {
                f.0.sync_data().map_err(wrong)?;
                self.saved = Instant::now();
            }
            let length = self.stream.length();
            let mut known = lock(&self.job.begins);
            known.extend(begins.iter().map(|b| (before + *b as u64, length)));
            while known.len() > 60 {
                known.pop_front();
            }
        }
        let spent = self.mark.0.elapsed().as_secs_f64();
        if spent > 5.0 {
            let new = (self.out.written - self.mark.1) as f64 / spent;
            self.rate = if self.rate > 0.0 { self.rate * 0.8 + new * 0.2 } else { new };
            self.mark = (Instant::now(), self.out.written);
        }
        let mut full = None;
        if self.looked.is_none_or(|t| t.elapsed() > Duration::from_secs(5)) {
            self.looked = Some(Instant::now());
            if self.out.far.as_ref().is_some_and(|f| f.tight()) {
                return Err(Stop::Never("the network folder isn't available and this device is full".into()));
            }
            if let Some(free) = free(&self.out.folder) {
                // What the network has no room for stays on the device.
                if free < LEAVE && self.out.far.is_none() {
                    return Err(Stop::Never("the drive is full".into()));
                }
                let at = now() + (free.saturating_sub(LEAVE) as f64 / self.rate.max(1.0)).min(1e9) as i64;
                let until = lock(&self.job.until).0;
                full = Some(if self.rate > 0.0 && (at < until || until == 0 && at < now() + 3600) { at } else { 0 });
            }
        }
        let mut s = lock(&self.job.status);
        let first = s.size == 0 && self.out.written > 0;
        (s.length, s.size, s.rate) = (self.stream.length(), self.out.written, self.rate);
        s.full = full.unwrap_or(s.full);
        if !out.is_empty() {
            s.problem.clear();
        }
        drop(s);
        self.job.news.notify_all();
        if first {
            (self.wake)();
        }
        Ok(())
    }
}

fn text(link: &str) -> Result<(String, String), String> {
    let (from, body) = net::stream(link, SILENCE)?;
    let mut bytes = vec![];
    body.take(2_000_000).read_to_end(&mut bytes).map_err(|_| "the connection was lost")?;
    Ok((from, String::from_utf8_lossy(&bytes).into_owned()))
}

/// The link of the best picture, if the list is one of several qualities.
fn best_variant(list: &str) -> Option<String> {
    let mut lines = list.lines().map(str::trim).filter(|l| !l.is_empty());
    let mut best: Option<(u64, String)> = None;
    while let Some(l) = lines.next() {
        let Some(about) = l.strip_prefix("#EXT-X-STREAM-INF:") else { continue };
        let speed = about.split(',').find_map(|a| a.trim().strip_prefix("BANDWIDTH=")?.parse().ok()).unwrap_or(0);
        if let Some(link) = lines.by_ref().find(|l| !l.starts_with('#'))
            && best.as_ref().is_none_or(|b| speed > b.0)
        {
            best = Some((speed, link.into()));
        }
    }
    best.map(|b| b.1)
}

/// What a list of pieces says.
struct Pieces {
    /// The number of the first one.
    first: u64,
    links: Vec<String>,
    /// How long they are at most.
    seconds: u64,
    ended: bool,
}

impl Pieces {
    fn read(list: &str) -> Result<Self, String> {
        let mut p = Pieces { first: 0, links: vec![], seconds: 6, ended: false };
        for l in list.lines().map(str::trim) {
            let number = |of: &str| l.strip_prefix(of).and_then(|n| n.trim().parse().ok());
            if let Some(n) = number("#EXT-X-MEDIA-SEQUENCE:") {
                p.first = n;
            } else if let Some(n) = number("#EXT-X-TARGETDURATION:") {
                p.seconds = n;
            } else if l.starts_with("#EXT-X-KEY:") && !l.contains("METHOD=NONE") {
                return Err("this channel is encrypted".into());
            } else if l.starts_with("#EXT-X-MAP") {
                return Err("this channel's format can't be recorded".into());
            } else if l == "#EXT-X-ENDLIST" {
                p.ended = true;
            } else if !l.is_empty() && !l.starts_with('#') {
                p.links.push(l.into());
            }
        }
        Ok(p)
    }
}

/// The whole address of a link in a list that came from `base`.
fn join(base: &str, link: &str) -> String {
    if data::is_web_link(link) {
        return link.into();
    }
    let (scheme, rest) = base.split_once("://").unwrap_or(("http", base));
    let path = rest.split(['?', '#']).next().unwrap_or(rest);
    let server = path.split('/').next().unwrap_or("");
    if let Some(l) = link.strip_prefix("//") {
        format!("{scheme}://{l}")
    } else if link.starts_with('/') {
        format!("{scheme}://{server}{link}")
    } else {
        let folder = path.rsplit_once('/').map_or(path, |p| p.0);
        format!("{scheme}://{folder}/{link}")
    }
}

/// Finds out by its files how long and how large a recording is that was cut off.
fn mend(r: &mut Recording) {
    let mut view = r.view();
    r.size = view.size();
    let from = r.size.saturating_sub(PACKET as u64 * 8000);
    let tail = view.read_at(from, (r.size - from) as usize).ok().and_then(|b| stream::length(&b));
    r.length = tail.unwrap_or(r.length);
}

/// "4.5 GB"
pub fn size(bytes: u64) -> String {
    if bytes >= 1_000_000_000 { format!("{:.1} GB", bytes as f64 / 1e9) } else { format!("{} MB", bytes / 1_000_000) }
}

/// "12.3 GB free, about 5 h in HD"
pub fn room(folder: &Path) -> String {
    if place::far(folder) && place::room(folder).is_none() {
        return "asking the device…".into();
    }
    match free(folder) {
        // Channels in HD have some 5 Mbit/s.
        Some(f) => format!("{} free, about {:.0} h in HD", size(f), f.saturating_sub(LEAVE) as f64 / (5e6 / 8.0 * 3600.0)),
        None => "can't be reached now".into(),
    }
}

/// The bytes that are free where this folder is. For one in the network this is what is known by now, and
/// the first call only begins to ask.
pub fn free(folder: &Path) -> Option<u64> {
    if place::far(folder) { place::room(folder).flatten() } else { free_now(folder) }
}

/// The same, however long the network takes.
pub(crate) fn free_now(folder: &Path) -> Option<u64> {
    space(folder).map(|s| s.0)
}

/// The same, and how large the drive is.
pub(crate) fn space(folder: &Path) -> Option<(u64, u64)> {
    if share::is(folder) { share::space(folder).ok() } else { space_here(folder) }
}

/// The folder itself or the nearest one that is there already.
#[cfg(any(windows, unix))]
fn nearest(folder: &Path) -> Option<&Path> {
    folder.ancestors().find(|f| f.exists() && !f.as_os_str().is_empty())
}

#[cfg(windows)]
fn wide(p: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    p.as_os_str().encode_wide().chain([0]).collect()
}

#[cfg(windows)]
fn space_here(folder: &Path) -> Option<(u64, u64)> {
    let (mut free, mut total) = (0, 0);
    let ok = unsafe { windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(wide(nearest(folder)?).as_ptr(), &mut free, &mut total, std::ptr::null_mut()) };
    (ok != 0).then_some((free, total))
}

/// Whether files there have to stay below 4 GB.
#[cfg(windows)]
fn splits(folder: &Path) -> bool {
    use windows_sys::Win32::Storage::FileSystem::{GetVolumeInformationW, GetVolumePathNameW};
    let (mut root, mut name) = ([0u16; 512], [0u16; 64]);
    unsafe {
        GetVolumePathNameW(wide(folder).as_ptr(), root.as_mut_ptr(), root.len() as u32) != 0
            && GetVolumeInformationW(root.as_ptr(), std::ptr::null_mut(), 0, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut(), name.as_mut_ptr(), name.len() as u32) != 0
            && String::from_utf16_lossy(&name).trim_end_matches('\0').to_uppercase().starts_with("FAT")
    }
}

/// A web app is not told.
#[cfg(target_family = "wasm")]
fn space_here(_: &Path) -> Option<(u64, u64)> {
    None
}

#[cfg(unix)]
fn space_here(folder: &Path) -> Option<(u64, u64)> {
    use std::os::unix::ffi::OsStrExt;
    let path = std::ffi::CString::new(nearest(folder)?.as_os_str().as_bytes()).ok()?;
    let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
    (unsafe { libc::statvfs(path.as_ptr(), &mut s) } == 0).then(|| (s.f_bavail as u64 * s.f_frsize as u64, s.f_blocks as u64 * s.f_frsize as u64))
}

/// What a drive in an Android device is formatted as is not told, so it is taken for one that has to.
#[cfg(not(windows))]
fn splits(_: &Path) -> bool {
    true
}

/// Keeps the computer from sleeping while the recording's thread lives. The screen may go dark. On
/// Android the service that the app starts does this.
pub(crate) struct Awake;

impl Awake {
    pub(crate) fn new() -> Self {
        #[cfg(windows)]
        unsafe {
            use windows_sys::Win32::System::Power::*;
            SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED);
        }
        Awake
    }
}

impl Drop for Awake {
    fn drop(&mut self) {
        #[cfg(windows)]
        unsafe {
            windows_sys::Win32::System::Power::SetThreadExecutionState(windows_sys::Win32::System::Power::ES_CONTINUOUS);
        }
    }
}
