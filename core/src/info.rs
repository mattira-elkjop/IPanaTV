//! What a film, series or episode is about. The user's own provider is asked, only about the title
//! that the user rests on, and each answer is kept encrypted so that it is asked for once.
use crate::accounts::Account;
use crate::finder::{self, About};
use crate::guide::tidy;
use crate::{data, net, secret, shows, store};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::time::Duration;

const DAY: u64 = 86_400;
/// Answers kept on the disk. The oldest go first.
const KEEP: usize = 4000;

#[derive(Serialize, Deserialize, Default, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Info {
    pub plot: String,
    pub genre: String,
    pub year: String,
    pub director: String,
    pub cast: String,
    /// Seconds.
    pub length: u32,
    /// Of a series, by the provider's number of the episode.
    pub episodes: HashMap<u64, Episode>,
    /// The age rating as the provider tells it, without the country it is from.
    pub age: String,
    /// The number at TMDB, or 0.
    pub tmdb: u64,
    /// When the provider added it, or its newest episode.
    pub added: i64,
    /// The `MADE` it was read with. An older answer may lack something.
    made: u32,
    /// Where a description was looked for that the provider lacks, as `Ask::looks`.
    looked: u8,
}

#[derive(Serialize, Deserialize, Default, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Episode {
    pub name: String,
    pub plot: String,
    pub length: u32,
    pub season: u16,
    pub number: u16,
    pub added: i64,
}

const MADE: u32 = 1;

/// What to ask about. Everything in it is already known to the provider.
#[derive(Clone)]
pub struct Ask {
    /// The key of the title or series, under which the answer is kept.
    pub key: String,
    pub what: What,
    /// For a public database, if the user has turned that on and the provider knows nothing.
    pub about: Option<About>,
    /// Where that is: 0 nowhere, 1 where no key is needed, and 2 at TMDB.
    pub looks: u8,
}

#[derive(Clone)]
pub enum What {
    /// The provider's number.
    Film(u64),
    /// Its name, and the number of its last episode in the playlist.
    Series(String, u64),
    /// The numbers that the provider's list has for the series, and that of its last episode or 0.
    Known(Vec<u64>, u64),
}

/// The provider's number of a title, from its key: "5" in "account/movie/5".
pub fn number(key: &str) -> Option<u64> {
    let mut parts = key.splitn(3, '/').skip(1);
    if parts.next()? == "link" { None } else { parts.next()?.parse().ok() }
}

fn text(v: &Value, max: usize) -> String {
    match v {
        Value::String(s) => tidy(&data::without_codes(s), max),
        Value::Number(n) => n.to_string(),
        Value::Array(a) => tidy(&a.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", "), max),
        _ => String::new(),
    }
}

/// Servers write lengths as seconds, as text, or as "01:58:00".
fn seconds(info: &Value) -> u32 {
    let number = |v: &Value| v.as_u64().or(v.as_str().and_then(|s| s.trim().parse().ok()));
    let clock = |s: &str| s.split(':').map(|p| p.trim().parse::<u64>().ok()).try_fold(0, |all, p| Some(all * 60 + p?)).filter(|_| s.contains(':'));
    let found = number(&info["duration_secs"]).filter(|s| *s > 0).or_else(|| info["duration"].as_str().and_then(clock));
    found.filter(|s| *s < 100_000).unwrap_or(0) as u32
}

/// Servers disagree on whether numbers are written as text.
fn whole(v: &Value) -> Option<u64> {
    v.as_u64().or(v.as_str().and_then(|s| s.trim().parse().ok()))
}

/// Seconds since 1970, if it is such a time and no date.
fn time(v: &Value) -> i64 {
    whole(v).filter(|t| (946_684_800..32_503_680_000).contains(t)).unwrap_or(0) as i64
}

fn read(info: &Value) -> Info {
    let first = |names: &[&str], max: usize| names.iter().map(|n| text(&info[*n], max)).find(|t| !t.is_empty()).unwrap_or_default();
    let date = first(&["releasedate", "releaseDate", "release_date", "year"], 40);
    let year = date.split(|c: char| !c.is_ascii_digit()).find(|p| p.len() == 4 && (p.starts_with("19") || p.starts_with("20"))).unwrap_or("");
    Info {
        plot: first(&["plot", "description", "overview"], 2000),
        genre: first(&["genre"], 80),
        year: year.to_string(),
        director: first(&["director"], 120),
        cast: first(&["cast", "actors"], 240),
        length: seconds(info),
        episodes: HashMap::new(),
        age: first(&["mpaa_rating", "age"], 12),
        tmdb: ["tmdb_id", "tmdb"].iter().find_map(|n| whole(&info[*n])).unwrap_or(0),
        added: 0,
        made: MADE,
        looked: 0,
    }
}

impl Info {
    /// Whether the provider has answered. What is only known from elsewhere is for now.
    pub fn to_keep(&self) -> bool {
        self.made > 0
    }
}

/// Some providers answer with an empty list about what they have nothing to tell of.
fn knows_nothing(answer: &Value) -> bool {
    answer.as_array().is_some_and(Vec::is_empty)
}

pub fn read_film(json: &[u8]) -> Option<Info> {
    let v: Value = serde_json::from_slice(json).ok()?;
    if knows_nothing(&v) {
        return Some(Info { made: MADE, ..Default::default() });
    }
    // An empty answer is a list instead of a table. That is an answer too.
    v.get("info").map(read).map(|i| Info { added: time(&v["movie_data"]["added"]), ..i })
}

/// The episodes in an answer about a series, each with the season it stands under, if that is told.
pub fn episodes(answer: &Value) -> impl Iterator<Item = (Option<u16>, &Value)> {
    // By season in a table, or a list of seasons.
    let seasons: Vec<(Option<u16>, &Value)> = match &answer["episodes"] {
        Value::Object(o) => o.iter().map(|(s, v)| (s.parse().ok(), v)).collect(),
        Value::Array(a) => a.iter().map(|v| (None, v)).collect(),
        _ => vec![],
    };
    seasons.into_iter().filter_map(|(s, v)| Some((s, v.as_array()?))).flat_map(|(s, v)| v.iter().map(move |e| (s, e)))
}

/// Season and number of an episode in it, 0 if it has no number.
pub fn place(under: Option<u16>, e: &Value) -> (u16, u16) {
    let number = |v: &Value| whole(v).and_then(|n| u16::try_from(n).ok()).filter(|n| *n < shows::WHOLE);
    (number(&e["season"]).or(under).unwrap_or(1), number(&e["episode_num"]).unwrap_or(0))
}

/// The provider's number of an episode in it.
pub fn episode_number(e: &Value) -> Option<u64> {
    e["id"].as_u64().or(e["id"].as_str().and_then(|s| s.parse().ok()))
}

pub fn read_series(json: &[u8]) -> Option<Info> {
    let v: Value = serde_json::from_slice(json).ok()?;
    if knows_nothing(&v) {
        return Some(Info { made: MADE, ..Default::default() });
    }
    let mut out = read(v.get("info")?);
    for (under, e) in episodes(&v) {
        let Some(id) = episode_number(e) else { continue };
        let title = text(&e["title"], 200);
        let mut found = read(&e["info"]);
        // Some fill in the text of the whole series for every episode.
        if found.plot == out.plot {
            found.plot.clear();
        }
        let ((season, number), added) = (place(under, e), time(&e["added"]));
        out.added = out.added.max(added);
        out.episodes.insert(id, Episode { name: shows::episode_name(&title).to_string(), plot: found.plot, length: found.length, season, number, added });
    }
    Some(out)
}

/// The provider's series by name, as numbers only: a hash of the name, and the number to ask with.
pub fn read_list(json: &[u8]) -> Option<Vec<(u64, u64)>> {
    #[derive(Deserialize)]
    struct Entry {
        #[serde(default)]
        name: Value,
        #[serde(default)]
        series_id: Value,
    }
    let list: Vec<Entry> = serde_json::from_slice(json).ok()?;
    let id = |v: &Value| v.as_u64().or(v.as_str().and_then(|s| s.parse().ok()));
    Some(list.iter().filter_map(|e| Some((name_hash(&data::without_codes(e.name.as_str()?)), id(&e.series_id)?))).collect())
}

fn name_hash(name: &str) -> u64 {
    data::hash(&shows::same(name))
}

fn folder() -> PathBuf {
    store::folder().join("info")
}

pub fn file(key: &str) -> PathBuf {
    folder().join(format!("{:016x}", data::hash(key)))
}

pub fn save<T: Serialize>(path: &std::path::Path, value: &T) {
    if let Some(sealed) = serde_json::to_vec(value).ok().and_then(|b| secret::seal(&store::folder(), &b)) {
        let _ = std::fs::create_dir_all(folder());
        let _ = store::write(path, &sealed);
    }
}

pub fn load<T: serde::de::DeserializeOwned>(path: &std::path::Path) -> Option<T> {
    serde_json::from_slice(&secret::open(&store::folder(), &std::fs::read(path).ok()?)?).ok()
}

fn older(path: &std::path::Path, days: u64) -> bool {
    let age = std::fs::metadata(path).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok());
    age.is_none_or(|a| a.as_secs() > days * DAY)
}

fn tidy_up() {
    let Ok(list) = std::fs::read_dir(folder()) else { return };
    let mut files: Vec<_> = list.flatten().filter_map(|f| Some((f.metadata().ok()?.modified().ok()?, f.path()))).collect();
    if files.len() > KEEP {
        files.sort();
        for (_, path) in &files[..files.len() - KEEP] {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// Removes everything that was saved about the titles of a playlist, or rather of all: the names of
/// the files do not tell whose they are, and what is needed is simply asked for again.
pub fn forget() {
    let _ = std::fs::remove_dir_all(folder());
}

struct Asker {
    account: Account,
    list: Option<Vec<(u64, u64)>>,
}

impl Asker {
    fn fetch(&self, action: &str) -> Option<Vec<u8>> {
        net::fetch_small(&format!("{}&action={action}", self.account.status_link()?))
    }

    /// The numbers under which the provider may know a series.
    fn series(&mut self, name: &str, quiet: bool) -> Option<Vec<u64>> {
        let path = folder().join(format!("series{}-{}", shows::RULES, self.account.id));
        let hash = name_hash(name);
        let of = |list: &[(u64, u64)]| list.iter().filter(|(h, _)| *h == hash).map(|(_, id)| *id).take(4).collect::<Vec<_>>();
        if self.list.is_none() {
            self.list = load(&path);
        }
        let known = self.list.as_deref().map(of).unwrap_or_default();
        if !known.is_empty() && !older(&path, 14) || self.list.is_some() && !older(&path, 1) {
            return Some(known);
        }
        // The list can be large, so not while a stream needs the connection.
        if quiet {
            return if known.is_empty() { None } else { Some(known) };
        }
        let link = format!("{}&action=get_series", self.account.status_link()?);
        let list = read_list(&net::fetch_bytes(&link).ok()?)?;
        save(&path, &list);
        let found = of(&list);
        self.list = Some(list);
        Some(found)
    }

    /// None if it could not be found out now.
    fn ask(&mut self, ask: &Ask, quiet: bool, key: Option<&str>) -> Option<Info> {
        let told = self.told(ask, quiet);
        complete(told, ask.looks, || {
            let (about, key) = (ask.about.as_ref()?, key?);
            std::thread::sleep(Duration::from_millis(600));
            finder::find_plot(about, key).ok().map(Option::unwrap_or_default)
        })
    }

    /// What the provider tells.
    fn told(&mut self, ask: &Ask, quiet: bool) -> Option<Info> {
        Some(match &ask.what {
            _ if self.account.status_link().is_none() => Info { made: MADE, ..Default::default() },
            What::Film(id) => read_film(&self.fetch(&format!("get_vod_info&vod_id={id}"))?)?,
            What::Series(name, last) => {
                let mut found = Info { made: MADE, ..Default::default() };
                for id in self.series(name, quiet)? {
                    let Some(info) = self.fetch(&format!("get_series_info&series_id={id}")).and_then(|j| read_series(&j)) else { continue };
                    // Two series can have the same name. The right one has the episode.
                    if info.episodes.contains_key(last) {
                        found = info;
                        break;
                    }
                }
                found
            }
            What::Known(series, _) => series.iter().take(4).find_map(|id| read_series(&self.fetch(&format!("get_series_info&series_id={id}"))?))?,
        })
    }
}

/// Adds a description from elsewhere where the provider has none. `find` gives nothing if nobody could
/// be asked, and an empty text if nobody knows one.
pub fn complete(told: Option<Info>, looks: u8, find: impl FnOnce() -> Option<String>) -> Option<Info> {
    // Without an answer from the provider this is not saved, so that it is asked again another time.
    let silent = told.is_none();
    let mut info = told.unwrap_or_default();
    if info.plot.is_empty()
        && let Some(plot) = find()
    {
        (info.plot, info.looked) = (tidy(&plot, 2000), looks);
    }
    (!silent || !info.plot.is_empty()).then_some(info)
}

/// Whether a saved answer is good enough. An empty one is asked again after a while, and so is that
/// of a series that has gone on.
fn fresh(info: &Info, ask: &Ask, path: &std::path::Path) -> bool {
    // Or the user has allowed to look elsewhere since then.
    if info.made < MADE || info.plot.is_empty() && info.looked < ask.looks {
        return false;
    }
    match &ask.what {
        What::Known(_, last) if *last > 0 && !info.episodes.contains_key(last) => !older(path, 2),
        What::Series(_, last) if !info.episodes.contains_key(last) => !older(path, 2),
        _ => !info.plot.is_empty() || !older(path, 14),
    }
}

struct Job {
    ask: Ask,
    account: Account,
    /// Only what is on the disk.
    saved: bool,
    quiet: bool,
    find: Option<String>,
}

type Jobs = Arc<(Mutex<Vec<Job>>, Condvar)>;

#[derive(Clone)]
enum State {
    /// Looked for on the disk, and not there or old.
    Unknown(Option<Arc<Info>>),
    Waiting,
    Known(Arc<Info>),
}

pub struct Infos {
    known: HashMap<String, State>,
    jobs: Jobs,
    inbox: mpsc::Receiver<(String, State)>,
    /// Asked for without an answer, and whether something played. Not again before that changes or
    /// something else is looked at.
    failed: Option<(String, bool)>,
    /// Whether to look elsewhere too, and with what key.
    find: Option<String>,
}

impl Infos {
    pub fn new(wake: impl Fn() + Send + 'static) -> Self {
        let jobs: Jobs = Default::default();
        let (out, inbox) = mpsc::channel();
        let list = jobs.clone();
        std::thread::spawn(move || {
            tidy_up();
            let mut asker = Asker { account: Account::default(), list: None };
            loop {
                let job = {
                    let mut todo = list.0.lock().unwrap();
                    loop {
                        match todo.pop() {
                            Some(j) => break j,
                            None => todo = list.1.wait(todo).unwrap(),
                        }
                    }
                };
                if asker.account != job.account {
                    asker = Asker { account: job.account.clone(), list: None };
                }
                let path = file(&job.ask.key);
                let had: Option<Info> = load(&path);
                let state = match had {
                    Some(i) if fresh(&i, &job.ask, &path) => State::Known(i.into()),
                    had if job.saved => State::Unknown(had.map(Arc::new)),
                    had => match asker.ask(&job.ask, job.quiet, job.find.as_deref()) {
                        Some(i) => {
                            if i.to_keep() {
                                save(&path, &i);
                            }
                            State::Known(i.into())
                        }
                        None => State::Unknown(had.map(Arc::new)),
                    },
                };
                if out.send((job.ask.key, state)).is_err() {
                    return;
                }
                wake();
            }
        });
        Self { known: HashMap::new(), jobs, inbox, failed: None, find: None }
    }

    /// Whether others may be asked where the provider has nothing, with this key. After a change what
    /// is known has to be looked at again.
    pub fn set_find(&mut self, find: Option<&str>) {
        if self.find.as_deref() != find {
            self.find = find.map(str::to_string);
            self.clear();
        }
    }

    pub fn clear(&mut self) {
        self.jobs.0.lock().unwrap().clear();
        self.known.clear();
        self.failed = None;
    }

    /// Call it once per frame. Whether there was an answer.
    pub fn update(&mut self) -> bool {
        let mut any = false;
        while let Ok((key, state)) = self.inbox.try_recv() {
            self.known.insert(key, state);
            any = true;
        }
        any
    }

    fn send(&mut self, job: Job) {
        let mut todo = self.jobs.0.lock().unwrap();
        self.known.insert(job.ask.key.clone(), State::Waiting);
        todo.push(job);
        if todo.len() > 40 {
            // Scrolled past.
            self.known.remove(&todo.remove(0).ask.key);
        }
        self.jobs.1.notify_one();
    }

    pub fn knows(&self, key: &str) -> bool {
        self.known.contains_key(key)
    }

    /// Whether an answer is on its way.
    pub fn waits(&self, key: &str) -> bool {
        matches!(self.known.get(key), Some(State::Waiting))
    }

    /// What is known without asking anyone. `ask` is only made if the disk has to be looked at.
    pub fn saved(&mut self, account: &Account, key: &str, ask: impl FnOnce() -> Option<Ask>) -> Option<Arc<Info>> {
        match self.known.get(key) {
            Some(State::Known(i)) => Some(i.clone()),
            Some(State::Unknown(i)) => i.clone(),
            Some(State::Waiting) => None,
            None => {
                if self.known.len() > 400 {
                    self.clear();
                }
                let ask = ask()?;
                self.send(Job { ask, account: account.clone(), saved: true, quiet: true, find: None });
                None
            }
        }
    }

    /// The user rests on this title: ask the provider if nothing is saved.
    pub fn rest_on(&mut self, account: &Account, ask: Ask, playing: bool, find: Option<&str>) {
        // Known, on its way, or tried a moment ago.
        if !matches!(self.known.get(&ask.key), Some(State::Unknown(_))) || self.failed.as_ref().is_some_and(|f| *f == (ask.key.clone(), playing)) {
            return;
        }
        self.failed = Some((ask.key.clone(), playing));
        let had = self.known.get(&ask.key).cloned();
        let key = ask.key.clone();
        self.send(Job { ask, account: account.clone(), saved: false, quiet: playing, find: find.map(str::to_string) });
        // What was there stays on screen meanwhile.
        if let Some(had @ State::Unknown(Some(_))) = had {
            self.known.insert(key, had);
        }
    }
}
