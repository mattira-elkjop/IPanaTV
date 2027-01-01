//! Where recordings are kept: a folder of this device or of a drive on it, or one in the network, which
//! can go away in the middle. What is meant for such a one is kept here until it is safely there, first in
//! memory and then in a file on the device, so that a recording goes on whatever the network does.
use crate::{data, recorder::{self, lock}, share, stream::PACKET};
use std::collections::{HashMap, VecDeque};
use std::fs::{File, OpenOptions};
use std::io::{ErrorKind, Read, Result, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, LazyLock, Mutex};
use std::time::{Duration, Instant};

/// So much of the newest is kept in memory, for whoever watches it, and until it has been sent.
const RECENT: usize = 12_000_000;
/// With so much waiting, it goes into a file on the device.
const WAITING: u64 = 6_000_000;
const BLOCK: usize = 512 * 1024;
/// No file gets longer where drives are formatted in the usual way (FAT32).
const LONGEST: u64 = u32::MAX as u64 - 8_000_000;

/// Tests don't have the time that a network gets.
fn secs(n: u64) -> Duration {
    Duration::from_millis(n * if cfg!(test) { 100 } else { 1000 })
}

/// Whether a folder is reached over the network.
pub fn far(path: &Path) -> bool {
    #[cfg(test)]
    if tests::made_far(path) {
        return true;
    }
    share::is(path) || cfg!(windows) && path.to_str().is_some_and(|p| p.starts_with("\\\\") && !p.starts_with("\\\\?\\") && !p.starts_with("\\\\.\\"))
}

/// For the tests: a folder that can go away.
#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    pub static FOLDERS: Mutex<Vec<(PathBuf, bool)>> = Mutex::new(vec![]);
    pub fn made_far(path: &Path) -> bool {
        lock(&FOLDERS).iter().any(|f| path.starts_with(&f.0))
    }
    pub fn set(folder: &Path, there: bool) {
        let mut all = lock(&FOLDERS);
        all.retain(|f| f.0 != folder);
        all.push((folder.into(), there));
    }
    pub fn check(path: &Path) -> Result<()> {
        if lock(&FOLDERS).iter().any(|f| path.starts_with(&f.0) && !f.1) { Err(ErrorKind::HostUnreachable.into()) } else { Ok(()) }
    }
}

fn reach(_path: &Path) -> Result<()> {
    #[cfg(test)]
    tests::check(_path)?;
    Ok(())
}

pub fn size(path: &Path) -> Result<u64> {
    reach(path)?;
    if share::is(path) { share::size(path) } else { std::fs::metadata(path).map(|m| m.len()) }
}

pub fn remove(path: &Path) -> Result<()> {
    reach(path)?;
    if share::is(path) { share::remove(path) } else { std::fs::remove_file(path) }
}

/// The names of the files in a folder.
pub(crate) fn files(path: &Path) -> Result<Vec<String>> {
    reach(path)?;
    if share::is(path) {
        return share::files(path);
    }
    Ok(std::fs::read_dir(path)?.flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_file())).filter_map(|e| e.file_name().into_string().ok()).collect())
}

pub(crate) fn make_folder(path: &Path) -> Result<()> {
    reach(path)?;
    if share::is(path) { share::make_folder(path) } else { std::fs::create_dir_all(path) }
}

/// What is known of a place in the network, without waiting for it: that is asked in the background.
struct Known {
    asked: Option<Instant>,
    asking: bool,
    /// The size of a file, or the room in a folder.
    answer: Option<Option<u64>>,
}
type Asked = HashMap<(PathBuf, bool), Known>;
static KNOWN: LazyLock<Mutex<Asked>> = LazyLock::new(Default::default);

fn known(path: &Path, room: bool) -> Option<Option<u64>> {
    let key = (path.to_path_buf(), room);
    let mut all = lock(&KNOWN);
    let k = all.entry(key.clone()).or_insert(Known { asked: None, asking: false, answer: None });
    // One that is away is asked more often, because it is waited for.
    let good = secs(if k.answer == Some(None) { 8 } else { 30 });
    if !k.asking && k.asked.is_none_or(|t| t.elapsed() > good) {
        k.asking = true;
        crate::aside::aside(move || {
            let answer = if room { recorder::free_now(&key.0) } else { size(&key.0).ok() };
            if let Some(k) = lock(&KNOWN).get_mut(&key) {
                (k.asked, k.asking, k.answer) = (Some(Instant::now()), false, Some(answer));
            }
        });
    }
    k.answer
}

/// Asks anew the next time, such as after another login.
pub fn forget() {
    lock(&KNOWN).clear();
}

/// Whether a file can be reached. For one in the network: as far as is known, and yes at first.
pub fn there(path: &Path) -> bool {
    if far(path) { known(path, false).is_none_or(|k| k.is_some()) } else { path.exists() }
}

/// The room in a folder in the network. The outer one is None as long as it has not answered.
pub fn room(path: &Path) -> Option<Option<u64>> {
    known(path, true)
}

pub(crate) enum Pen {
    Disk(File),
    Share(share::Writer),
}

impl Pen {
    pub(crate) fn create(path: &Path) -> Result<Self> {
        reach(path)?;
        Ok(if share::is(path) { Pen::Share(share::Writer::create(path)?) } else { Pen::Disk(OpenOptions::new().write(true).create_new(true).open(path)?) })
    }
    pub(crate) fn go_on(path: &Path, at: u64) -> Result<Self> {
        reach(path)?;
        if share::is(path) {
            return Ok(Pen::Share(share::Writer::go_on(path, at)?));
        }
        let mut f = OpenOptions::new().write(true).open(path)?;
        f.seek(SeekFrom::Start(at))?;
        Ok(Pen::Disk(f))
    }
    pub(crate) fn write(&mut self, bytes: &[u8]) -> Result<()> {
        match self { Pen::Disk(f) => f.write_all(bytes), Pen::Share(s) => s.write(bytes) }
    }
    pub(crate) fn settle(&mut self) -> Result<()> {
        match self { Pen::Disk(f) => f.sync_data(), Pen::Share(s) => s.settle() }
    }
    /// Others can read what was written.
    pub(crate) fn sent(&mut self) -> Result<()> {
        match self { Pen::Disk(_) => Ok(()), Pen::Share(s) => s.settle() }
    }
    /// The same as `close` for what need not outlive a power cut.
    pub(crate) fn finish(self) -> Result<()> {
        match self { Pen::Disk(_) => Ok(()), Pen::Share(s) => s.close() }
    }
    pub(crate) fn close(self) -> Result<()> {
        match self { Pen::Disk(f) => f.sync_all(), Pen::Share(s) => s.close() }
    }
}

/// An open file of a recording.
pub(crate) enum Eye {
    Disk(File),
    Share(share::Reader),
}

impl Eye {
    pub(crate) fn open(path: &Path) -> Result<Self> {
        reach(path)?;
        Ok(if share::is(path) { Eye::Share(share::Reader::open(path)?) } else { Eye::Disk(File::open(path)?) })
    }
    pub(crate) fn read_at(&mut self, at: u64, most: usize) -> Result<Vec<u8>> {
        match self {
            Eye::Disk(f) => {
                f.seek(SeekFrom::Start(at))?;
                let mut b = vec![];
                f.take(most as u64).read_to_end(&mut b)?;
                Ok(b)
            }
            Eye::Share(s) => s.read_at(at, most),
        }
    }
}

/// A recording as one row of bytes, wherever its files are.
pub struct View {
    /// Its files, where each begins, and how much of it counts.
    files: Vec<(PathBuf, u64, u64)>,
    open: Option<(usize, Eye)>,
    far: Option<Arc<Far>>,
}

impl View {
    /// Of files that nobody writes to, or that only grow. `starts` tells where each begins, if that is
    /// known, and the last one can begin before the others end.
    pub fn of(files: Vec<PathBuf>, starts: &[u64]) -> Self {
        let whole = |n: u64| n - n % PACKET as u64;
        let (count, mut at, mut all) = (files.len(), 0, vec![]);
        for (n, path) in files.into_iter().enumerate() {
            let long = match (starts.get(n), starts.get(n + 1)) {
                (Some(from), Some(to)) if n + 1 < count => to.saturating_sub(*from),
                _ => whole(size(&path).unwrap_or(0)),
            };
            all.push((path, at, long));
            at += long;
        }
        Self { files: all, open: None, far: None }
    }

    pub fn size(&self) -> u64 {
        match &self.far {
            Some(f) => { let n = f.written(); n - n % PACKET as u64 }
            None => self.files.last().map_or(0, |f| f.1 + f.2),
        }
    }

    /// From this byte, up to so many. Fewer only at the end.
    pub fn read_at(&mut self, mut at: u64, most: usize) -> Result<Vec<u8>> {
        let mut all = vec![];
        while all.len() < most {
            let left = most - all.len();
            let piece = match self.far.as_ref().map(|f| f.here(at, left)) {
                Some(Some(b)) => b,
                other => {
                    if other.is_some() {
                        self.files = self.far.as_ref().unwrap().files();
                    }
                    let Some(n) = self.files.iter().rposition(|f| at >= f.1 && at < f.1 + f.2) else { break };
                    let (path, from, long) = &self.files[n];
                    let left = left.min((from + long - at) as usize);
                    // What is still being written has grown since it was opened.
                    let grown = match &self.open { Some((_, Eye::Share(s))) => s.size() < at - from + left as u64, _ => false };
                    if grown || self.open.as_ref().is_none_or(|o| o.0 != n) {
                        self.open = Some((n, Eye::open(path)?));
                    }
                    self.open.as_mut().unwrap().1.read_at(at - from, left)?
                }
            };
            if piece.is_empty() {
                break;
            }
            at += piece.len() as u64;
            if all.is_empty() { all = piece } else { all.extend(piece) }
        }
        Ok(all)
    }
}

/// What has not arrived yet, in a file on the device.
struct Spill {
    file: File,
    path: PathBuf,
    from: u64,
}

#[derive(Default)]
struct State {
    /// The newest bytes, and where they begin.
    recent: VecDeque<u8>,
    recent_from: u64,
    written: u64,
    /// So much is safely there.
    sent: u64,
    /// Everything from its beginning on is in it, as long as there is one.
    spill: Option<Spill>,
    /// The files there, and where each begins.
    parts: Vec<(String, u64)>,
    /// What is wrong with the place, and since when.
    problem: Option<(String, Instant)>,
    /// Nothing more comes.
    ending: bool,
    over: bool,
}

/// Tells which files there are, where each begins, and the one on the device, if there is one.
type Tell = Box<dyn Fn(Vec<(String, u64)>, Option<(PathBuf, u64)>) + Send + Sync>;

/// A recording on its way to a folder in the network.
pub struct Far {
    folder: PathBuf,
    base: String,
    /// A folder on the device.
    spare: PathBuf,
    state: Mutex<State>,
    news: Condvar,
    tell: Tell,
}

impl Far {
    /// Nothing is waited for: if the place can't be reached, that turns out later.
    pub fn begin(folder: PathBuf, base: String, spare: PathBuf, tell: Tell) -> Arc<Self> {
        let far = Arc::new(Self { folder, base, spare, state: Default::default(), news: Condvar::new(), tell });
        let one = far.clone();
        std::thread::spawn(move || one.send());
        far
    }

    pub fn view(self: &Arc<Self>) -> View {
        View { files: self.files(), open: None, far: Some(self.clone()) }
    }

    fn written(&self) -> u64 {
        lock(&self.state).written
    }

    /// What keeps it from getting there.
    pub fn problem(&self) -> Option<String> {
        lock(&self.state).problem.as_ref().map(|p| p.0.clone())
    }

    /// Whether the device itself has no more room for what waits.
    pub fn tight(&self) -> bool {
        lock(&self.state).spill.is_some() && recorder::free_now(&self.spare).is_some_and(|f| f < recorder::LEAVE)
    }

    fn files(&self) -> Vec<(PathBuf, u64, u64)> {
        let s = lock(&self.state);
        s.parts.iter().enumerate().map(|(n, (name, from))| (self.folder.join(name), *from, s.parts.get(n + 1).map_or(s.sent, |p| p.1).saturating_sub(*from))).collect()
    }

    fn told(&self) {
        let (parts, spill) = {
            let s = lock(&self.state);
            (s.parts.iter().filter(|p| !p.0.is_empty()).cloned().collect(), s.spill.as_ref().map(|s| (s.path.clone(), s.from)))
        };
        (self.tell)(parts, spill);
    }

    /// Never waits for the network. An error only if the device has no more room for what waits.
    pub fn write(&self, bytes: &[u8]) -> Result<()> {
        let mut s = lock(&self.state);
        s.recent.extend(bytes);
        s.written += bytes.len() as u64;
        let waits = s.written - s.sent;
        let long = s.problem.as_ref().is_some_and(|p| p.1.elapsed() > secs(10));
        let mut told = false;
        if let Some(spill) = &mut s.spill {
            spill.file.write_all(bytes)?;
        } else if waits > WAITING || long {
            self.spill(&mut s)?;
            told = true;
        }
        let much = s.recent.len().saturating_sub(RECENT);
        s.recent.drain(..much);
        s.recent_from += much as u64;
        drop(s);
        self.news.notify_all();
        if told {
            self.told();
        }
        Ok(())
    }

    /// Puts all that waits into a file on the device.
    fn spill(&self, s: &mut State) -> Result<()> {
        std::fs::create_dir_all(&self.spare)?;
        if recorder::free_now(&self.spare).is_some_and(|f| f < recorder::LEAVE) {
            return Err(ErrorKind::StorageFull.into());
        }
        for n in 1.. {
            let name = if n == 1 { format!("{} (on this device)", self.base) } else { format!("{} (on this device {n})", self.base) };
            let path = self.spare.join(data::safe_file_name(&name, "ts"));
            let mut file = match OpenOptions::new().read(true).write(true).create_new(true).open(&path) {
                Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
                other => other?,
            };
            // Whole packets, so that it can be played by itself.
            let from = (s.sent - s.sent % PACKET as u64).max(s.recent_from.next_multiple_of(PACKET as u64));
            let skip = (from - s.recent_from) as usize;
            let (a, b) = s.recent.as_slices();
            file.write_all(a.get(skip..).unwrap_or(&[]))?;
            file.write_all(&b[skip.saturating_sub(a.len()).min(b.len())..])?;
            s.spill = Some(Spill { file, path, from });
            break;
        }
        Ok(())
    }

    /// What is still on this device.
    fn here(&self, at: u64, most: usize) -> Option<Vec<u8>> {
        let mut s = lock(&self.state);
        if at >= s.written {
            return Some(vec![]);
        }
        let most = most.min((s.written - at) as usize);
        if at >= s.recent_from {
            let from = (at - s.recent_from) as usize;
            return Some(s.recent.range(from..from + most).copied().collect());
        }
        let written = s.written;
        let spill = s.spill.as_mut().filter(|f| at >= f.from)?;
        let mut b = vec![0; most];
        spill.file.seek(SeekFrom::Start(at - spill.from)).ok()?;
        let done = spill.file.read_exact(&mut b);
        // The next bytes belong at its end.
        spill.file.seek(SeekFrom::Start(written - spill.from)).ok()?;
        done.ok().map(|_| b)
    }

    /// Brings everything there, for as long as that takes.
    fn send(&self) {
        let mut pen: Option<Pen> = None;
        let (mut at, mut settled, mut failures) = (0u64, Instant::now(), 0u32);
        loop {
            let (last, over) = {
                let mut s = lock(&self.state);
                while s.written == at && !s.ending && !s.over && (s.sent == at || settled.elapsed() < secs(3)) {
                    s = self.news.wait_timeout(s, secs(1)).unwrap_or_else(|e| e.into_inner()).0;
                }
                (s.ending && s.written == at, s.over || s.ending && s.written == 0)
            };
            if over {
                lock(&self.state).over = true;
                self.news.notify_all();
                return;
            }
            let done = self.step(&mut pen, &mut at, &mut settled, last);
            match done {
                Ok(true) => {
                    let mut s = lock(&self.state);
                    (s.over, s.problem) = (true, None);
                    drop(s);
                    self.news.notify_all();
                    return;
                }
                Ok(false) => failures = 0,
                Err(e) => {
                    pen = None;
                    failures += 1;
                    let mut s = lock(&self.state);
                    let since = s.problem.as_ref().map_or(Instant::now(), |p| p.1);
                    s.problem = Some((why(&e), since));
                    // A file can't get longer there: the next one goes on.
                    if let Some((_, from)) = s.parts.last().filter(|p| at - p.1 >= LONGEST).cloned() {
                        s.sent -= (s.sent - from) % PACKET as u64;
                        let begin = s.sent;
                        s.parts.push((String::new(), begin));
                    }
                    at = s.sent;
                    let until = Instant::now() + secs((1 << failures.min(4)).min(10));
                    while !s.over && Instant::now() < until {
                        s = self.news.wait_timeout(s, until.saturating_duration_since(Instant::now())).unwrap_or_else(|e| e.into_inner()).0;
                    }
                }
            }
        }
    }

    fn step(&self, pen: &mut Option<Pen>, at: &mut u64, settled: &mut Instant, last: bool) -> Result<bool> {
        if pen.is_none() {
            *pen = Some(self.open(at)?);
            *settled = Instant::now();
        }
        let p = pen.as_mut().unwrap();
        let block = self.here(*at, BLOCK).ok_or(ErrorKind::UnexpectedEof)?;
        if !block.is_empty() {
            // Some room is left there too.
            if room(&self.folder).flatten().is_some_and(|f| f < recorder::LEAVE) {
                return Err(ErrorKind::StorageFull.into());
            }
            reach(&self.folder)?;
            p.write(&block)?;
            *at += block.len() as u64;
        }
        let waits = *at - lock(&self.state).sent;
        if last {
            pen.take().unwrap().close()?;
        } else if waits > 2_500_000 || waits > 0 && settled.elapsed() > secs(3) {
            p.settle()?;
        } else {
            return Ok(false);
        }
        *settled = Instant::now();
        let mut s = lock(&self.state);
        if s.over {
            // It has been given up meanwhile, and what is on the device stays.
            return Ok(true);
        }
        (s.sent, s.problem) = (*at, None);
        // What waits is in memory as well.
        let arrived = last || s.written - s.sent < WAITING / 3 && s.recent_from <= s.sent;
        let done = s.spill.take_if(|_| arrived);
        drop(s);
        if let Some(f) = done {
            drop(f.file);
            self.told();
            let _ = std::fs::remove_file(f.path);
        }
        Ok(last)
    }

    /// Goes on in the last file there, or begins one.
    fn open(&self, at: &mut u64) -> Result<Pen> {
        let (part, sent) = { let s = lock(&self.state); (s.parts.last().cloned(), s.sent) };
        *at = sent;
        if let Some((name, from)) = part.as_ref().filter(|p| !p.0.is_empty()) {
            let path = self.folder.join(name);
            match size(&path) {
                Ok(n) if n >= sent - from => return Pen::go_on(&path, sent - from),
                Ok(_) => {}
                Err(e) if e.kind() == ErrorKind::NotFound => lock(&self.state).parts.retain(|p| p.0 != *name),
                Err(e) => return Err(e),
            }
            // Somebody has deleted or changed it. What comes now is still worth having.
        }
        make_folder(&self.folder)?;
        let n = lock(&self.state).parts.iter().filter(|p| !p.0.is_empty()).count() + 1;
        let shape = if n == 1 { self.base.clone() } else { format!("{} part {n}", self.base) };
        let (name, pen) = (1..100).find_map(|k| {
            // Never over a file that is there already.
            let name = data::safe_file_name(&if k == 1 { shape.clone() } else { format!("{shape} ({k})") }, "ts");
            match Pen::create(&self.folder.join(&name)) {
                Err(e) if e.kind() == ErrorKind::AlreadyExists => None,
                other => Some(other.map(|p| (name, p))),
            }
        }).ok_or(ErrorKind::AlreadyExists)??;
        let mut s = lock(&self.state);
        s.parts.retain(|p| !p.0.is_empty());
        // It begins with a whole packet.
        let from = s.parts.last().map_or(0, |p| p.1);
        s.sent -= (s.sent - from) % PACKET as u64;
        *at = s.sent;
        let begin = s.sent;
        s.parts.push((name, begin));
        drop(s);
        self.told();
        Ok(pen)
    }

    /// Waits until everything is there, as long as that goes on well. Otherwise the rest stays on the
    /// device, and is true if so.
    pub fn end(&self, patience: Duration) -> Result<bool> {
        let mut s = lock(&self.state);
        s.ending = true;
        self.news.notify_all();
        let (mut sent, mut since) = (s.sent, Instant::now());
        while !s.over {
            if s.sent != sent {
                (sent, since) = (s.sent, Instant::now());
            }
            if since.elapsed() > patience {
                s.over = true;
                self.news.notify_all();
                if s.written > s.sent && s.spill.is_none() {
                    self.spill(&mut s)?;
                }
                if let Some(f) = &s.spill {
                    f.file.sync_all()?;
                }
                drop(s);
                self.told();
                return Ok(true);
            }
            s = self.news.wait_timeout(s, Duration::from_millis(500)).unwrap_or_else(|e| e.into_inner()).0;
        }
        Ok(false)
    }
}

/// Why it can't be written there now.
fn why(e: &std::io::Error) -> String {
    match e.kind() {
        ErrorKind::PermissionDenied => "the network folder refused the login",
        ErrorKind::StorageFull => "the network folder is full",
        ErrorKind::NotFound => "the network folder wasn't found",
        _ => "the network folder isn't available",
    }.into()
}
