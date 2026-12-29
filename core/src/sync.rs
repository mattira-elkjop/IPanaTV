//! What the user has done, shared between devices or kept in a backup file: the watch history,
//! favourites, categories and settings. It is encrypted with the user's password before it leaves
//! the device.
//!
//! Everything is a cell with the time of its last change. Joining takes the newer cell of each, so
//! devices can meet in any order and as often as they like, and none overwrites what another has done.
//! A deletion is a cell too: what is merely missing somewhere was lost there, and comes back.
use crate::accounts::Account;
use crate::drive::{Drive, SignIn, Step};
use crate::library::Library;
use crate::store::{self, Favourite, Folder, Picks, Settings, Watched};
use crate::{now, secret};
use flate2::{Compression, read::ZlibDecoder, write::ZlibEncoder};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// A value as JSON, or nothing if it was deleted, and when that was so.
#[derive(Serialize, Deserialize, Clone, Default, PartialEq, Debug)]
#[serde(default)]
pub struct Cell {
    v: String,
    t: i64,
}

type Cells = BTreeMap<String, Cell>;

/// The time of what was there before it was ever shared. Anything shared counts as newer.
const BEFORE: i64 = 1;
/// So long a deletion is remembered.
const REMEMBER: i64 = 400 * 86_400;
/// How often devices look for what others have done, while the app is open.
const EVERY: Duration = Duration::from_secs(600);
/// So soon after something was watched, others are told.
const SOON: Duration = Duration::from_secs(4);

/// One playlist, recognised by `Account::who`.
#[derive(Serialize, Deserialize, Clone, Default, PartialEq, Debug)]
#[serde(default)]
struct List {
    /// The user's name for it.
    name: String,
    /// An `Account`, only if the user wants logins to be included.
    login: Cell,
    cells: Cells,
}

#[derive(Serialize, Deserialize, Clone, Default, PartialEq, Debug)]
#[serde(default)]
pub struct Bundle {
    lists: BTreeMap<String, List>,
    settings: Cells,
}

/// What came in and has changed something here.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Change {
    /// History, favourites or categories.
    pub lists: bool,
    pub settings: bool,
    /// A playlist was added, or got another login.
    pub accounts: bool,
}

impl Change {
    pub fn any(self) -> bool {
        self != Self::default()
    }
}

fn json<T: Serialize>(value: &T) -> String {
    serde_json::to_string(value).unwrap_or_default()
}

fn read<T: DeserializeOwned>(text: &str) -> Option<T> {
    serde_json::from_str(text).ok()
}

/// Settings that suit every device. Sizes, layouts and buffers belong to the one they were chosen on,
/// and so does the PIN and whatever asks other services.
const SHARED: [&str; 15] = ["background", "accent", "subtitle", "audio", "images", "refresh_hours", "next_episode", "skip_intro", "sort", "descending", "descriptions", "tidy_names", "hide_new", "recent", "guide_shift"];

fn settings_of(s: &Settings) -> BTreeMap<String, String> {
    let all = serde_json::to_value(s).unwrap_or_default();
    SHARED.iter().map(|name| (name.to_string(), all[*name].to_string())).collect()
}

/// What the user has arranged in a playlist, one value for each thing. The playlist's id differs
/// between devices, so keys are without it.
fn picks_of(id: &str, p: &Picks) -> BTreeMap<String, String> {
    let own = format!("{id}/");
    let bare = |key: &str| key.strip_prefix(&own).map(str::to_string);
    let inside = |text: String| text.replace(&format!("\"{own}"), "\"~/");
    let mut out = BTreeMap::new();
    let mut put = |kind: &str, key: &str, value: String| drop(out.insert(format!("{kind}/{key}"), value));
    let keys: Vec<String> = p.favourites.iter().filter_map(|f| bare(&f.key)).collect();
    p.favourites.iter().filter_map(|f| Some((bare(&f.key)?, f))).for_each(|(k, f)| put("fav", &k, json(&f.title)));
    p.folders.iter().for_each(|f| put("own", &f.name, inside(json(&f.titles))));
    p.hidden.iter().for_each(|n| put("hide", n, "1".into()));
    p.locked.iter().for_each(|n| put("lock", n, "1".into()));
    p.own.iter().filter_map(|o| Some((bare(&o.show)?, o))).for_each(|(k, o)| put("name", &k, inside(json(o))));
    p.volumes.iter().filter_map(|(k, v)| Some((bare(k)?, v))).for_each(|(k, v)| put("volume", &k, json(v)));
    p.guides.iter().filter_map(|(k, v)| Some((bare(k)?, v))).for_each(|(k, v)| put("guide", &k, json(v)));
    p.shifts.iter().filter_map(|(k, v)| Some((bare(k)?, v))).for_each(|(k, v)| put("shift", &k, json(v)));
    p.group_shifts.iter().for_each(|(k, v)| put("shifts", k, json(v)));
    p.left.iter().filter_map(|(k, v)| Some((bare(k)?, v))).for_each(|(k, v)| put("left", &k, json(v)));
    // What is as it was from the beginning says nothing.
    if !keys.is_empty() {
        put("order", "favourites", json(&keys));
    }
    if !p.folders.is_empty() {
        put("order", "own", json(&p.folders.iter().map(|f| &f.name).collect::<Vec<_>>()));
    }
    if !p.order.is_empty() {
        put("order", "groups", json(&p.order));
    }
    if p.sorted != Default::default() {
        put("order", "sorted", json(&p.sorted));
    }
    out
}

/// Puts the cells into what the user has arranged here.
fn put_picks(id: &str, cells: &Cells, p: &mut Picks) {
    let own = format!("{id}/");
    let of = |kind: &str| cells.iter().filter(|(_, c)| !c.v.is_empty()).filter_map(|(k, c)| Some((k.strip_prefix(kind)?.strip_prefix('/')?.to_string(), c.v.replace("\"~/", &format!("\"{own}"))))).collect::<Vec<_>>();
    let order = |name: &str| cells.get(&format!("order/{name}")).map_or("", |c| &c.v);
    let sorted = |names: Vec<String>| names.into_iter().enumerate().map(|(n, k)| (k, n)).collect::<BTreeMap<_, _>>();
    let place = sorted(read(order("favourites")).unwrap_or_default());
    let mut favourites = of("fav");
    favourites.sort_by_key(|(k, _)| place.get(k).copied().unwrap_or(usize::MAX));
    p.favourites = favourites.into_iter().map(|(k, v)| Favourite { key: format!("{own}{k}"), title: read(&v).unwrap_or_default() }).collect();
    let place = sorted(read(order("own")).unwrap_or_default());
    let mut folders = of("own");
    folders.sort_by_key(|(k, _)| place.get(k).copied().unwrap_or(usize::MAX));
    p.folders = folders.into_iter().map(|(name, v)| Folder { name, titles: read(&v).unwrap_or_default() }).collect();
    p.hidden = of("hide").into_iter().map(|(k, _)| k).collect();
    p.locked = of("lock").into_iter().map(|(k, _)| k).collect();
    p.own = of("name").into_iter().filter_map(|(_, v)| read(&v)).collect();
    p.volumes = of("volume").into_iter().filter_map(|(k, v)| Some((format!("{own}{k}"), read(&v)?))).collect();
    p.guides = of("guide").into_iter().filter_map(|(k, v)| Some((format!("{own}{k}"), read(&v)?))).collect();
    p.shifts = of("shift").into_iter().filter_map(|(k, v)| Some((format!("{own}{k}"), read(&v)?))).collect();
    p.group_shifts = of("shifts").into_iter().filter_map(|(k, v)| Some((k, read(&v)?))).collect();
    p.left = of("left").into_iter().filter_map(|(k, v)| Some((format!("{own}{k}"), read(&v)?))).collect();
    p.order = read(order("groups")).unwrap_or_default();
    p.sorted = read(order("sorted")).unwrap_or_default();
}

/// Writes what is there now into the cells. What has changed gets the time `at`.
fn note_all(cells: &mut Cells, now: BTreeMap<String, String>, at: i64, mine: impl Fn(&str) -> bool) -> bool {
    let mut changed = false;
    for (key, cell) in cells.iter_mut() {
        if mine(key) && !cell.v.is_empty() && !now.contains_key(key) {
            (*cell, changed) = (Cell { v: String::new(), t: at.max(cell.t + 1) }, true);
        }
    }
    for (key, v) in now {
        let cell = cells.entry(key).or_default();
        if cell.v != v {
            (*cell, changed) = (Cell { v, t: at.max(cell.t + 1) }, true);
        }
    }
    changed
}

/// The newer of two. Both devices come to the same result, whichever asks first.
fn newer(mine: &Cell, theirs: &Cell) -> Cell {
    // What a device had before it was shared is not undone by an old deletion elsewhere.
    match (mine, theirs) {
        (a, b) | (b, a) if a.t == BEFORE && !a.v.is_empty() && b.v.is_empty() && b.t > BEFORE => return Cell { v: a.v.clone(), t: b.t + 1 },
        _ => {}
    }
    if (mine.t, &mine.v) >= (theirs.t, &theirs.v) { mine.clone() } else { theirs.clone() }
}

fn join_cells(mine: &mut Cells, theirs: &Cells) {
    for (key, cell) in theirs {
        let Some(own) = mine.get_mut(key) else {
            mine.insert(key.clone(), cell.clone());
            continue;
        };
        if own == cell {
            continue;
        }
        let (mut best, both) = (newer(own, cell), !own.v.is_empty() && !cell.v.is_empty());
        // Watched to the end on one device stays so, also if another one is at the beginning again.
        if key.starts_with("seen/") && both && let (Some(a), Some(b), Some(mut e)) = (read::<Watched>(&own.v), read::<Watched>(&cell.v), read::<Watched>(&best.v)) {
            e.done = a.done || b.done;
            best.v = json(&e);
        }
        *own = best;
    }
}

impl Bundle {
    /// Writes down what has changed on this device since the last time. True if something has.
    pub fn note(&mut self, lib: &Library, logins: bool) -> bool {
        let time = now();
        let first = if self.settings.is_empty() { BEFORE } else { time };
        let mut changed = false;
        // Settings that were lost with their file are no choice of the user's.
        if lib.settings.shared || self.settings.is_empty() {
            changed = note_all(&mut self.settings, settings_of(&lib.settings), first, |_| true);
        }
        for account in &lib.settings.accounts {
            let id = &account.id;
            let list = self.lists.entry(account.who()).or_default();
            if list.name.is_empty() {
                list.name = account.title().to_string();
            }
            let login = if logins { json(&Account { id: String::new(), expires: None, ..account.clone() }) } else { list.login.v.clone() };
            if list.login.v != login {
                (list.login, changed) = (Cell { v: login, t: time }, true);
            }
            let first = if list.cells.is_empty() { BEFORE } else { time };
            // The same for favourites and categories: then nothing counts as taken away.
            let (picks, shared) = lib.picks.0.get(id).map(|p| (picks_of(id, p), p.shared)).unwrap_or_default();
            changed |= note_all(&mut list.cells, picks, first, |k| shared && !k.starts_with("seen/"));
            let own = format!("{id}/");
            for e in &lib.history.entries {
                let Some(key) = e.key.strip_prefix(&own) else { continue };
                let v = json(&Watched { key: String::new(), ..e.clone() });
                let cell = list.cells.entry(format!("seen/{key}")).or_default();
                if cell.v != v {
                    // When it was watched counts, not when this device could tell.
                    let t = if e.last > cell.t { e.last.min(time) } else { time };
                    (*cell, changed) = (Cell { v, t: t.max(cell.t + 1) }, true);
                }
            }
            for (key, at) in &lib.gone.0 {
                let Some(cell) = key.strip_prefix(&own).and_then(|k| list.cells.get_mut(&format!("seen/{k}"))) else { continue };
                if !cell.v.is_empty() && lib.history.get(key).is_none() {
                    (*cell, changed) = (Cell { v: String::new(), t: (*at).max(cell.t + 1) }, true);
                }
            }
        }
        changed
    }

    /// Takes in what another device has written.
    pub fn join(&mut self, other: &Bundle) {
        join_cells(&mut self.settings, &other.settings);
        for (who, theirs) in &other.lists {
            let mine = self.lists.entry(who.clone()).or_default();
            // Any will do, if all devices come to the same one.
            if mine.name.is_empty() || !theirs.name.is_empty() && theirs.name < mine.name {
                mine.name = theirs.name.clone();
            }
            mine.login = newer(&mine.login, &theirs.login);
            join_cells(&mut mine.cells, &theirs.cells);
        }
    }

    /// Call it when something has been shared: from now on it is no longer from before. Also forgets
    /// what was deleted long ago, and times of a clock that is wrong.
    fn settle(&mut self) {
        let time = now();
        let each = |c: &mut Cells| {
            c.values_mut().for_each(|c| c.t = if c.t == BEFORE { time } else { c.t.min(time + 86_400) });
            c.retain(|_, c| !c.v.is_empty() || c.t > time - REMEMBER);
        };
        each(&mut self.settings);
        self.lists.values_mut().for_each(|l| each(&mut l.cells));
    }

    /// Puts everything into what this device has. `add` tells for a playlist that is not here
    /// whether it may be added with its login.
    pub fn put(&self, lib: &mut Library, add: impl Fn(&str) -> bool) -> Change {
        let mut change = Change::default();
        for (who, list) in &self.lists {
            let login = || read::<Account>(&list.login.v).filter(|_| add(who));
            match lib.settings.accounts.iter().position(|a| a.who() == *who) {
                None => {
                    // Only what would also be accepted when it is typed.
                    if let Some(mut a) = login().filter(|a| crate::data::is_web_link(&a.link)) {
                        a.id = Account::new(a.kind).id;
                        while lib.settings.accounts.iter().any(|o| o.id == a.id) {
                            a.id = Account::new(a.kind).id;
                        }
                        lib.settings.accounts.push(a);
                        change.accounts = true;
                    }
                }
                Some(n) => {
                    if let Some(new) = login() {
                        let old = &mut lib.settings.accounts[n];
                        let new = Account { id: old.id.clone(), expires: old.expires, ..new };
                        if *old != new {
                            (*old, change.accounts) = (new, true);
                        }
                    }
                }
            }
        }
        let mut all = serde_json::to_value(&lib.settings).unwrap_or_default();
        for name in SHARED {
            if let Some(v) = self.settings.get(name).filter(|c| !c.v.is_empty()).and_then(|c| read::<Value>(&c.v)) {
                change.settings |= all[name] != v;
                all[name] = v;
            }
        }
        if change.settings {
            match serde_json::from_value::<Settings>(all) {
                Ok(s) => lib.settings = s,
                Err(_) => change.settings = false,
            }
        }
        if change.settings || change.accounts {
            lib.settings.save();
        }
        let (mut watched, mut deleted, mut picked) = (false, false, false);
        for a in lib.settings.accounts.clone() {
            let Some(list) = self.lists.get(&a.who()) else { continue };
            let alive: BTreeMap<String, String> = list.cells.iter().filter(|(k, c)| !k.starts_with("seen/") && !c.v.is_empty()).map(|(k, c)| (k.clone(), c.v.clone())).collect();
            if alive != lib.picks.0.get(&a.id).map(|p| picks_of(&a.id, p)).unwrap_or_default() {
                put_picks(&a.id, &list.cells, lib.picks.0.entry(a.id.clone()).or_default());
                picked = true;
            }
            let own = format!("{}/", a.id);
            let mut here: BTreeMap<String, usize> = lib.history.entries.iter().enumerate().filter_map(|(n, e)| Some((e.key.strip_prefix(&own)?.to_string(), n))).collect();
            let mut dead = HashSet::new();
            for (key, cell) in &list.cells {
                let Some(key) = key.strip_prefix("seen/") else { continue };
                let at = here.remove(key);
                if cell.v.is_empty() {
                    // Something that was watched after the deletion stays.
                    dead.extend(at.filter(|n| lib.history.entries[*n].last <= cell.t));
                    continue;
                }
                let Some(e) = read::<Watched>(&cell.v) else { continue };
                let e = Watched { key: format!("{own}{key}"), ..e };
                match at {
                    Some(n) if lib.history.entries[n] == e => continue,
                    Some(n) => lib.history.entries[n] = e,
                    None => lib.history.entries.push(e),
                }
                watched = true;
            }
            if !dead.is_empty() {
                let mut n = 0..;
                lib.history.entries.retain(|_| !dead.contains(&n.next().unwrap_or(0)));
                deleted = true;
            }
        }
        if watched || deleted {
            lib.history.entries.sort_by_key(|e| std::cmp::Reverse(e.last));
            if deleted { lib.save_history_after_delete() } else { lib.save_history() }
        }
        if picked {
            lib.save_picks();
        }
        change.lists = watched || deleted || picked;
        change
    }

    fn seal(&self, password: &str) -> Option<Vec<u8>> {
        let mut z = ZlibEncoder::new(vec![], Compression::default());
        z.write_all(&serde_json::to_vec(self).ok()?).ok()?;
        secret::seal_with(password, &z.finish().ok()?)
    }

    fn open(password: &str, bytes: &[u8]) -> Result<Self, String> {
        if !secret::is_shared(bytes) {
            return Err("This is not a backup of IPanaTV".into());
        }
        let packed = secret::open_with(password, bytes).ok_or("The password does not fit, or the file is damaged")?;
        let mut text = vec![];
        let read = ZlibDecoder::new(&packed[..]).read_to_end(&mut text).ok();
        read.and_then(|_| serde_json::from_slice(&text).ok()).ok_or("The backup is from a newer version of the app".into())
    }
}

/// Shorter ones are too easy to guess for a file that lies in a cloud.
pub const SHORTEST: usize = 8;

/// Everything as a file that opens with the password. `logins` includes the playlists' addresses and logins.
pub fn backup(lib: &Library, password: &str, logins: bool) -> Result<Vec<u8>, String> {
    if password.chars().count() < SHORTEST {
        return Err(format!("The password needs at least {SHORTEST} characters"));
    }
    let mut all = Bundle::default();
    all.note(lib, logins);
    all.settle();
    all.seal(password).ok_or("It could not be encrypted".into())
}

/// Brings back what is in a backup. It only adds: what has been watched since stays as it is.
/// Returns what has changed, and the names of playlists that are not here and came without a login.
pub fn restore(lib: &mut Library, password: &str, bytes: &[u8]) -> Result<(Change, Vec<String>), String> {
    let mut saved = Bundle::open(password, bytes)?;
    let mut mine = Bundle::default();
    mine.note(lib, false);
    // A backup knows nothing of later deletions, and brings none.
    saved.settings.retain(|_, c| !c.v.is_empty());
    saved.lists.values_mut().for_each(|l| l.cells.retain(|_, c| !c.v.is_empty()));
    mine.join(&saved);
    let change = mine.put(lib, |_| true);
    let missing = mine.lists.iter().filter(|(who, _)| !lib.settings.accounts.iter().any(|a| a.who() == **who)).map(|(_, l)| l.name.clone()).collect();
    Ok((change, missing))
}

#[derive(Serialize, Deserialize, Clone, Default, PartialEq, Debug)]
pub enum Place {
    #[default]
    Off,
    /// A folder that a program of the user's keeps the same on several devices.
    Folder(PathBuf),
    Drive,
}

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(default)]
struct State {
    place: Place,
    password: String,
    logins: bool,
    /// The lasting access to the Drive.
    access: String,
    bundle: Bundle,
    /// Something here has not been shared yet.
    unsent: bool,
    /// Replaces what is there without reading it, because the password was forgotten.
    anew: bool,
    /// When it last worked.
    last: i64,
    /// Playlists that were here, and those that were removed here and must not come back.
    here: BTreeSet<String>,
    removed: BTreeSet<String>,
}

/// Keeps this device in step with the user's others.
#[derive(Default)]
pub struct Sync {
    state: State,
    running: Option<mpsc::Receiver<Result<Bundle, String>>>,
    signing: Option<SignIn>,
    next: Option<Instant>,
    problem: String,
}

impl Sync {
    pub fn load() -> Self {
        Self { state: store::load_sync(), next: Some(Instant::now()), ..Default::default() }
    }

    pub fn on(&self) -> bool {
        self.state.place != Place::Off && !self.state.password.is_empty()
    }
    pub fn place(&self) -> &Place {
        &self.state.place
    }
    pub fn logins(&self) -> bool {
        self.state.logins
    }
    /// Whether the playlists' logins go along. Without them, those that were shared are taken out.
    pub fn set_logins(&mut self, on: bool) {
        let s = &mut self.state;
        s.logins = on;
        if !on {
            s.bundle.lists.values_mut().filter(|l| !l.login.v.is_empty()).for_each(|l| l.login = Cell { v: String::new(), t: now() });
        }
        s.unsent = true;
        self.next = Some(Instant::now());
        self.save();
    }
    pub fn busy(&self) -> bool {
        self.running.is_some()
    }
    pub fn problem(&self) -> &str {
        &self.problem
    }
    /// The user is signed in to the Drive.
    pub fn signed_in(&self) -> bool {
        !self.state.access.is_empty()
    }

    /// What to say about it.
    pub fn status(&self) -> String {
        match () {
            _ if !self.on() => "Off".into(),
            _ if self.busy() => "Syncing…".into(),
            _ if !self.problem.is_empty() => format!("{}. It is tried again later", self.problem),
            _ if self.state.last == 0 => "Not synced yet".into(),
            _ => format!("Synced {}", crate::when(self.state.last, "%a %d %b, %H:%M")),
        }
    }

    fn save(&mut self) {
        if !store::save_sync(&self.state) {
            self.problem = "It could not be saved on this device".into();
        }
    }

    /// Begins the sign-in to the Drive. Look at `signing` from time to time.
    pub fn sign_in(&mut self, wake: impl Fn() + Send + 'static) {
        self.signing = Some(SignIn::begin(wake));
    }
    pub fn stop_signing(&mut self) {
        self.signing = None;
    }
    pub fn signing(&mut self) -> Option<Step> {
        let step = self.signing.as_ref()?.step();
        if let Step::Done(access) = &step {
            self.state.access = access.clone();
            self.signing = None;
            self.problem.clear();
            self.next = Some(Instant::now());
            self.save();
        }
        Some(step)
    }

    /// Turns it on, with a place and a password that is the same on all devices.
    pub fn turn_on(&mut self, lib: &mut Library, place: Place, password: &str, logins: bool) -> Result<(), String> {
        if password.chars().count() < SHORTEST {
            return Err(format!("The password needs at least {SHORTEST} characters"));
        }
        if let Place::Folder(f) = &place && !f.is_dir() {
            return Err("There is no such folder".into());
        }
        if place == Place::Drive && !self.signed_in() {
            return Err("Sign in to Google first".into());
        }
        // Another place may know nothing of this device yet, so that it is a new beginning there.
        if place != self.state.place {
            self.state.bundle = Bundle::default();
        }
        let s = &mut self.state;
        (s.place, s.password, s.logins, s.last, s.unsent) = (place, password.into(), logins, 0, true);
        (self.running, self.next) = (None, Some(Instant::now()));
        self.problem.clear();
        lib.sharing = true;
        self.save();
        Ok(())
    }

    /// Turns it off here. What is in the Drive or folder stays for the other devices.
    /// The access to a Drive is deleted here, but not given back to Google: the user's other devices
    /// share that permission, and would be signed out too.
    pub fn turn_off(&mut self, lib: &mut Library) {
        *self = Self::default();
        lib.sharing = false;
        lib.gone.0.clear();
        lib.gone.save();
        self.save();
    }

    /// Something worth telling the others has happened, such as the end of a film.
    pub fn soon(&mut self) {
        if self.on() {
            self.next = Some(Instant::now() + SOON);
        }
    }

    pub fn due(&self) -> bool {
        self.on() && !self.busy() && self.next.is_none_or(|t| Instant::now() >= t)
    }

    /// Replaces what is in the Drive or folder with what this device knows, under this password. The
    /// other devices need it too then, and bring in what only they know.
    pub fn begin_anew(&mut self, password: &str) -> Result<(), String> {
        if password.chars().count() < SHORTEST {
            return Err(format!("The password needs at least {SHORTEST} characters"));
        }
        (self.state.password, self.state.anew, self.state.unsent) = (password.into(), true, true);
        (self.running, self.next) = (None, Some(Instant::now()));
        self.problem.clear();
        self.save();
        Ok(())
    }

    fn note(&mut self, lib: &mut Library) {
        let here: BTreeSet<String> = lib.settings.accounts.iter().map(Account::who).collect();
        let s = &mut self.state;
        // Playlists that were lost with the settings were not removed by anybody.
        if lib.settings.shared {
            s.removed.extend(s.here.difference(&here).cloned());
        }
        s.removed.retain(|w| !here.contains(w));
        s.here = here;
        let first = s.bundle.settings.is_empty();
        let new: Vec<String> = lib.settings.accounts.iter().filter(|a| s.bundle.lists.get(&a.who()).is_none_or(|l| l.cells.is_empty())).map(|a| a.id.clone()).collect();
        s.unsent |= s.bundle.note(lib, s.logins);
        known(lib, first, |id| new.iter().any(|n| n == id));
        if store::save_sync(&self.state) && !lib.gone.0.is_empty() {
            // They are cells now.
            lib.gone.0.clear();
            lib.gone.save();
        }
    }

    /// Starts to share, on a thread of its own. `wake` is called when `take` has something to do.
    pub fn start(&mut self, lib: &mut Library, wake: impl Fn() + Send + 'static) {
        if !self.on() || self.busy() {
            return;
        }
        self.next = Some(Instant::now() + EVERY);
        self.note(lib);
        let (send, running) = mpsc::channel();
        self.running = Some(running);
        let s = self.state.clone();
        std::thread::spawn(move || {
            let _ = send.send(exchange(&s.place, &s.password, &s.access, s.anew, s.bundle));
            wake();
        });
    }

    /// Takes in what has come from the others.
    pub fn take(&mut self, lib: &mut Library) -> Change {
        let Some(result) = self.running.as_ref().and_then(|r| r.try_recv().ok()) else { return Change::default() };
        self.finish(lib, result)
    }

    fn finish(&mut self, lib: &mut Library, result: Result<Bundle, String>) -> Change {
        self.running = None;
        match result {
            Err(e) => {
                self.problem = e;
                Change::default()
            }
            Ok(theirs) => {
                self.problem.clear();
                // What was done here meanwhile is newer.
                self.state.unsent = false;
                self.note(lib);
                self.state.bundle.join(&theirs);
                let s = &self.state;
                let change = s.bundle.put(lib, |who| s.logins && !s.removed.contains(who));
                self.state.here = lib.settings.accounts.iter().map(Account::who).collect();
                known(lib, true, |_| true);
                self.state.last = now();
                self.state.anew = false;
                self.save();
                change
            }
        }
    }

    /// Shares what is new before the app closes, for as long as `most` at the longest.
    pub fn last_call(&mut self, lib: &mut Library, most: Duration) {
        let until = Instant::now() + most;
        for _ in 0..2 {
            if let Some(result) = self.running.as_ref().and_then(|r| r.recv_timeout(until.saturating_duration_since(Instant::now())).ok()) {
                self.finish(lib, result);
            }
            if !self.on() || self.busy() {
                return;
            }
            self.note(lib);
            if !self.state.unsent {
                return;
            }
            self.start(lib, || ());
        }
    }
}

/// Marks that these are known to the sync from now on.
fn known(lib: &mut Library, settings: bool, picks: impl Fn(&str) -> bool) {
    if settings && !lib.settings.shared {
        lib.settings.shared = true;
        lib.settings.save();
    }
    let mut changed = false;
    for a in lib.settings.accounts.iter().filter(|a| picks(&a.id)) {
        let p = lib.picks.0.entry(a.id.clone()).or_default();
        changed |= !std::mem::replace(&mut p.shared, true);
    }
    if changed {
        lib.save_picks();
    }
}

/// Reads what the others have written, joins it with this device's, and writes that if it is more.
/// What can't be opened is never overwritten.
fn exchange(place: &Place, password: &str, access: &str, anew: bool, mut mine: Bundle) -> Result<Bundle, String> {
    let mut there = vec![];
    let drive = if *place == Place::Drive { Some(Drive::open(access)?) } else { None };
    let mut names = vec![];
    match (place, &drive) {
        (Place::Folder(folder), _) => {
            let own = folder.join(FILE);
            for file in shared_files(folder)?.into_iter().filter(|_| !anew) {
                let read = store::read(&file).map_err(|_| "The shared file could not be read".to_string()).and_then(|b| Bundle::open(password, &b));
                match read {
                    Ok(b) if file == own => there.insert(0, b),
                    Ok(b) => there.push(b),
                    Err(e) if file == own => return Err(e),
                    // Some other copy that nobody needs.
                    Err(_) => {}
                }
            }
        }
        (_, Some(d)) => {
            names = d.files()?;
            for id in names.iter().filter(|_| !anew) {
                there.push(Bundle::open(password, &d.read(id)?)?);
            }
        }
        _ => return Err("There is no place to sync with".into()),
    }
    for other in &there {
        mine.join(other);
    }
    mine.settle();
    // One file that says it all is enough.
    let one = match place {
        // Copies may stay beside it.
        Place::Folder(f) => !there.is_empty() && f.join(FILE).is_file(),
        _ => there.len() == 1,
    };
    if !one || there[0] != mine {
        let bytes = mine.seal(password).ok_or("It could not be encrypted")?;
        match (place, &drive) {
            (Place::Folder(folder), _) => store::write(&folder.join(FILE), &bytes).map_err(|_| "The shared file could not be written")?,
            (_, Some(d)) => {
                d.write(names.first().map(String::as_str), &bytes)?;
                // All that they held is in the first one now.
                for id in names.iter().skip(1) {
                    let _ = d.delete(id);
                }
            }
            _ => {}
        }
    }
    Ok(mine)
}

pub const FILE: &str = "IPanaTV.sync";

/// The shared file, and copies that a cloud program has made when two devices wrote at once.
fn shared_files(folder: &Path) -> Result<Vec<PathBuf>, String> {
    let list = std::fs::read_dir(folder).map_err(|_| "The shared folder is not there")?;
    let ours = |p: &PathBuf| p.extension().is_some_and(|e| e == "sync") && p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("IPanaTV"));
    Ok(list.flatten().map(|f| f.path()).filter(ours).collect())
}
