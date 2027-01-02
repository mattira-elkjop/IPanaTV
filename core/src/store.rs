//! Settings, watch history, favourites and the list of downloads, kept as small files in the user's profile.
use crate::themes::THEMES;
use crate::{accounts::Account, data::Section, order::Sort, secret};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

static FOLDER: OnceLock<PathBuf> = OnceLock::new();

/// Where a system without `APPDATA` keeps the app's files. Call it before anything is read.
pub fn keep_in(folder: PathBuf) {
    let _ = FOLDER.set(folder);
}

pub fn folder() -> PathBuf {
    if let Some(dir) = std::env::var_os("IPANATV_DATA") {
        return dir.into();
    }
    if let Some(dir) = FOLDER.get() {
        return dir.clone();
    }
    PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default()).join("IPanaTV")
}

pub fn file(name: &str) -> PathBuf {
    folder().join(name)
}

/// Tries again for a moment, because virus scanners and backup programs may hold a file.
fn patiently<T>(work: impl Fn() -> std::io::Result<T>) -> std::io::Result<T> {
    for _ in 0..10 {
        match work() {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => std::thread::sleep(std::time::Duration::from_millis(50)),
            done => return done,
        }
    }
    work()
}

pub fn read(path: &Path) -> std::io::Result<Vec<u8>> {
    patiently(|| std::fs::read(path))
}

/// Writes a file next to `path` and makes sure that it has reached the disk.
fn prepare(path: &Path, bytes: &[u8]) -> std::io::Result<PathBuf> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let new = path.with_extension("new");
    patiently(|| {
        let mut f = std::fs::File::create(&new)?;
        std::io::Write::write_all(&mut f, bytes)?;
        f.sync_all()
    })?;
    Ok(new)
}

/// Replaces a file in one step, so that neither a crash nor a power cut can leave a half-written one.
pub fn write(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let new = prepare(path, bytes)?;
    patiently(|| std::fs::rename(&new, path))
}

/// Where a file's content may be, the newest first: itself, a finished copy that was about to take
/// its place, the one before it, and the one from when the app was last opened.
const COPIES: [&str; 4] = ["dat", "new", "last", "opened"];

fn load<T: DeserializeOwned + Default>(name: &str) -> T {
    if !secret::ready(&folder()) {
        return T::default();
    }
    let path = file(&format!("{name}.dat"));
    // Encrypted data that was changed in any way does not open, so what opens is whole.
    let whole = |sealed: Vec<u8>| serde_json::from_slice(&secret::open(&folder(), &sealed)?).ok();
    let read = |copy: &str| whole(read(&path.with_extension(copy)).ok()?);
    // Look again before settling for an older copy, or for none: the files may just have changed
    // their places while one after the other was looked at.
    let mut found: Option<(&str, T)> = None;
    for n in 0..4 {
        if n > 0 {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        found = COPIES.into_iter().find_map(|copy| Some((copy, read(copy)?)));
        if found.as_ref().is_some_and(|f| f.0 == "dat") || !COPIES.iter().any(|copy| path.with_extension(copy).exists()) {
            break;
        }
    }
    if found.as_ref().is_none_or(|f| f.0 != "dat") {
        // Only a file that can be read and is not whole is damaged. It is kept for rescue.
        if let Ok(sealed) = self::read(&path) {
            if let Some(value) = whole(sealed) {
                return value;
            }
            let _ = std::fs::rename(&path, path.with_extension("damaged"));
            if found.is_none() {
                return T::default();
            }
        }
    }
    if let Some((copy, value)) = found {
        if copy != "opened" {
            let _ = std::fs::copy(path.with_extension(copy), path.with_extension("opened"));
        }
        return value;
    }
    // A plain file placed here by hand is taken over: encrypted, and the readable copy removed.
    let plain = file(&format!("{name}.json"));
    let text = std::fs::read_to_string(&plain).unwrap_or_default();
    serde_json::from_str(text.trim_start_matches('\u{feff}')).unwrap_or_default()
}

/// False if it could not be saved. The earlier copy is still there then.
fn save<T: Serialize>(name: &str, value: &T) -> bool {
    let Some(sealed) = serde_json::to_vec(value).ok().and_then(|b| secret::seal(&folder(), &b)) else { return false };
    let path = file(&format!("{name}.dat"));
    let Ok(new) = prepare(&path, &sealed) else { return false };
    let _ = std::fs::rename(&path, path.with_extension("last"));
    patiently(|| std::fs::rename(&new, &path)).is_ok()
}

/// After the user has deleted something, it must not live on in the earlier copies.
fn drop_copies(name: &str) {
    for copy in &COPIES[1..] {
        let _ = std::fs::remove_file(file(&format!("{name}.{copy}")));
    }
}

fn take_over<T: Serialize>(name: &str, value: &T) {
    let plain = file(&format!("{name}.json"));
    if plain.exists() && save(name, value) {
        let _ = std::fs::remove_file(plain);
    }
}

#[derive(Serialize, Deserialize, Clone, PartialEq)]
#[serde(default)]
pub struct Settings {
    pub accounts: Vec<Account>,
    /// Id of the playlist in use.
    pub active: String,
    pub volume: i32,
    /// The two colours that all others follow from.
    pub background: [u8; 3],
    pub accent: [u8; 3],
    /// How large everything is on a TV, in percent.
    pub size: u32,
    /// How clearly grey texts and lines stand out: see `themes::CONTRASTS`. Of this device alone.
    pub contrast: u8,
    /// How the Android app is used: 0 it finds out, 1 by a remote control, 2 by touch. Of this device alone.
    pub hand: u8,
    /// The same in a window on a computer, where 100 is what the system suggests.
    pub zoom: u32,
    /// Low rows without descriptions.
    pub compact: bool,
    /// Films and series as a list instead of covers.
    pub film_list: bool,
    /// Channels as a TV guide instead of a list.
    pub guide_view: bool,
    /// Name of the last chosen subtitle track, chosen again when a stream has it. Empty means off.
    pub subtitle: Option<String>,
    /// Fetch covers and logos from the servers named in the playlist.
    pub images: bool,
    /// Live TV, movies, series or all.
    pub section: Section,
    /// Share of the window's width used by the video and the TV guide.
    pub side: f32,
    /// Seconds of video fetched ahead. More rides out a slow moment, less starts sooner.
    pub live_buffer: f32,
    pub film_buffer: f32,
    /// How old the playlist and the TV guide may get. 0 means a refresh at every start.
    pub refresh_hours: u32,
    /// Start the next episode when one ends.
    pub next_episode: bool,
    /// Offer to skip the intro.
    pub skip_intro: bool,
    /// Name of the last chosen audio track, like `subtitle`.
    pub audio: Option<String>,
    pub sort: Sort,
    pub descending: bool,
    /// The order of favourite films and series.
    pub loved: crate::order::Loved,
    /// Look for missing covers in public databases, which tells them the names of titles.
    pub find_covers: bool,
    /// Asks the provider what films, series and episodes are about.
    pub descriptions: bool,
    /// The user's own key for TMDB, which knows most. Without it TVmaze and Wikipedia are asked.
    pub tmdb_key: String,
    /// Looks for age ratings in the same places, and at OMDb for the scores at IMDb and Rotten Tomatoes,
    /// which needs a key.
    pub ages: bool,
    pub scores: bool,
    pub omdb_key: String,
    /// The code of the country whose age ratings are shown, or nothing for that of the device.
    pub region: String,
    /// Look for a new version of the app, and install it without asking when the app closes.
    pub update_check: bool,
    pub update_auto: bool,
    /// Channel names without beginnings such as "SE:" and endings such as "| FHD".
    pub tidy_names: bool,
    /// Categories that the provider adds later start out hidden.
    pub hide_new: bool,
    /// The channels watched last stand above the categories of channels.
    pub recent: bool,
    /// Channels have their place in the list as a number in the TV guide. It can be typed.
    pub numbers: bool,
    /// Tell when the playlist has something new that is followed. On this device.
    pub tell_events: bool,
    /// How many minutes early a reminder comes, and whether it also comes while the app is closed. None for
    /// what is usual on such a device. Both are only about this device.
    pub remind_early: u32,
    pub remind_closed: Option<bool>,
    /// The app begins with the channel that was watched last.
    pub start_last: bool,
    /// The screen takes the video's rate, on this device.
    pub match_rate: bool,
    /// Another program that can play titles, on this device.
    pub other_player: String,
    /// Minutes that the TV guide is moved by, where a channel or category has no own.
    pub guide_shift: i32,
    /// Where recordings go. Empty for the usual place.
    pub record_folder: String,
    /// The folder in the network that was used last, and the logins for such ones. They stay on this device.
    pub share_folder: String,
    pub shares: Vec<crate::share::Login>,
    /// The user has removed it here, so the sync does not bring it back.
    pub share_off: bool,
    /// Minutes that a recording goes on after the end of its programme, which is often late.
    pub record_more: u32,
    /// Minutes that a planned one begins before its programme, which is sometimes early.
    pub record_before: u32,
    /// Do not sleep for a day before a planned one, for devices that do not wake up by themselves.
    pub record_awake: bool,
    /// Whether channels can be paused and rewound, for how many minutes, and where that is kept: empty for
    /// this device. All of it is about this device and what it has room for.
    pub rewind: crate::rewind::Mode,
    pub rewind_minutes: u32,
    pub rewind_folder: String,
    /// A name for this device where others may use the same folder. Nothing can be told from it.
    pub device: String,
    /// A PIN as `secret::hide_code` keeps it, or nothing.
    pub pin: String,
    /// The app asks for the PIN when it opens. Otherwise only locked categories do.
    pub lock_app: bool,
    /// As in `Picks`.
    pub shared: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self { accounts: vec![], share_off: false, contrast: 0, active: String::new(), volume: 100, background: THEMES[0].1, accent: THEMES[0].2, size: 80, hand: 0, zoom: 100, compact: false, film_list: false, guide_view: false, subtitle: None, images: true, section: Section::Live, side: 0.42, live_buffer: 2.0, film_buffer: 10.0, refresh_hours: 12, next_episode: false, skip_intro: true, audio: None, sort: Sort::Playlist, descending: false, loved: Default::default(), find_covers: false, descriptions: true, tmdb_key: String::new(), ages: false, scores: false, omdb_key: String::new(), region: String::new(), update_check: true, update_auto: false, tidy_names: false, hide_new: false, recent: false, numbers: false, tell_events: false, remind_early: 0, remind_closed: None, start_last: false, match_rate: false, other_player: String::new(), guide_shift: 0, record_folder: String::new(), share_folder: String::new(), shares: vec![], record_more: 5, record_before: 2, record_awake: false, rewind: Default::default(), rewind_minutes: 30, rewind_folder: String::new(), device: String::new(), pin: String::new(), lock_app: false, shared: false }
    }
}

/// Whether this is a phone or tablet, where a closed app usually tells something. The app says so at the start.
pub static IS_PHONE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

impl Settings {
    pub fn remind_closed(&self) -> bool {
        self.remind_closed.unwrap_or(IS_PHONE.load(std::sync::atomic::Ordering::Relaxed))
    }
}

/// "+1:30", for minutes.
pub fn shift_name(minutes: i32) -> String {
    match minutes {
        0 => "As in the guide".into(),
        m => format!("{}{}:{:02} h", if m < 0 { "−" } else { "+" }, m.abs() / 60, m.abs() % 60),
    }
}

/// How far a TV guide can be moved, in minutes.
pub const SHIFT_STEP: i32 = 30;
pub const SHIFT_MOST: i32 = 14 * 60;

pub const RECORD_MORE: [u32; 6] = [0, 2, 5, 10, 20, 30];
pub const RECORD_BEFORE: [u32; 5] = [0, 1, 2, 5, 10];

/// Only when the user asks.
pub const BY_HAND: u32 = u32::MAX;
pub const REFRESH_HOURS: [u32; 9] = [0, 3, 6, 12, 24, 36, 48, 72, BY_HAND];

pub fn refresh_name(hours: u32) -> String {
    match hours {
        0 => "Every time the app opens".into(),
        BY_HAND => "Only when I press Refresh".into(),
        h => format!("Every {h} hours"),
    }
}

/// Whether something of this age needs a refresh. `starting` is true just after the app has opened.
pub fn refresh_due(hours: u32, age: Option<std::time::Duration>, starting: bool) -> bool {
    match (hours, age) {
        // Nothing has been saved yet, or the clock was changed.
        (_, None) => true,
        (0, _) => starting,
        (BY_HAND, _) => false,
        (h, Some(age)) => age.as_secs() >= h as u64 * 3600,
    }
}

/// How large everything can be drawn in a window, in percent.
pub const ZOOMS: [u32; 8] = [80, 90, 100, 110, 125, 150, 175, 200];

pub const LIVE_BUFFERS: &[f32] = &[0.5, 1.0, 2.0, 5.0, 10.0, 20.0, 30.0];
pub const FILM_BUFFERS: &[f32] = &[5.0, 10.0, 20.0, 30.0, 60.0];

impl Settings {
    /// Recordings go to this folder in the network from now on.
    pub fn use_share(&mut self, visit: &crate::share::Visit) {
        self.shares.retain(|l| l.host != visit.login.host);
        self.shares.push(visit.login.clone());
        self.share_folder = visit.at.to_string_lossy().into();
        self.share_off = false;
        self.record_folder = self.share_folder.clone();
        crate::place::forget();
        self.save();
    }
    /// Forgets the folder in the network with all logins. What was recorded there stays there.
    pub fn forget_shares(&mut self) {
        if self.record_folder == self.share_folder {
            self.record_folder.clear();
        }
        if self.rewind_folder == self.share_folder {
            self.rewind_folder.clear();
        }
        self.share_folder.clear();
        self.share_off = true;
        self.shares.clear();
        crate::place::forget();
        self.save_after_delete();
    }
    /// The next larger buffer, unless it is the largest already. This stream may have more than the settings say.
    pub fn larger_buffer(&self, live: bool, own: Option<f32>) -> Option<f32> {
        let (now, all) = if live { (self.live_buffer, LIVE_BUFFERS) } else { (self.film_buffer, FILM_BUFFERS) };
        all.iter().copied().find(|s| *s > own.unwrap_or(now))
    }
    pub fn load() -> Self {
        let s: Self = load("settings");
        take_over("settings", &s);
        crate::share::know(&s.shares);
        crate::net::call_itself(&s.accounts);
        s
    }
    pub fn save(&self) {
        crate::share::know(&self.shares);
        crate::net::call_itself(&self.accounts);
        save("settings", self);
    }
    pub fn save_after_delete(&self) {
        crate::share::know(&self.shares);
        crate::net::call_itself(&self.accounts);
        if save("settings", self) {
            drop_copies("settings");
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Default, PartialEq, Debug)]
#[serde(default)]
pub struct Watched {
    pub key: String,
    pub title: String,
    pub live: bool,
    /// Where watching stopped and the full length, in milliseconds. Unused for live channels.
    pub position: i64,
    pub length: i64,
    /// Unix time of the last viewing.
    pub last: i64,
    /// Watched to the end at least once. Watching it again does not change that.
    pub done: bool,
}

impl Watched {
    /// Within the last 5%, which is normally the end credits.
    pub fn finished(&self) -> bool {
        self.length > 0 && self.position >= self.length / 100 * 95
    }
    /// Watched to the end, or marked so, and not begun again.
    pub fn seen(&self) -> bool {
        !self.live && (self.finished() || self.done && self.resume().is_none())
    }
    /// Watched to the end at some time, also if it is being watched again now.
    pub fn ever_seen(&self) -> bool {
        !self.live && (self.done || self.finished())
    }
    /// Only marked as watched. It was never played, so it is no part of the watch history.
    pub fn marked(&self) -> bool {
        !self.live && self.done && self.position == 0 && self.length == 0
    }
    /// Where to continue: a few seconds early, to pick up the thread. Live channels never resume.
    pub fn resume(&self) -> Option<i64> {
        (!self.live && !self.finished() && self.position >= 30_000).then(|| self.position - 5_000)
    }
}

/// When what was deleted from the history, by key. Other devices are told, and then it is forgotten.
/// What is missing without being here was lost and not deleted, and comes back.
#[derive(Serialize, Deserialize, Default)]
#[serde(transparent)]
pub struct Gone(pub BTreeMap<String, i64>);

impl Gone {
    pub fn load() -> Self {
        load("gone")
    }
    pub fn save(&self) {
        if save("gone", self) {
            drop_copies("gone");
        }
    }
}

/// What `sync` keeps.
pub fn load_sync<T: DeserializeOwned + Default>() -> T {
    load("sync")
}
/// Recordings are files of this device, so their list stays here too.
pub fn load_recordings() -> Vec<crate::recorder::Recording> {
    load("recordings")
}
pub fn save_recordings(list: &[crate::recorder::Recording]) {
    save("recordings", &list);
}

/// What is planned to be recorded is up to this device, too. Its addresses hold logins, so what the user
/// has taken off the list must not live on in earlier copies.
pub fn load_plans() -> Vec<crate::schedule::Plan> {
    load("plans")
}
pub fn save_plans(list: &[crate::schedule::Plan], deleted: bool) {
    if save("plans", &list) && deleted {
        drop_copies("plans");
    }
}

/// Reminders for while the app is closed. They are made anew from the lists, and a title that was locked
/// since must not live on in earlier copies.
pub fn load_calls() -> Vec<crate::remind::Call> {
    load("calls")
}
pub fn save_calls(list: &[crate::remind::Call]) {
    if save("calls", &list) {
        drop_copies("calls");
    }
}

/// Where the lists were left. Only for this device, and nothing is lost with it.
pub fn load_places<T: DeserializeOwned + Default>() -> T {
    load("places")
}
pub fn save_places<T: Serialize>(value: &T) {
    if save("places", value) {
        drop_copies("places");
    }
}

#[must_use]
pub fn save_sync<T: Serialize>(value: &T) -> bool {
    // It is only a copy of what the other files hold, so older ones are of no use.
    let saved = save("sync", value);
    if saved {
        drop_copies("sync");
    }
    saved
}

/// Below this a title counts as opened by mistake: it does not replace an earlier position.
const GLANCE: i64 = 60_000;

/// Most recently watched first.
#[derive(Serialize, Deserialize, Default)]
#[serde(transparent)]
pub struct History {
    pub entries: Vec<Watched>,
}

impl History {
    pub fn load() -> Self {
        let mut history: Self = load("history");
        history.entries.iter_mut().for_each(|e| e.title = clean(&e.title));
        history
    }
    #[must_use]
    pub fn save(&self) -> bool {
        save("history", self)
    }
    #[must_use]
    pub fn save_after_delete(&self) -> bool {
        let saved = save("history", self);
        if saved {
            drop_copies("history");
        }
        saved
    }
    pub fn get(&self, key: &str) -> Option<&Watched> {
        self.entries.iter().find(|e| e.key == key)
    }
    /// Marks titles, given by key and name, as watched. What is known about them stays.
    pub fn mark(&mut self, titles: &[(String, String)], now: i64) {
        let mut left: HashMap<&str, &str> = titles.iter().map(|(k, t)| (k.as_str(), t.as_str())).collect();
        for e in &mut self.entries {
            if left.remove(e.key.as_str()).is_some() && !e.live {
                (e.done, e.position) = (true, e.length);
            }
        }
        // In the order given, after everything that was really watched.
        for (key, title) in titles {
            if left.remove(key.as_str()).is_some() {
                self.entries.push(Watched { key: key.clone(), title: title.clone(), last: now, done: true, ..Default::default() });
            }
        }
    }
    pub fn unmark(&mut self, titles: &[(String, String)]) {
        let gone: std::collections::HashSet<&str> = titles.iter().map(|(k, _)| k.as_str()).collect();
        self.entries.retain(|e| !gone.contains(e.key.as_str()));
    }
    pub fn record(&mut self, mut entry: Watched) {
        if let Some(old) = self.get(&entry.key) {
            if entry.length == 0 {
                entry.length = old.length;
            }
            if entry.position < GLANCE && !entry.finished() && old.resume().is_some_and(|ms| ms > entry.position) {
                (entry.position, entry.length) = (old.position, old.length);
            }
            entry.done = old.done;
        }
        entry.done |= entry.finished();
        self.entries.retain(|e| e.key != entry.key);
        self.entries.insert(0, entry);
    }
}

#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Favourite {
    pub key: String,
    /// Finds it again if the provider gives it another number.
    pub title: String,
    /// When it became a favourite, if that is known.
    #[serde(skip_serializing_if = "is_zero")]
    pub added: i64,
}

fn is_zero(n: &i64) -> bool {
    *n == 0
}

/// By name of a category the parts of the playlist that something holds for. Live TV, movies and series may each
/// have a category of the same name, and those have nothing to do with each other.
pub type Parts = BTreeMap<String, Vec<Section>>;

pub fn is_in(names: &BTreeSet<String>, parts: &Parts, name: &str, part: Section) -> bool {
    names.contains(name) && parts.get(name).is_none_or(|p| p.contains(&part))
}

/// Notes that it holds in these parts, or that it does not any more.
pub fn put_in(names: &mut BTreeSet<String>, parts: &mut Parts, name: &str, where_to: &[Section], on: bool) {
    let now = Section::PARTS.into_iter().filter(|p| if where_to.contains(p) { on } else { is_in(names, parts, name, *p) }).collect::<Vec<_>>();
    if now.is_empty() {
        names.remove(name);
        parts.remove(name);
    } else {
        // The name alone, which earlier versions read, holds everywhere: they rather show too little than too much.
        names.insert(name.into());
        parts.insert(name.into(), now);
    }
}

/// What the user has picked and arranged in one playlist.
#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Picks {
    /// Keys of titles, in the order shown.
    pub favourites: Vec<Favourite>,
    /// Names of the categories that come first, in this order. The others follow as in the playlist.
    pub order: Vec<String>,
    /// Whether that order is used, or one that the app keeps by itself.
    pub sorted: crate::order::Order,
    /// Names of the categories that are hidden somewhere.
    pub hidden: BTreeSet<String>,
    /// Where each of them is hidden. One that is missing here is hidden everywhere: until version 1.31.0 there was
    /// only the name.
    pub hidden_in: Parts,
    /// By the key of a series that has been started: what is known of its episodes.
    pub series: BTreeMap<String, Known>,
    /// The `shows::RULES` that `series` was made with.
    pub rules: u32,
    /// Series that the user has named or joined.
    pub own: Vec<crate::names::Own>,
    /// The user's own categories.
    pub folders: Vec<Folder>,
    /// By key of a channel how loud it is, in percent.
    pub volumes: BTreeMap<String, i32>,
    /// By key of a channel its name in the TV guide, if the playlist's is not right.
    pub guides: BTreeMap<String, String>,
    /// Minutes that the TV guide is moved by: by key of a channel, and by name of a category.
    pub shifts: BTreeMap<String, i32>,
    pub group_shifts: BTreeMap<String, i32>,
    /// Categories that need the PIN, and where, in the same way.
    pub locked: BTreeSet<String>,
    pub locked_in: Parts,
    /// Every category that was ever in the playlist, to tell when the provider adds one.
    pub known_groups: BTreeSet<String>,
    /// In which parts they were. Empty before version 1.31.0.
    pub known_in: Parts,
    /// `sync` knows what is here. Without it, what is missing was lost with the file, and comes back.
    pub shared: bool,
    pub reminders: Vec<Reminder>,
    /// Films and series that are not to be under Continue, by key, and since when. Watching one
    /// again brings it back.
    pub left: BTreeMap<String, i64>,
    /// Channels that come and go, such as one for each match, are found by words.
    pub follows: Vec<Follow>,
    /// Films and single episodes to watch next, in the order they were added. Each goes by itself when it
    /// has been watched to its end.
    pub next: Vec<Favourite>,
    /// Like `shared`, but for `next`: 1 if `sync` knows it is here. A version before 1.15.0 may have kept
    /// what other devices had there without showing it.
    pub knows: u32,
    /// Series that are gone from the playlist were looked for under every older name that they can have had. This
    /// tells which ones, and by which rules, because it takes a slow TV long.
    pub looked_for: u64,
}

/// Every live channel with all of these words in its name is among the favourites.
#[derive(Serialize, Deserialize, Default, Clone, PartialEq, Eq, PartialOrd, Ord, Debug)]
#[serde(default)]
pub struct Follow {
    /// In small letters and in the order of the alphabet, so that the same ones are not there twice.
    pub words: Vec<String>,
    /// Only in the category of this name, or in all if empty.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub group: String,
}

impl Follow {
    pub fn new(text: &str, group: &str) -> Self {
        let mut words = crate::data::words(text);
        words.sort();
        words.dedup();
        Self { words, group: group.into() }
    }

    /// A single letter would be in almost every name.
    pub fn is_enough(&self) -> bool {
        self.words.iter().any(|w| w.chars().count() > 1)
    }

    /// "“league + sport”"
    pub fn name(&self) -> String {
        format!("“{}”", self.words.join(" + "))
    }

    /// The same with its category, if it is only for one.
    pub fn text(&self) -> String {
        if self.group.is_empty() { self.name() } else { format!("{} in {}", self.name(), self.group) }
    }
}

/// A category that the user has made.
#[derive(Serialize, Deserialize, Default, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Folder {
    pub name: String,
    pub titles: Vec<Favourite>,
    /// Whether it is among the channels, the films or the series. In several of them it is a category of
    /// its own in each, which only shares the name. Empty if that is not known: then it is in all.
    pub homes: Vec<crate::data::Section>,
}

/// A programme that the user wants to be told about.
#[derive(Serialize, Deserialize, Default, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Reminder {
    /// Key of the channel, and its name.
    pub key: String,
    pub channel: String,
    pub title: String,
    pub start: i64,
}

/// The episodes of a series, to tell when it goes on.
#[derive(Serialize, Deserialize, Default, Clone)]
#[serde(default)]
pub struct Known {
    /// Every episode that was ever in the playlist. One that is gone for a while is not new again.
    pub episodes: BTreeSet<String>,
    /// Those that came with a refresh.
    pub new: BTreeSet<String>,
    /// Those of them that have not been on screen in the list of episodes.
    pub unseen: BTreeSet<String>,
}

impl Known {
    /// Takes in what is known of another series that is part of this one now.
    pub fn add(&mut self, other: Known) {
        self.episodes.extend(other.episodes);
        self.new.extend(other.new);
        self.unseen.extend(other.unseen);
    }

    /// Takes in the episodes of a newer playlist. Returns whether there was a new one.
    pub fn meet(&mut self, now: impl Iterator<Item = String>) -> bool {
        let new: Vec<String> = now.filter(|id| !self.episodes.contains(id)).collect();
        self.episodes.extend(new.iter().cloned());
        let any = !new.is_empty();
        self.unseen.extend(new.iter().cloned());
        self.new.extend(new);
        any
    }
}

impl Picks {
    pub fn has(&self, key: &str) -> bool {
        self.favourites.iter().any(|f| f.key == key)
    }

    pub fn toggle(&mut self, key: &str, title: &str) {
        match self.favourites.iter().position(|f| f.key == key) {
            Some(n) => drop(self.favourites.remove(n)),
            None => self.favourites.push(Favourite { key: key.into(), title: title.into(), added: crate::now() }),
        }
    }

    /// Moves a favourite to just before or after another one.
    pub fn move_favourite(&mut self, key: &str, beside: &str) {
        let at = |list: &[Favourite], k: &str| list.iter().position(|f| f.key == k);
        if let (Some(from), Some(to)) = (at(&self.favourites, key), at(&self.favourites, beside)) {
            let key = self.favourites.remove(from);
            self.favourites.insert(to, key);
        }
    }

    /// The numbers of `names` in the user's order.
    pub fn arrange<'a>(&self, names: impl Iterator<Item = &'a str>) -> Vec<usize> {
        let place: HashMap<&str, usize> = self.order.iter().enumerate().map(|(n, name)| (name.as_str(), n)).collect();
        let mut all: Vec<(usize, usize)> = names.enumerate().map(|(n, name)| (place.get(name).copied().unwrap_or(usize::MAX), n)).collect();
        all.sort();
        all.into_iter().map(|(_, n)| n).collect()
    }

    /// Moves a category to place `to` of `names`, which are all categories as they are arranged now.
    pub fn move_category(&mut self, names: &[&str], from: usize, to: usize) {
        let mut names: Vec<String> = names.iter().map(|n| n.to_string()).collect();
        let to = to.min(names.len() - 1);
        let name = names.remove(from);
        names.insert(to, name);
        // From an order that the app kept by itself, all stay where they are but the moved one.
        if self.sorted != crate::order::Order::Own {
            (self.sorted, self.order) = (crate::order::Order::Own, names);
            return;
        }
        // Only as many as needed, so that new categories keep the playlist's order.
        let placed = names.iter().rposition(|n| self.order.contains(n)).map_or(0, |n| n + 1);
        names.truncate(placed.max(to + 1));
        self.order = names;
    }
}

fn clean(title: &str) -> String {
    crate::data::without_codes(title).into_owned()
}

/// By playlist id.
#[derive(Serialize, Deserialize, Default)]
#[serde(transparent)]
pub struct AllPicks(pub HashMap<String, Picks>);

impl AllPicks {
    pub fn load() -> Self {
        let mut all: Self = load("picks");
        // Written as in the playlist, which is read without them now.
        for p in all.0.values_mut() {
            p.favourites.iter_mut().for_each(|f| f.title = clean(&f.title));
            p.order.iter_mut().for_each(|n| *n = clean(n));
            p.hidden = p.hidden.iter().map(|n| clean(n)).collect();
        }
        all
    }
    #[must_use]
    pub fn save(&self) -> bool {
        save("picks", self)
    }
}

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(default)]
pub struct Saved {
    pub key: String,
    pub path: PathBuf,
    pub done: bool,
}

#[derive(Serialize, Deserialize, Default)]
#[serde(transparent)]
pub struct Downloads {
    pub files: Vec<Saved>,
}

impl Downloads {
    pub fn load() -> Self {
        load("downloads")
    }
    pub fn save(&self) {
        save("downloads", self);
    }
    pub fn get(&self, key: &str) -> Option<&Saved> {
        self.files.iter().find(|f| f.key == key && f.path.exists())
    }
    pub fn set(&mut self, key: &str, path: &Path, done: bool) {
        self.files.retain(|f| f.key != key);
        self.files.push(Saved { key: key.into(), path: path.into(), done });
        self.save();
    }
}
