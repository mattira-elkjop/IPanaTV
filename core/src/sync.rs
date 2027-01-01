//! What the user has done, shared between devices or kept in a backup file: the watch history,
//! favourites, categories and settings. It is encrypted with the user's password before it leaves
//! the device.
//!
//! Everything is a cell with the time of its last change. Joining takes the newer cell of each, so
//! devices can meet in any order and as often as they like, and none overwrites what another has done.
//! A deletion is a cell too: what is merely missing somewhere was lost there, and comes back.
use crate::accounts::Account;
use crate::data::Section;
use crate::drive::{Earlier, Drive, SignIn, Step, Waits};
use crate::library::Library;
use crate::recorder::{self, How};
use crate::store::{self, Favourite, Folder, Follow, Parts, Picks, Settings, Watched};
use crate::{now, place, secret};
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
    /// The same for what came after version 1.13.1. That one and those before it take a kind among
    /// `cells` that they don't know for something the user has deleted. What stands here they leave out,
    /// and a newer device puts it back. Each kind here is only touched by versions that know it.
    #[serde(skip_serializing_if = "Cells::is_empty")]
    later: Cells,
}

#[derive(Serialize, Deserialize, Clone, Default, PartialEq, Debug)]
#[serde(default)]
pub struct Bundle {
    lists: BTreeMap<String, List>,
    settings: Cells,
    /// Playlists that the user has called the same although nothing in their addresses tells so: the
    /// one is kept under the other.
    same: Cells,
    /// The devices that take part, by a number that says nothing else.
    devices: Cells,
    /// When the user last decided that no logins go along. Those from before that are dropped everywhere.
    no_logins: i64,
    /// The same for the keys of Samsung TVs.
    #[serde(skip_serializing_if = "is_never")]
    no_keys: i64,
    /// And for the folder in the network.
    #[serde(skip_serializing_if = "is_never")]
    no_shares: i64,
    /// When the user last made everything as it was once. What was watched to the end before that
    /// may count as not watched again.
    back: i64,
}

/// A playlist of another device that is none of those here.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Stranger {
    pub who: String,
    pub name: String,
    /// How many titles were watched there, and how many of those are in the playlist in use here.
    pub watched: usize,
    pub known: usize,
}

impl Stranger {
    /// What to tell about it.
    pub fn text(&self) -> String {
        format!("Is “{}” on your other device the same playlist as the one open here? {} watched there, {} of them here", self.name, crate::library::counted(self.watched, "title"), self.known)
    }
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
    fn and(self, c: Self) -> Self {
        Self { lists: self.lists || c.lists, settings: self.settings || c.settings, accounts: self.accounts || c.accounts }
    }
    pub fn any(self) -> bool {
        self != Self::default()
    }
}

fn is_never(t: &i64) -> bool {
    *t == 0
}

fn json<T: Serialize>(value: &T) -> String {
    serde_json::to_string(value).unwrap_or_default()
}

fn read<T: DeserializeOwned>(text: &str) -> Option<T> {
    serde_json::from_str(text).ok()
}

/// Settings that suit every device. How the app looks (colours, sizes, layouts) and buffers belong to the one they were chosen on,
/// and so does the PIN and whatever asks other services.
const SHARED: [&str; 15] = ["subtitle", "audio", "images", "refresh_hours", "next_episode", "skip_intro", "sort", "descending", "loved", "descriptions", "tidy_names", "hide_new", "recent", "numbers", "guide_shift"];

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

const FOLLOW: &str = "follow/";
/// What to watch next, since version 1.15.0.
const NEXT: &str = "next/";
/// Where a category belongs, since version 1.18.0. Earlier versions know only its titles.
const HOME: &str = "home/";
/// The user's keys for public film databases. Not a matter of the playlist, but settings have no place of
/// their own that earlier versions would leave alone.
const KEY: &str = "key/";
/// The user's keys for Samsung TVs, since version 1.30.0, each under a name made from its certificate: a device
/// with another one never takes the place of the first. Only if the user wants that, since whoever has such a key
/// can sign apps for the TV.
const TV_KEY: &str = "tvkey/";
/// A folder in the network where recordings go, with its login. It goes along only if the user has ticked that.
const SHARE: &str = "share/";
/// What is in such a folder, by the minute it began: the channel, its name, the title and the length. Only the device
/// that has recorded it tells that.
const RECORDED: &str = "recorded/";
/// How far it was watched.
const SEEN_RECORDED: &str = "seenrec/";

/// Where a category is hidden or needs the PIN, one cell for each part of the playlist, since version 1.31.0: as in
/// `part/lock/movies/Kids`. Earlier versions know only its name, which for them holds everywhere.
const PART: &str = "part/";

/// What is kept in such cells: the name of the kind, and where it is in the picks.
type Marks = fn(&mut Picks) -> (&mut BTreeSet<String>, &mut Parts);
const MARKS: [(&str, Marks); 2] = [("hide", |p| (&mut p.hidden, &mut p.hidden_in)), ("lock", |p| (&mut p.locked, &mut p.locked_in))];

fn part_name(part: Section) -> &'static str {
    ["live", "movies", "series", ""][part as usize]
}

/// Takes the parts from the cells. True if that changes anything.
fn put_parts(list: &List, p: &mut Picks) -> bool {
    let mut changed = false;
    for (kind, marks) in MARKS {
        let mut there: BTreeMap<&str, (Vec<Section>, i64)> = BTreeMap::new();
        for part in Section::PARTS {
            let front = format!("{PART}{kind}/{}/", part_name(part));
            for (name, c) in list.later.iter().filter(|(_, c)| !c.v.is_empty()).filter_map(|(k, c)| Some((k.strip_prefix(&front)?, c))) {
                let (parts, t) = there.entry(name).or_default();
                parts.push(part);
                *t = c.t.max(*t);
            }
        }
        let (names, parts) = marks(p);
        // Another device took the name away before it heard that it holds in one more part.
        for (name, _) in there.iter().filter(|(n, (_, t))| list.cells.get(&format!("{kind}/{n}")).is_some_and(|c| c.v.is_empty() && c.t < *t)) {
            changed |= names.insert(name.to_string());
        }
        let now: Parts = there.into_iter().filter(|(n, _)| names.contains(*n)).map(|(n, (p, _))| (n.to_string(), p)).collect();
        if *parts != now {
            (*parts, changed) = (now, true);
        }
    }
    changed
}

/// Whether this device may take away such a cell because it has none itself. Not if it knows only the name: then it
/// had an earlier version until now.
fn knows_part(key: &str, p: &Picks) -> bool {
    let Some((kind, name)) = key.strip_prefix(PART).and_then(|k| k.split_once('/')).and_then(|(kind, k)| Some((kind, k.split_once('/')?.1))) else { return false };
    let (names, parts) = if kind == "lock" { (&p.locked, &p.locked_in) } else { (&p.hidden, &p.hidden_in) };
    !names.contains(name) || parts.contains_key(name)
}

fn later_of(id: &str, p: &Picks) -> BTreeMap<String, String> {
    let own = format!("{id}/");
    let marks = [("hide", &p.hidden, &p.hidden_in), ("lock", &p.locked, &p.locked_in)].into_iter().flat_map(|(kind, names, parts)| {
        parts.iter().filter(|(n, _)| names.contains(*n)).flat_map(move |(n, parts)| parts.iter().map(move |s| (format!("{PART}{kind}/{}/{n}", part_name(*s)), "1".to_string())))
    });
    let next = p.next.iter().filter_map(|f| Some((format!("{NEXT}{}", f.key.strip_prefix(&own)?), json(&(&f.title, f.added)))));
    p.follows.iter().map(|f| (format!("{FOLLOW}{}\n{}", f.words.join(" "), f.group), json(f))).chain(next).chain(marks)
        .chain(p.folders.iter().filter(|f| !f.homes.is_empty()).map(|f| {
            // In the same order on every device.
            let mut homes = f.homes.clone();
            homes.sort_by_key(|h| *h as usize);
            (format!("{HOME}{}", f.name), json(&homes))
        })).collect()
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
    // The cell knows since when it is there. What this device knows itself is more exact.
    let known: BTreeMap<String, i64> = p.favourites.iter().map(|f| (f.key.clone(), f.added)).collect();
    p.favourites = favourites.into_iter().map(|(k, v)| {
        let key = format!("{own}{k}");
        let added = known.get(&key).copied().filter(|t| *t > 0).or(cells.get(&format!("fav/{k}")).map(|c| c.t)).unwrap_or(0);
        Favourite { key, title: read(&v).unwrap_or_default(), added }
    }).collect();
    let place = sorted(read(order("own")).unwrap_or_default());
    let mut folders = of("own");
    folders.sort_by_key(|(k, _)| place.get(k).copied().unwrap_or(usize::MAX));
    let mut homes: BTreeMap<String, Vec<_>> = std::mem::take(&mut p.folders).into_iter().map(|f| (f.name, f.homes)).collect();
    p.folders = folders.into_iter().map(|(name, v)| Folder { homes: homes.remove(&name).unwrap_or_default(), name, titles: read(&v).unwrap_or_default() }).collect();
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

fn join_cells(mine: &mut Cells, theirs: &Cells, back: i64) {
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
            e.done |= a.done && own.t > back || b.done && cell.t > back;
            best.v = json(&e);
        }
        *own = best;
    }
}

fn join_list(mine: &mut List, theirs: &List, back: i64) {
    // Any name will do, if all devices come to the same one.
    if mine.name.is_empty() || !theirs.name.is_empty() && theirs.name < mine.name {
        mine.name = theirs.name.clone();
    }
    mine.login = newer(&mine.login, &theirs.login);
    join_cells(&mut mine.cells, &theirs.cells, back);
    join_cells(&mut mine.later, &theirs.later, back);
}

impl Bundle {
    /// What a playlist is kept under.
    fn kept(&self, who: &str) -> String {
        let mut at = who;
        // Always to a smaller one, so that it ends.
        while let Some(c) = self.same.get(at).filter(|c| !c.v.is_empty() && c.v.as_str() < at) {
            at = &c.v;
        }
        at.into()
    }
    fn whose(&self, a: &Account) -> String {
        self.kept(&a.who())
    }

    fn link(&mut self, one: &str, other: &str) {
        let (a, b) = (self.kept(one), self.kept(other));
        if a != b {
            self.same.insert(a.clone().max(b.clone()), Cell { v: a.min(b), t: now() });
            self.fold();
        }
    }

    /// Puts playlists that are the same into one.
    fn fold(&mut self) {
        for who in self.same.keys().cloned().collect::<Vec<_>>() {
            let to = self.kept(&who);
            if to != who && let Some(list) = self.lists.remove(&who) {
                join_list(self.lists.entry(to).or_default(), &list, self.back);
            }
        }
    }

    /// Makes everything as it was in `then`, which the other devices follow as if the user had done it by
    /// hand. Playlists that came since are left alone.
    fn go_back(&mut self, mut then: Bundle) {
        let time = now();
        then.same = self.same.clone();
        then.fold();
        let mut back = time;
        let mut turn = |mine: &mut Cells, then: &Cells| {
            // A key for a TV isn't a thing of some day: without it nothing can be updated there.
            for (key, cell) in mine.iter_mut().filter(|(k, _)| !k.starts_with(TV_KEY) && !k.starts_with(SHARE)) {
                let v = then.get(key).map_or("", |c| &c.v);
                if cell.v != v {
                    // Also if the clock of the device where it was watched is ahead.
                    let last = read::<Watched>(&cell.v).map_or(0, |e| e.last);
                    *cell = Cell { v: v.into(), t: time.max(cell.t + 1).max(last) };
                    back = back.max(cell.t);
                }
            }
            for (key, c) in then.iter().filter(|(k, c)| !c.v.is_empty() && !k.starts_with(TV_KEY) && !k.starts_with(SHARE)) {
                mine.entry(key.clone()).or_insert_with(|| Cell { v: c.v.clone(), t: time });
            }
        };
        turn(&mut self.settings, &then.settings);
        for (who, list) in &then.lists {
            let mine = self.lists.entry(who.clone()).or_default();
            turn(&mut mine.cells, &list.cells);
            turn(&mut mine.later, &list.later);
        }
        self.back = back;
    }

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
            let who = self.whose(account);
            let list = self.lists.entry(who).or_default();
            if list.name.is_empty() {
                list.name = account.title().to_string();
            }
            // Joined playlists have an address on each device, and only one can go along.
            let another = read::<Account>(&list.login.v).is_some_and(|a| a.who() != account.who());
            let login = if logins && !another { json(&Account { id: String::new(), expires: None, connections: 0, agent: String::new(), ..account.clone() }) } else { list.login.v.clone() };
            if list.login.v != login {
                (list.login, changed) = (Cell { v: login, t: time.max(self.no_logins + 1) }, true);
            }
            let first = if list.cells.is_empty() { BEFORE } else { time };
            // The same for favourites and categories: then nothing counts as taken away.
            let (picks, later, shared) = lib.picks.0.get(id).map(|p| (picks_of(id, p), later_of(id, p), p.shared)).unwrap_or_default();
            let knows = lib.picks.0.get(id).is_some_and(|p| p.knows > 0);
            let names: HashSet<&str> = lib.picks.0.get(id).iter().flat_map(|p| &p.folders).map(|f| f.name.as_str()).collect();
            changed |= note_all(&mut list.later, later, first, |k| shared && (lib.picks.0.get(id).is_some_and(|p| knows_part(k, p)) || k.starts_with(FOLLOW) || knows && k.starts_with(NEXT) || k.strip_prefix(HOME).is_some_and(|n| !names.contains(n))));
            // They are logins of a kind, so they go along only with those. One that is missing here says nothing.
            let keys = [("tmdb", &lib.settings.tmdb_key), ("omdb", &lib.settings.omdb_key)].into_iter().filter(|(_, v)| logins && !v.trim().is_empty());
            changed |= note_all(&mut list.later, keys.map(|(k, v)| (format!("{KEY}{k}"), json(&v.trim()))).collect(), time, |_| false);
            changed |= note_all(&mut list.cells, picks, first, |k| shared && !k.starts_with("seen/"));
            let own = format!("{id}/");
            let recorded = lib.recorder.list().into_iter().filter(|r| !r.found && r.how != How::Running && r.size > 0 && place::far(&r.folder));
            let recorded = recorded.filter_map(|r| Some((format!("{RECORDED}{}", recorder::minute(&r.key)?), json(&(r.channel.strip_prefix(&own)?, &r.name, &r.title, r.length)))));
            changed |= note_all(&mut list.later, recorded.collect(), time, |_| false);
            for e in lib.history.entries.iter().filter(|e| e.key.starts_with(&own)) {
                let Some(at) = recorder::minute(&e.key).filter(|_| lib.recorder.get(&e.key).is_some_and(|r| place::far(&r.folder))) else { continue };
                let (v, cell) = (json(&Watched { key: String::new(), ..e.clone() }), list.later.entry(format!("{SEEN_RECORDED}{at}")).or_default());
                if cell.v != v {
                    let t = if e.last > cell.t { e.last.min(time) } else { time };
                    (*cell, changed) = (Cell { v, t: t.max(cell.t + 1) }, true);
                }
            }
            for e in &lib.history.entries {
                // A recording is a file of this device. One in the network is among `later`.
                let Some(key) = e.key.strip_prefix(&own).filter(|k| !k.starts_with("rec/")) else { continue };
                let v = json(&Watched { key: String::new(), ..e.clone() });
                let cell = list.cells.entry(format!("seen/{key}")).or_default();
                if cell.v != v {
                    // When it was watched counts, not when this device could tell.
                    let t = if e.last > cell.t { e.last.min(time) } else { time };
                    (*cell, changed) = (Cell { v, t: t.max(cell.t + 1) }, true);
                }
            }
            for (key, at) in lib.gone.0.iter().filter(|(k, _)| k.starts_with(&own)) {
                let Some(cell) = recorder::minute(key).and_then(|m| list.later.get_mut(&format!("{SEEN_RECORDED}{m}"))) else { continue };
                if !cell.v.is_empty() && lib.history.get(key).is_none() {
                    (*cell, changed) = (Cell { v: String::new(), t: (*at).max(cell.t + 1) }, true);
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

    /// Writes down this device's key for Samsung TVs, once for all playlists. True if that is new.
    fn note_key(&mut self, key: &str, lib: &Library) -> bool {
        let Some(name) = read::<Value>(key).and_then(|j| crate::secret::name_of(j["chain"][0].as_str()?.as_bytes())) else { return false };
        let name = format!("{TV_KEY}{name}");
        if self.lists.values().any(|l| l.later.get(&name).is_some_and(|c| !c.v.is_empty())) {
            return false;
        }
        let own = lib.settings.accounts.first().map(|a| self.whose(a));
        // Without a playlist there is nothing yet that it could go along with.
        let Some(list) = own.or_else(|| self.lists.keys().next().cloned()).and_then(|w| self.lists.get_mut(&w)) else { return false };
        let cell = list.later.entry(name).or_default();
        *cell = Cell { v: key.into(), t: now().max(self.no_keys + 1).max(cell.t + 1) };
        true
    }

    /// Writes down the folder in the network, with its login. True if that is new.
    pub(crate) fn note_share(&mut self, lib: &Library) -> bool {
        let folder = &lib.settings.share_folder;
        let Some(list) = lib.settings.accounts.first().map(|a| self.whose(a)).filter(|_| !folder.is_empty()).and_then(|w| self.lists.get_mut(&w)) else { return false };
        let host = crate::share::host(folder.as_ref()).unwrap_or_default();
        let login = json(&lib.settings.shares.iter().find(|l| l.host == host).cloned().unwrap_or(crate::share::Login { host, ..Default::default() }));
        note_all(&mut list.later, [(format!("{SHARE}{folder}"), login)].into(), now().max(self.no_shares + 1), |_| false)
    }

    /// Takes the folder in the network that another device has shared, if there is none here. Where this device
    /// records to stays its own choice. `own`: it shares its own too, so a newer login for the same folder counts.
    pub(crate) fn put_share(&self, lib: &mut Library, own: bool) -> bool {
        let s = &mut lib.settings;
        let here = &s.share_folder;
        let best = self.lists.values().flat_map(|l| &l.later).filter(|(_, c)| !c.v.is_empty()).filter_map(|(k, c)| Some((k.strip_prefix(SHARE)?, c))).filter(|(f, _)| if here.is_empty() { !s.share_off } else { own && f == here }).max_by_key(|f| f.1.t);
        let Some((folder, login)) = best.and_then(|(f, c)| Some((f.to_string(), read::<crate::share::Login>(&c.v)?))) else { return false };
        // Only what would also be accepted when it is typed.
        if s.shares.contains(&login) && *here == folder || crate::share::tidy(&folder).is_none_or(|t| t.to_str() != Some(&folder)) {
            return false;
        }
        s.shares.retain(|l| l.host != login.host);
        s.shares.push(login);
        s.share_folder = folder;
        s.save();
        place::forget();
        true
    }

    /// The keys for Samsung TVs that the user's devices have shared, the newest first.
    fn tv_keys(&self) -> Vec<String> {
        let mut all: Vec<&Cell> = self.lists.values().flat_map(|l| &l.later).filter(|(k, c)| k.starts_with(TV_KEY) && !c.v.is_empty()).map(|(_, c)| c).collect();
        all.sort_by_key(|c| std::cmp::Reverse(c.t));
        let mut out: Vec<String> = all.into_iter().map(|c| c.v.clone()).collect();
        out.dedup();
        out
    }

    /// Takes in what another device has written.
    pub fn join(&mut self, other: &Bundle) {
        self.back = self.back.max(other.back);
        self.no_logins = self.no_logins.max(other.no_logins);
        self.no_keys = self.no_keys.max(other.no_keys);
        self.no_shares = self.no_shares.max(other.no_shares);
        join_cells(&mut self.settings, &other.settings, 0);
        join_cells(&mut self.same, &other.same, 0);
        join_cells(&mut self.devices, &other.devices, 0);
        for (who, theirs) in &other.lists {
            join_list(self.lists.entry(who.clone()).or_default(), theirs, self.back);
        }
        self.fold();
        self.drop_logins();
    }

    /// Takes out the logins and keys from before the user decided against them. True if there were any.
    fn drop_logins(&mut self) -> bool {
        let mut any = false;
        let keys = self.lists.values_mut().flat_map(|l| {
            let List { login, later, .. } = l;
            later.iter_mut().filter(|(k, _)| k.starts_with(KEY)).map(|(_, c)| c).chain([login])
        });
        for c in keys.filter(|c| !c.v.is_empty() && c.t <= self.no_logins) {
            (*c, any) = (Cell { v: String::new(), t: self.no_logins }, true);
        }
        for (kind, until) in [(TV_KEY, self.no_keys), (SHARE, self.no_shares)] {
            for (_, c) in self.lists.values_mut().flat_map(|l| &mut l.later).filter(|(k, c)| k.starts_with(kind) && !c.v.is_empty() && c.t <= until) {
                (*c, any) = (Cell { v: String::new(), t: until }, true);
            }
        }
        any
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
        self.lists.values_mut().for_each(|l| [&mut l.cells, &mut l.later].into_iter().for_each(each));
    }

    /// Puts everything into what this device has. `add` tells for a playlist that is not here
    /// whether it may be added with its login.
    pub fn put(&self, lib: &mut Library, add: impl Fn(&str) -> bool) -> Change {
        let mut change = Change::default();
        for (who, list) in &self.lists {
            let login = || read::<Account>(&list.login.v).filter(|_| add(who));
            match lib.settings.accounts.iter().position(|a| self.whose(a) == *who) {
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
                    if let Some(new) = login().filter(|new| new.who() == lib.settings.accounts[n].who()) {
                        let old = &mut lib.settings.accounts[n];
                        let new = Account { id: old.id.clone(), expires: old.expires, agent: old.agent.clone(), ..new };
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
        for (who, list) in &self.lists {
            for (name, here) in [("tmdb", &mut lib.settings.tmdb_key), ("omdb", &mut lib.settings.omdb_key)] {
                let there: Option<String> = list.later.get(&format!("{KEY}{name}")).and_then(|c| read(&c.v));
                // Without the logins going along, what is typed here is no news for the others and stays.
                if let Some(key) = there.filter(|k| k != here && (here.is_empty() || add(who))) {
                    (*here, change.settings) = (key, true);
                }
            }
        }
        if change.settings || change.accounts {
            lib.settings.save();
        }
        let (mut watched, mut deleted, mut picked) = (false, false, false);
        for a in lib.settings.accounts.clone() {
            let Some(list) = self.lists.get(&self.whose(&a)) else { continue };
            let alive: BTreeMap<String, String> = list.cells.iter().filter(|(k, c)| !k.starts_with("seen/") && !c.v.is_empty()).map(|(k, c)| (k.clone(), c.v.clone())).collect();
            if alive != lib.picks.0.get(&a.id).map(|p| picks_of(&a.id, p)).unwrap_or_default() {
                put_picks(&a.id, &list.cells, lib.picks.0.entry(a.id.clone()).or_default());
                picked = true;
            }
            picked |= put_parts(list, lib.picks.0.entry(a.id.clone()).or_default());
            let mut follows: Vec<Follow> = list.later.iter().filter(|(k, c)| k.starts_with(FOLLOW) && !c.v.is_empty()).filter_map(|(_, c)| read(&c.v)).collect();
            follows.sort();
            if follows != lib.picks.0.get(&a.id).map_or(&[][..], |p| &p.follows) {
                lib.picks.0.entry(a.id.clone()).or_default().follows = follows;
                picked = true;
            }
            for f in lib.picks.0.get_mut(&a.id).iter_mut().flat_map(|p| &mut p.folders) {
                let Some(mut there) = list.later.get(&format!("{HOME}{}", f.name)).and_then(|c| read::<Vec<_>>(&c.v)) else { continue };
                f.homes.sort_by_key(|h| *h as usize);
                there.dedup();
                if f.homes != there {
                    (f.homes, picked) = (there, true);
                }
            }
            let own = format!("{}/", a.id);
            let mut next: Vec<Favourite> = list.later.iter().filter(|(_, c)| !c.v.is_empty()).filter_map(|(k, c)| {
                let (title, added) = read(&c.v)?;
                Some(Favourite { key: format!("{own}{}", k.strip_prefix(NEXT)?), title, added })
            }).collect();
            next.sort_by_key(|f| f.added);
            if next != lib.picks.0.get(&a.id).map_or(&[][..], |p| &p.next) {
                lib.picks.0.entry(a.id.clone()).or_default().next = next;
                picked = true;
            }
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
            for r in lib.recorder.list().into_iter().filter(|r| r.key.starts_with(&own) && place::far(&r.folder)) {
                let Some(m) = recorder::minute(&r.key) else { continue };
                let told = list.later.get(&format!("{RECORDED}{m}")).and_then(|c| read::<(String, String, String, i64)>(&c.v));
                if let Some((channel, name, title, length)) = told.filter(|_| r.found) {
                    picked |= lib.recorder.learn(&r.key, &format!("{own}{channel}"), &name, &title, length);
                }
                let Some(cell) = list.later.get(&format!("{SEEN_RECORDED}{m}")) else { continue };
                let at = lib.history.entries.iter().position(|e| e.key == r.key);
                let Some(e) = read::<Watched>(&cell.v).filter(|_| !cell.v.is_empty()) else {
                    dead.extend(at.filter(|n| cell.v.is_empty() && lib.history.entries[*n].last <= cell.t));
                    continue;
                };
                let e = Watched { key: r.key.clone(), ..e };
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
        for a in lib.settings.accounts.clone() {
            picked |= lib.tidy_next(&a.id);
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
            return Err("This isn't an IPanaTV backup".into());
        }
        let packed = secret::open_with(password, bytes).ok_or("Wrong password, or the file is damaged")?;
        let mut text = vec![];
        let read = ZlibDecoder::new(&packed[..]).read_to_end(&mut text).ok();
        read.and_then(|_| serde_json::from_slice(&text).ok()).ok_or("This backup is from a newer version. Update IPanaTV first".into())
    }
}

/// Shorter ones are too easy to guess for a file that lies in a cloud.
pub const SHORTEST: usize = 8;
/// And so many are needed once it keeps logins, which are worth more trouble to others.
pub const LONG: usize = 12;

/// What goes along only if the user has ticked it, because others could do harm with it.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Extra {
    Logins,
    /// The folder in the network, with its login.
    Folder,
    TvKey,
}

/// Whether a new password will do. Those in use go on working, whatever they are.
pub fn will_do(password: &str, logins: bool) -> Result<(), String> {
    let (size, kinds) = (password.chars().count(), password.chars().collect::<HashSet<_>>().len());
    if size < if logins { LONG } else { SHORTEST } {
        return Err(if logins { format!("With logins, the password needs at least {LONG} characters") } else { format!("The password needs at least {SHORTEST} characters") });
    }
    if logins && kinds < 6 { Err("This password is too easy to guess. Four random words are a good one".into()) } else { Ok(()) }
}

/// Everything as a file that opens with the password. `logins` includes the playlists' addresses and logins.
pub fn backup(lib: &Library, password: &str, logins: bool) -> Result<Vec<u8>, String> {
    will_do(password, logins)?;
    let mut all = Bundle::default();
    all.note(lib, logins);
    all.settle();
    all.seal(password).ok_or("It could not be encrypted".into())
}

/// Brings back what is in a backup. It only adds: what has been watched since stays as it is.
/// Returns what has changed, and the names of playlists that are not here and came without a login.
pub fn restore(lib: &mut Library, password: &str, bytes: &[u8]) -> Result<(Change, Vec<String>), String> {
    bring_in(lib, Bundle::open(password, bytes)?, Cells::new(), true)
}

/// The shared file as version 1.13.1 would write it again.
#[cfg(test)]
pub fn as_older(bytes: &[u8], password: &str) -> Vec<u8> {
    let mut b = Bundle::open(password, bytes).unwrap();
    b.lists.values_mut().for_each(|l| l.later.clear());
    b.seal(password).unwrap()
}

/// What the shared file says.
#[cfg(test)]
pub fn text_of(bytes: &[u8], password: &str) -> String {
    json(&Bundle::open(password, bytes).unwrap())
}

/// `same` are the playlists that are known to be the same by now.
fn bring_in(lib: &mut Library, mut saved: Bundle, same: Cells, logins: bool) -> Result<(Change, Vec<String>), String> {
    let mut mine = Bundle { same, ..Default::default() };
    mine.note(lib, false);
    // A backup knows nothing of later deletions, and brings none.
    saved.settings.retain(|_, c| !c.v.is_empty());
    saved.lists.values_mut().for_each(|l| [&mut l.cells, &mut l.later].into_iter().for_each(|c| c.retain(|_, c| !c.v.is_empty())));
    mine.join(&saved);
    let change = mine.put(lib, |_| logins);
    let missing = mine.lists.iter().filter(|(who, _)| !lib.settings.accounts.iter().any(|a| mine.whose(a) == **who)).map(|(_, l)| l.name.clone()).collect();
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
    /// This one among the devices.
    device: String,
    /// When it was chosen here whether logins go along.
    decided: i64,
    /// The same for the key of Samsung TVs.
    tv_key: bool,
    tv_decided: i64,
    /// The same for the folder in the network.
    share: bool,
    share_decided: i64,
    /// Logins or keys have to be taken out of the restore points still.
    clean: bool,
    /// What can be gone back to, the newest first.
    earlier: Vec<Earlier>,
    /// Keys that were made from the password, so that a slow device makes them once and not at every start,
    /// and the salt of this one.
    keys: Vec<crate::secret::Made>,
    salt: Option<[u8; 16]>,
    /// A sign-in that is open. Phones may close the app while the user is in the browser.
    waits: Option<Waits>,
}

/// Keeps this device in step with the user's others.
#[derive(Default)]
pub struct Sync {
    state: State,
    running: Option<mpsc::Receiver<Result<(Bundle, Vec<Earlier>), String>>>,
    /// The shared files on their way here, for a device without a playlist, and then the files themselves.
    looking: Option<mpsc::Receiver<Result<Vec<Vec<u8>>, String>>>,
    found: Vec<Vec<u8>>,
    /// This device's key for Samsung TVs, if it has one. Whoever keeps it tells it at every start.
    held: String,
    /// An earlier copy on its way here, and whether all shall be as it was then.
    fetching: Option<(mpsc::Receiver<Result<Vec<u8>, String>>, bool)>,
    /// How going back has ended, until it was told.
    said: String,
    signing: Option<SignIn>,
    next: Option<Instant>,
    problem: String,
    /// What came in before the devices have met.
    came: Change,
    strangers: Vec<Stranger>,
    /// What those were worked out from.
    looked: Option<(usize, i64, String)>,
}

impl Sync {
    pub fn load() -> Self {
        let state: State = store::load_sync();
        if !state.password.is_empty() {
            state.keys.iter().rev().for_each(|k| crate::secret::know(&state.password, *k));
            crate::secret::keep_salt(state.salt);
        }
        Self { state, next: Some(Instant::now()), ..Default::default() }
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
    /// Whether the password is good enough for what the user wants to add now. If logins are there already, one
    /// more changes nothing, and nobody is made to change a password that is in use.
    pub fn is_strong_enough(&self) -> bool {
        let s = &self.state;
        let held = |l: &List| !l.login.v.is_empty() || l.later.iter().any(|(k, c)| !c.v.is_empty() && (k.starts_with(SHARE) || k.starts_with(TV_KEY)));
        s.logins || s.share || s.tv_key || s.bundle.lists.values().any(held) || will_do(&s.password, true).is_ok()
    }
    pub fn include(&mut self, part: Extra, on: bool) {
        match part {
            Extra::Logins => self.set_logins(on),
            Extra::Folder => self.share_folder(on),
            Extra::TvKey => self.share_tv_key(on),
        }
    }
    /// The same with a new password, which all devices need then.
    pub fn include_with(&mut self, part: Extra, password: &str) -> Result<(), String> {
        will_do(password, true)?;
        self.begin_anew(password)?;
        self.include(part, true);
        Ok(())
    }
    /// Whether the playlists' logins go along. Once that is turned off, those that were shared are taken
    /// out of the shared file and the restore points, and the other devices stop sharing theirs.
    pub fn set_logins(&mut self, on: bool) {
        let s = &mut self.state;
        s.logins = on;
        // Always later than the last decision, also within the same second.
        s.decided = now().max(s.bundle.no_logins + 1);
        if !on {
            let last = s.bundle.lists.values().map(|l| l.login.t).max().unwrap_or(0);
            s.bundle.no_logins = s.decided.max(last);
            s.bundle.drop_logins();
            s.clean = true;
        }
        s.unsent = true;
        // An exchange on its way does not know of it yet.
        self.running = None;
        self.next = Some(Instant::now());
        self.save();
    }
    /// Whether the folder in the network goes along, with its login.
    pub fn shares_folder(&self) -> bool {
        self.state.share
    }
    /// Once that is turned off, it is taken out of the shared file and the restore points. It stays on every device
    /// that has it.
    pub fn share_folder(&mut self, on: bool) {
        let s = &mut self.state;
        s.share = on;
        s.share_decided = now().max(s.bundle.no_shares + 1);
        if !on {
            let last = s.bundle.lists.values().flat_map(|l| &l.later).filter(|(k, _)| k.starts_with(SHARE)).map(|(_, c)| c.t).max().unwrap_or(0);
            s.bundle.no_shares = s.share_decided.max(last);
            s.bundle.drop_logins();
            s.clean = true;
        }
        s.unsent = true;
        // An exchange on its way does not know of it yet.
        self.running = None;
        self.next = Some(Instant::now());
        self.save();
    }
    /// Whether this device's key for Samsung TVs goes along.
    pub fn shares_tv_key(&self) -> bool {
        self.state.tv_key
    }
    /// There is a key here that could go along.
    pub fn has_tv_key(&self) -> bool {
        !self.held.is_empty()
    }
    /// This device's key, as text that only the keeper of it reads.
    pub fn hold_tv_key(&mut self, key: &str) {
        if self.held != key {
            self.held = key.into();
            if self.state.tv_key {
                self.soon();
            }
        }
    }
    /// Once that is turned off, the key is taken out of the shared file and the restore points. It stays on every
    /// device that has it.
    pub fn share_tv_key(&mut self, on: bool) {
        let s = &mut self.state;
        s.tv_key = on;
        s.tv_decided = now().max(s.bundle.no_keys + 1);
        if !on {
            let last = s.bundle.lists.values().flat_map(|l| &l.later).filter(|(k, _)| k.starts_with(TV_KEY)).map(|(_, c)| c.t).max().unwrap_or(0);
            s.bundle.no_keys = s.tv_decided.max(last);
            s.bundle.drop_logins();
            s.clean = true;
        }
        s.unsent = true;
        self.running = None;
        self.next = Some(Instant::now());
        self.save();
    }
    /// The keys that the user's devices have shared, the newest first.
    pub fn tv_keys(&self) -> Vec<String> {
        if self.on() { self.state.bundle.tv_keys() } else { vec![] }
    }
    pub fn busy(&self) -> bool {
        self.running.is_some()
    }
    /// Something is on its way that `take` brings in.
    pub fn waits(&self) -> bool {
        self.busy() || self.fetching.is_some()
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
            _ if !self.problem.is_empty() => format!("{}. Trying again later", self.problem),
            _ if self.state.last == 0 => "Not synced yet".into(),
            _ => {
                let others = self.state.bundle.devices.keys().filter(|d| **d != self.state.device).count();
                let with = match others {
                    _ if !self.strangers.is_empty() => "a playlist needs your answer".into(),
                    0 => "no other devices yet".into(),
                    n => format!("with {}", crate::library::counted(n, "other device")),
                };
                format!("Synced {}, {with}", crate::when(self.state.last, "%a %d %b, %H:%M"))
            }
        }
    }

    /// Playlists of other devices that are none of those here, so that what was watched in them is
    /// not shown. With only one playlist everywhere it is most likely the same one.
    pub fn strangers(&mut self, lib: &Library) -> &[Stranger] {
        let now = (lib.playlist.len(), self.state.last, lib.account.id.clone());
        if self.looked.as_ref() != Some(&now) {
            self.looked = Some(now);
            let bundle = &self.state.bundle;
            let here: Vec<String> = lib.settings.accounts.iter().map(|a| bundle.whose(a)).collect();
            let others = bundle.lists.iter().filter(|(who, l)| self.on() && !here.contains(who) && l.cells.values().any(|c| !c.v.is_empty()));
            let seen: Vec<(Stranger, BTreeMap<String, String>)> = others.map(|(who, l)| {
                let seen: BTreeMap<_, _> = l.cells.iter().filter_map(|(k, c)| Some((k.strip_prefix("seen/")?.to_string(), read::<Watched>(&c.v)?.title))).collect();
                (Stranger { who: who.clone(), name: if l.name.is_empty() { "Playlist".into() } else { l.name.clone() }, watched: seen.len(), known: 0 }, seen)
            }).collect();
            self.strangers = seen.into_iter().map(|(mut s, seen)| {
                let titles: HashSet<&str> = seen.values().map(String::as_str).collect();
                let same = |i: &crate::data::Item| titles.contains(i.title) && seen.get(&crate::data::key("", i.url)[1..]).is_some_and(|t| t == i.title);
                s.known = lib.playlist.items().filter(same).count();
                s
            }).collect();
        }
        &self.strangers
    }

    /// The user says that this one is the playlist in use here: what was done in either is done in both.
    pub fn is_the_same(&mut self, lib: &mut Library, who: &str) -> Change {
        self.note(lib);
        let own = self.state.bundle.whose(&lib.account);
        self.state.bundle.link(&own, who);
        // At once, or else what is missing here would count as taken away.
        let change = self.state.bundle.put(lib, |_| false);
        self.state.here = lib.settings.accounts.iter().map(|a| self.state.bundle.whose(a)).collect();
        known(lib, false, |_| true);
        self.state.unsent = true;
        // An exchange on its way does not know of it yet.
        (self.running, self.next, self.looked) = (None, Some(Instant::now()), None);
        self.save();
        change
    }

    fn save(&mut self) {
        if !self.state.password.is_empty() {
            self.state.keys = crate::secret::made_from(&self.state.password);
            self.state.salt = Some(crate::secret::keep_salt(None));
        } else {
            (self.state.keys, self.state.salt) = (vec![], None);
        }
        if !store::save_sync(&self.state) {
            self.problem = "Couldn't save on this device".into();
        }
    }

    /// Begins the sign-in to the Drive. Look at `signing` from time to time.
    pub fn sign_in(&mut self, wake: impl Fn() + Send + 'static) {
        self.signing = Some(SignIn::begin(wake));
    }
    pub fn stop_signing(&mut self) {
        self.signing = None;
        self.keep_signing(None);
    }
    /// Remembers the open sign-in with the password for afterwards, or forgets it. Without a password it is for
    /// getting the playlists.
    pub fn keep_signing(&mut self, password: Option<&str>) {
        let waits = password.and_then(|p| {
            let mut waits = self.signing.as_ref()?.waits()?;
            (waits.password, waits.get) = (p.into(), p.is_empty());
            Some(waits)
        });
        if self.state.waits != waits {
            self.state.waits = waits;
            self.save();
        }
    }
    /// Goes on with a sign-in that was open when the app was closed. Returns the password for afterwards.
    /// It is empty if that was for getting the playlists.
    pub fn resume_signing(&mut self) -> Option<String> {
        let waits = self.state.waits.clone()?;
        if !waits.count() {
            self.keep_signing(None);
            return None;
        }
        self.signing = Some(SignIn::resume(waits.clone(), || ()));
        Some(waits.password)
    }
    /// Looks for what the user's other devices share, for a device that has no playlist yet. Nothing is written
    /// there. How it went is told by `looked`.
    pub fn look(&mut self, wake: impl Fn() + Send + 'static) {
        let (send, looking) = mpsc::channel();
        (self.looking, self.found) = (Some(looking), vec![]);
        let access = self.state.access.clone();
        crate::aside::asking(move || {
            let found = shared_there(&access);
            if crate::aside::unanswered() {
                return;
            }
            let _ = send.send(found);
            wake();
        });
    }
    pub fn stop_looking(&mut self) {
        (self.looking, self.found) = (None, vec![]);
    }
    /// How that went, once. Then the password is needed.
    pub fn looked(&mut self) -> Option<Result<(), String>> {
        let found = self.looking.as_ref()?.try_recv().ok()?;
        self.looking = None;
        Some(found.map(|f| self.found = f).inspect_err(|_| {
            // It may have been the wrong Google account.
            self.state.access.clear();
            self.save();
        }))
    }
    /// What the files that were found are encrypted with. Some systems make a key faster than this app can.
    pub fn locks(&self, password: &str) -> Vec<([u8; 16], u32)> {
        self.found.iter().filter_map(|f| crate::secret::needs(password, f)).collect()
    }
    /// Takes the playlists with their logins out of what was found, and turns on the sync here. If they aren't in
    /// it, it may look `again` what is there now, which takes a moment.
    pub fn get(&mut self, lib: &mut Library, password: &str, again: bool) -> Result<(), String> {
        let open = |files: &[Vec<u8>]| -> Result<Bundle, String> {
            let mut all = Bundle::default();
            for f in files {
                all.join(&Bundle::open(password, f)?);
            }
            all.settle();
            Ok(all)
        };
        let has = |b: &Bundle| b.lists.values().any(|l| read::<Account>(&l.login.v).is_some_and(|a| crate::data::is_web_link(&a.link)));
        let mut all = open(&self.found)?;
        if !has(&all) && again {
            // The user may just have turned it on there.
            self.found = shared_there(&self.state.access)?;
            all = open(&self.found)?;
        }
        if !has(&all) {
            return Err(NOT_ALONG.into());
        }
        // Once removed only from this device. Now it is wanted again.
        self.state.removed.clear();
        self.turn_on(lib, Place::Drive, password, true)?;
        self.finish(lib, Ok((all, vec![])));
        lib.settings.save();
        self.found.clear();
        // The others are told of this device.
        self.next = Some(Instant::now());
        Ok(())
    }

    /// Whether a sign-in is open. Unlike `signing` it leaves its end for the one that acts on it.
    pub fn is_signing(&self) -> bool {
        self.signing.is_some()
    }
    /// How the sign-in goes. That it is done is told once: only the one that then asks for the
    /// password may call this.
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
        // The other devices may have had it for long, so no more is asked of it than ever.
        will_do(password, false)?;
        if let Place::Folder(f) = &place && !f.is_dir() {
            return Err("Folder not found".into());
        }
        if place == Place::Drive && !self.signed_in() {
            return Err("Sign in to Google first".into());
        }
        // Another place may know nothing of this device yet, so that it is a new beginning there.
        if place != self.state.place {
            self.state.bundle = Bundle::default();
            (self.state.tv_decided, self.state.share_decided) = (now(), now());
        }
        let s = &mut self.state;
        (s.place, s.password, s.logins, s.last, s.unsent) = (place, password.into(), logins, 0, true);
        s.decided = if logins { now() } else { 0 };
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
        let device = std::mem::take(&mut self.state.device);
        let held = std::mem::take(&mut self.held);
        *self = Self { state: State { device, ..Default::default() }, held, ..Default::default() };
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
        will_do(password, self.state.logins || self.state.share || self.state.tv_key)?;
        (self.state.password, self.state.anew, self.state.unsent) = (password.into(), true, true);
        (self.running, self.next) = (None, Some(Instant::now()));
        self.problem.clear();
        self.save();
        Ok(())
    }

    fn note(&mut self, lib: &mut Library) {
        let s = &mut self.state;
        if s.device.is_empty() {
            s.device = Account::new(Default::default()).id;
        }
        if !s.bundle.devices.contains_key(&s.device) {
            s.bundle.devices.insert(s.device.clone(), Cell { v: "1".into(), t: now() });
            s.unsent = true;
        }
        for a in &lib.settings.accounts {
            if let Some(old) = a.old_who().filter(|w| s.bundle.lists.contains_key(w)) {
                s.bundle.link(&old, &a.who());
            }
        }
        let here: BTreeSet<String> = lib.settings.accounts.iter().map(|a| s.bundle.whose(a)).collect();
        // What others have shared of a playlist that is new here, or has just been recognised, was not
        // taken away on this device. So this device's part is written down by itself, and then joined.
        let apart: Vec<(String, List)> = here.difference(&s.here).filter_map(|w| Some((w.clone(), s.bundle.lists.remove(w)?))).collect();
        // Playlists that were lost with the settings were not removed by anybody.
        if lib.settings.shared {
            s.removed.extend(s.here.difference(&here).cloned());
        }
        s.removed.retain(|w| !here.contains(w));
        s.here = here;
        let first = s.bundle.settings.is_empty();
        let new: Vec<String> = lib.settings.accounts.iter().filter(|a| s.bundle.lists.get(&s.bundle.whose(a)).is_none_or(|l| l.cells.is_empty() && l.later.keys().all(|k| k.starts_with(TV_KEY) || k.starts_with(SHARE)))).map(|a| a.id.clone()).collect();
        let joined = !apart.is_empty();
        s.unsent |= s.bundle.note(lib, s.logins);
        s.unsent |= s.share && s.bundle.note_share(lib);
        s.unsent |= s.tv_key && !self.held.is_empty() && s.bundle.note_key(&self.held, lib);
        if joined {
            for (who, list) in &apart {
                join_list(s.bundle.lists.entry(who.clone()).or_default(), list, s.bundle.back);
            }
            s.unsent = true;
            let c = s.bundle.put(lib, |_| false);
            self.came = self.came.and(c);
        }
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
        crate::aside::asking(move || {
            let result = exchange(&s.place, &s.password, &s.access, s.anew, s.clean, s.bundle.clone());
            if crate::aside::unanswered() {
                return;
            }
            let _ = send.send(result);
            wake();
        });
    }

    /// Takes in what has come from the others.
    pub fn take(&mut self, lib: &mut Library) -> Change {
        let back = self.fetching.as_ref().and_then(|(r, exact)| Some((r.try_recv().ok()?, *exact))).map_or(Change::default(), |(b, exact)| self.went_back(lib, exact, b));
        let Some(result) = self.running.as_ref().and_then(|r| r.try_recv().ok()) else { return back };
        back.and(self.finish(lib, result))
    }

    /// The earlier copies: what to call them, and which they are.
    pub fn earlier(&self) -> Vec<(String, String)> {
        // Those from before going back have a time too.
        let name = |day: &str| chrono::NaiveDateTime::parse_from_str(day, STAMP).map(|d| d.format("Before %a %d %b, %H:%M").to_string()).or_else(|_| chrono::NaiveDate::parse_from_str(day, DAY).map(|d| d.format("Before %a %d %b").to_string())).unwrap_or(day.to_string());
        self.state.earlier.iter().map(|e| (name(&e.day), e.id.clone())).collect()
    }

    /// Goes back to an earlier copy, on every device: what is missing here comes back, and what was
    /// watched since stays as it is. With `exact` all is as it was then, resume points and watched marks
    /// too. How it is now is kept first, so that this can be undone. `take` brings it in when it is there.
    pub fn go_back(&mut self, lib: &mut Library, id: &str, exact: bool, wake: impl Fn() + Send + 'static) {
        let Some(id) = self.state.earlier.iter().find(|e| e.id == id).map(|e| e.id.clone()).filter(|_| self.on()) else { return };
        let (send, fetching) = mpsc::channel();
        self.fetching = Some((fetching, exact));
        self.note(lib);
        let State { place, access, password, bundle, .. } = self.state.clone();
        crate::aside::asking(move || {
            let get = || {
                let stamp = crate::when(now(), STAMP);
                let name = format!("{EARLIER}{stamp}.backup");
                let kept = if exact { Some(bundle.seal(&password).ok_or("It could not be encrypted")?) } else { None };
                match &place {
                    Place::Folder(f) => {
                        let bytes = store::read(&f.join(&id)).map_err(|_| "The restore point couldn't be read")?;
                        kept.map_or(Ok(()), |k| store::write(&f.join(name), &k)).map_err(|_| "The current state couldn't be saved")?;
                        Ok(bytes)
                    }
                    _ => {
                        let d = Drive::open(&access)?;
                        let bytes = d.read(&id)?;
                        kept.map_or(Ok(()), |k| d.keep(&name, &stamp, &k))?;
                        Ok(bytes)
                    }
                }
            };
            let result = get();
            if crate::aside::unanswered() {
                return;
            }
            let _ = send.send(result);
            wake();
        });
    }

    fn went_back(&mut self, lib: &mut Library, exact: bool, bytes: Result<Vec<u8>, String>) -> Change {
        self.fetching = None;
        let saved = match bytes.and_then(|b| Bundle::open(&self.state.password, &b)) {
            Ok(saved) => saved,
            Err(e) => {
                self.said = format!("Nothing was changed. {e}");
                return Change::default();
            }
        };
        // First what was deleted here, so that what comes back is newer than that.
        self.note(lib);
        if exact {
            self.state.bundle.go_back(saved);
            let change = self.state.bundle.put(lib, |_| false);
            known(lib, false, |_| true);
            (self.state.unsent, self.next) = (true, Some(Instant::now()));
            self.save();
            self.said = "Everything is restored to that day, on your other devices too".into();
            return change;
        }
        let change = bring_in(lib, saved, self.state.bundle.same.clone(), self.state.logins).map_or(Change::default(), |r| r.0);
        self.note(lib);
        self.next = Some(Instant::now());
        self.save();
        self.said = if change.any() { "What was missing is restored, on your other devices too" } else { "Nothing was missing" }.into();
        change
    }

    /// How going back has ended. It is told once.
    pub fn told(&mut self) -> Option<String> {
        Some(std::mem::take(&mut self.said)).filter(|s| !s.is_empty())
    }

    fn finish(&mut self, lib: &mut Library, result: Result<(Bundle, Vec<Earlier>), String>) -> Change {
        self.running = None;
        match result {
            Err(e) => {
                self.problem = e;
                std::mem::take(&mut self.came)
            }
            Ok((theirs, earlier)) => {
                self.state.earlier = earlier;
                self.problem.clear();
                // What was done here meanwhile is newer.
                self.state.unsent = false;
                self.note(lib);
                self.state.bundle.join(&theirs);
                self.state.clean = false;
                if self.state.logins && self.state.decided <= self.state.bundle.no_logins {
                    // Decided on another device since.
                    self.state.logins = false;
                }
                if self.state.tv_key && self.state.tv_decided <= self.state.bundle.no_keys {
                    self.state.tv_key = false;
                }
                if self.state.share && self.state.share_decided <= self.state.bundle.no_shares {
                    self.state.share = false;
                }
                let s = &self.state;
                let mut change = s.bundle.put(lib, |who| s.logins && !s.removed.contains(who));
                change.settings |= s.bundle.put_share(lib, s.share);
                self.state.here = lib.settings.accounts.iter().map(|a| self.state.bundle.whose(a)).collect();
                known(lib, true, |_| true);
                self.state.last = now();
                self.state.anew = false;
                self.save();
                self.looked = None;
                self.strangers(lib);
                change.and(std::mem::take(&mut self.came))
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

/// The playlists are not in what the devices share.
pub const NOT_ALONG: &str = "Your playlist isn't in the sync yet. On your other device, go to Settings, Backup and sync, and turn on “Include playlist logins”. Choose “Sync now” there, then try again here";

/// The shared files as they are in the Drive, still encrypted.
fn shared_there(access: &str) -> Result<Vec<Vec<u8>>, String> {
    let drive = Drive::open(access)?;
    let names = drive.files()?.0;
    if names.is_empty() {
        return Err("There is no IPanaTV sync in this Google Drive. Turn on Backup and sync on your other device first".into());
    }
    names.iter().map(|id| drive.read(id)).collect()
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
        changed |= !std::mem::replace(&mut p.shared, true) || p.knows == 0;
        p.knows = 1;
    }
    if changed {
        lib.save_picks();
    }
}

/// Reads what the others have written, joins it with this device's, and writes that if it is more.
/// What can't be opened is never overwritten.
fn exchange(place: &Place, password: &str, access: &str, anew: bool, clean: bool, mut mine: Bundle) -> Result<(Bundle, Vec<Earlier>), String> {
    let mut there = vec![];
    // The shared file as it is now, for an earlier copy.
    let mut old = None;
    let drive = if *place == Place::Drive { Some(Drive::open(access)?) } else { None };
    let mut names = vec![];
    let mut earlier;
    match (place, &drive) {
        (Place::Folder(folder), _) => {
            earlier = earlier_files(folder);
            let own = folder.join(FILE);
            for file in shared_files(folder)?.into_iter().filter(|_| !anew) {
                let read = store::read(&file).map_err(|_| "The synced data couldn't be read".to_string()).and_then(|b| {
                    let open = Bundle::open(password, &b);
                    if open.is_ok() && file == own {
                        old = Some(b);
                    }
                    open
                });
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
            (names, earlier) = d.files()?;
            for id in names.iter().filter(|_| !anew) {
                let bytes = d.read(id)?;
                there.push(Bundle::open(password, &bytes)?);
                old.get_or_insert(bytes);
            }
        }
        _ => return Err("Sync isn't set up".into()),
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
    if !one || there[0] != mine || clean {
        // Once a day, before anything of that day is written: what a mistake takes away on every device
        // can be brought back. Going on without a copy is better than not sharing.
        let day = crate::when(now(), DAY);
        if let Some(old) = old.filter(|_| earlier.iter().all(|e| e.day != day)) {
            let name = format!("{EARLIER}{day}.backup");
            let _ = match (place, &drive) {
                (Place::Folder(folder), _) => store::write(&folder.join(name), &old).map_err(|_| String::new()),
                (_, Some(d)) => d.keep(&name, &day, &old),
                _ => Ok(()),
            };
            earlier = match (place, &drive) {
                (Place::Folder(folder), _) => earlier_files(folder),
                (_, Some(d)) => d.files().map_or(earlier, |f| f.1),
                _ => earlier,
            };
            for e in tidy(&mut earlier) {
                match (place, &drive) {
                    (Place::Folder(folder), _) => drop(std::fs::remove_file(folder.join(&e.id))),
                    (_, Some(d)) => drop(d.delete(&e.id)),
                    _ => {}
                }
            }
        }
        if clean {
            // First the restore points, so that it is tried again if that does not work.
            for e in &earlier {
                let bytes = match (place, &drive) {
                    (Place::Folder(folder), _) => store::read(&folder.join(&e.id)).map_err(|_| "A restore point could not be read")?,
                    (_, Some(d)) => d.read(&e.id)?,
                    _ => vec![],
                };
                let kept = match Bundle::open(password, &bytes) {
                    Ok(mut b) => {
                        (b.no_logins, b.no_keys, b.no_shares) = (mine.no_logins, mine.no_keys, mine.no_shares);
                        if !b.drop_logins() {
                            continue;
                        }
                        Some(b.seal(password).ok_or("It could not be encrypted")?)
                    }
                    // From an earlier password: nobody can go back to it, and it may have logins in it.
                    Err(_) => None,
                };
                match (place, &drive, kept) {
                    (Place::Folder(folder), _, Some(b)) => store::write(&folder.join(&e.id), &b).map_err(|_| "A restore point could not be written")?,
                    (Place::Folder(folder), ..) => std::fs::remove_file(folder.join(&e.id)).map_err(|_| "A restore point could not be deleted")?,
                    // A new file, because Google keeps what was in a changed one for a while.
                    (_, Some(d), kept) => {
                        if let Some(b) = kept {
                            d.keep(&format!("{EARLIER}{}.backup", e.day), &e.day, &b)?;
                        }
                        d.delete(&e.id)?;
                    }
                    _ => {}
                }
            }
            earlier = match (place, &drive) {
                (Place::Folder(folder), _) => earlier_files(folder),
                (_, Some(d)) => d.files()?.1,
                _ => vec![],
            };
        }
        let bytes = mine.seal(password).ok_or("It could not be encrypted")?;
        match (place, &drive) {
            (Place::Folder(folder), _) => store::write(&folder.join(FILE), &bytes).map_err(|_| "The synced data couldn't be saved")?,
            (_, Some(d)) => {
                // Also with a new password: Google keeps what was in a changed file for a while, and the old
                // password would still open that.
                let first = names.first().filter(|_| !clean && !anew);
                d.write(first.map(String::as_str), &bytes)?;
                // All that they held is in that one now.
                for id in names.iter().filter(|id| Some(*id) != first) {
                    let gone = d.delete(id);
                    if clean || anew {
                        gone?;
                    }
                }
            }
            _ => {}
        }
    }
    tidy(&mut earlier);
    Ok((mine, earlier))
}

/// How many earlier copies are kept: one for each day on which something was shared.
const KEEP: usize = 7;
/// Beside those the first one of this month and of so many before it, because a mistake may be noticed
/// late. So there is always one from about a month ago, and one from about three.
const MONTHS: i32 = 3;
/// And how many from before the user went back to one.
const UNDO: usize = 3;
const EARLIER: &str = "IPanaTV before ";
const DAY: &str = "%Y-%m-%d";
const STAMP: &str = "%Y-%m-%d %H-%M-%S";

/// Puts the newest first, and takes out what is not kept any more.
pub(crate) fn tidy(all: &mut Vec<Earlier>) -> Vec<Earlier> {
    use chrono::Datelike;
    let month = |e: &Earlier| chrono::NaiveDate::parse_from_str(e.day.get(..10).unwrap_or(""), DAY).map_or(0, |d| d.year() * 12 + d.month0() as i32);
    // The first of a day stays, if two devices made one at the same moment.
    all.sort_by(|a, b| b.day.cmp(&a.day));
    let (all_days, undo): (Vec<Earlier>, Vec<Earlier>) = all.drain(..).partition(|e| e.day.len() == 10);
    let (mut kept, mut gone, mut days) = (vec![], vec![], Vec::<Earlier>::new());
    for e in all_days {
        if days.last().is_none_or(|d| d.day != e.day) { days.push(e) } else { gone.push(e) }
    }
    let newest = days.first().map_or(0, month);
    for (n, e) in days.iter().enumerate() {
        let first = days.get(n + 1).is_none_or(|before| month(before) != month(e));
        if n < KEEP || first && newest - month(e) <= MONTHS { kept.push(e.clone()) } else { gone.push(e.clone()) }
    }
    for (n, e) in undo.into_iter().enumerate() {
        if n < UNDO { kept.push(e) } else { gone.push(e) }
    }
    kept.sort_by(|a, b| b.day.cmp(&a.day));
    *all = kept;
    gone
}

/// Only the app's own: a backup that the user has saved there has another name.
fn earlier_files(folder: &Path) -> Vec<Earlier> {
    let day = |name: &str| name.strip_prefix(EARLIER)?.strip_suffix(".backup").filter(|d| chrono::NaiveDate::parse_from_str(d, DAY).is_ok() || chrono::NaiveDateTime::parse_from_str(d, STAMP).is_ok()).map(str::to_string);
    let names = std::fs::read_dir(folder).into_iter().flatten().flatten().filter_map(|f| f.file_name().into_string().ok());
    names.filter_map(|id| Some(Earlier { day: day(&id)?, id })).collect()
}

pub const FILE: &str = "IPanaTV.sync";

/// The shared file, and copies that a cloud program has made when two devices wrote at once.
fn shared_files(folder: &Path) -> Result<Vec<PathBuf>, String> {
    let list = std::fs::read_dir(folder).map_err(|_| "The sync folder wasn't found")?;
    let ours = |p: &PathBuf| p.extension().is_some_and(|e| e == "sync") && p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("IPanaTV"));
    Ok(list.flatten().map(|f| f.path()).filter(ours).collect())
}
