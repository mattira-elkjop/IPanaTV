//! Age ratings and scores from public film databases, for the title that the user stays on. Off unless
//! turned on, because it sends the names of those titles. Both services want a free key of the user's own:
//! TMDB for the age ratings of each country, OMDb for the scores of IMDb and Rotten Tomatoes.
use crate::accounts::escape;
use crate::finder::{self, About};
use crate::wiki;
use crate::{info, net, now, shows};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, mpsc};

/// An answer is asked for again after this, when somebody looks at the title. Scores change.
const OLD: i64 = 14 * 86_400;

/// TMDB gives two codes, and only the short one is meant.
pub const TOKEN: &str = "That is the long “API Read Access Token”. The short “API Key” beside it is needed";

pub fn is_token(key: &str) -> bool {
    key.contains('.') || key.len() > 64
}

/// By its code, and how it is called.
pub const COUNTRIES: [(&str, &str); 58] = [
    ("AR", "Argentina"), ("AU", "Australia"), ("AT", "Austria"), ("BE", "Belgium"), ("BR", "Brazil"), ("BG", "Bulgaria"), ("CA", "Canada"), ("CL", "Chile"), ("CN", "China"),
    ("CO", "Colombia"), ("HR", "Croatia"), ("CY", "Cyprus"), ("CZ", "Czechia"), ("DK", "Denmark"), ("EG", "Egypt"), ("EE", "Estonia"), ("FI", "Finland"), ("FR", "France"),
    ("DE", "Germany"), ("GR", "Greece"), ("HK", "Hong Kong"), ("HU", "Hungary"), ("IS", "Iceland"), ("IN", "India"), ("ID", "Indonesia"), ("IE", "Ireland"), ("IL", "Israel"),
    ("IT", "Italy"), ("JP", "Japan"), ("LV", "Latvia"), ("LT", "Lithuania"), ("LU", "Luxembourg"), ("MY", "Malaysia"), ("MT", "Malta"), ("MX", "Mexico"), ("NL", "the Netherlands"),
    ("NZ", "New Zealand"), ("NO", "Norway"), ("PH", "the Philippines"), ("PL", "Poland"), ("PT", "Portugal"), ("RO", "Romania"), ("RU", "Russia"), ("SA", "Saudi Arabia"),
    ("RS", "Serbia"), ("SG", "Singapore"), ("SK", "Slovakia"), ("SI", "Slovenia"), ("ZA", "South Africa"), ("KR", "South Korea"), ("ES", "Spain"), ("SE", "Sweden"),
    ("CH", "Switzerland"), ("TW", "Taiwan"), ("TH", "Thailand"), ("TR", "Türkiye"), ("GB", "the United Kingdom"), ("US", "the United States"),
];
/// Whose rating is shown if the user's own country has none: ages as numbers, and the one that has most.
const OTHERS: [&str; 5] = ["GB", "DE", "SE", "NL", "US"];

/// "Finland", or the code itself.
pub fn country(code: &str) -> &str {
    COUNTRIES.iter().find(|c| c.0 == code).map_or(code, |c| c.1)
}

/// What the user wants to know, and with which keys.
#[derive(Clone, PartialEq, Default)]
pub struct Look {
    pub ages: bool,
    pub scores: bool,
    pub tmdb: String,
    pub omdb: String,
}

impl Look {
    pub fn on(&self) -> bool {
        self.wants_ages() || self.wants_scores()
    }
    fn wants_ages(&self) -> bool {
        self.ages
    }
    fn wants_scores(&self) -> bool {
        self.scores && !self.omdb.is_empty()
    }
}

/// What is known of a film or series.
#[derive(Serialize, Deserialize, Default, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Rated {
    /// By the code of the country.
    pub ages: BTreeMap<String, String>,
    /// "7.8" and "91%".
    pub imdb: String,
    pub tomatoes: String,
    /// The score of each episode at IMDb, by season and number.
    pub seasons: BTreeMap<u16, BTreeMap<u16, String>>,
    /// What IMDb calls it.
    id: String,
    /// When each was asked for.
    aged: i64,
    scored: i64,
    counted: BTreeMap<u16, i64>,
}

impl Rated {
    /// What there is to say about it. `place` is that of an episode, and `own` what the provider tells.
    pub fn facts(&self, look: &Look, region: &str, place: Option<(u16, u16)>, own: &str) -> Vec<String> {
        let mut out = vec![];
        if look.ages {
            let other = || OTHERS.iter().find_map(|c| self.ages.get_key_value(*c)).or_else(|| self.ages.iter().next());
            out.extend(match self.ages.get(region) {
                Some(age) => Some(format!("Rated {age}")),
                None => match other() {
                    Some((c, age)) => Some(format!("Rated {age} in {}", country(c))),
                    None if is_rating(own) => Some(format!("Rated {own} by your provider")),
                    None => None,
                },
            });
        }
        if look.scores {
            match place.map(|(s, n)| self.seasons.get(&s).and_then(|e| e.get(&n))) {
                Some(Some(score)) => out.push(format!("IMDb {score}")),
                // Better that of the whole series than none, if it says so.
                Some(None) if !self.imdb.is_empty() => out.push(format!("IMDb {} for the series", self.imdb)),
                None if !self.imdb.is_empty() => out.push(format!("IMDb {}", self.imdb)),
                _ => {}
            }
            if place.is_none() && !self.tomatoes.is_empty() {
                out.push(format!("Rotten Tomatoes {}", self.tomatoes.replace('%', " %")));
            }
        }
        out
    }

    fn lacks(&self, look: &Look, season: Option<u16>) -> bool {
        let old = |at: i64| now() - at > OLD;
        look.wants_ages() && old(self.aged) || look.wants_scores() && (old(self.scored) || self.lacks_season(season))
    }
    fn lacks_season(&self, season: Option<u16>) -> bool {
        season.is_some_and(|s| !self.id.is_empty() && now() - self.counted.get(&s).copied().unwrap_or(0) > OLD)
    }
}

fn is_rating(text: &str) -> bool {
    !text.is_empty() && text.chars().count() <= 12 && !["0", "nr", "n/a", "not rated", "unrated", "null", "none"].contains(&text.to_lowercase().as_str())
}

/// The age ratings of each country, and the title's name at IMDb.
pub fn read_ages(json: &[u8]) -> Option<(BTreeMap<String, String>, String)> {
    let v: Value = serde_json::from_slice(json).ok()?;
    let mut ages = BTreeMap::new();
    let mut add = |c: &Value, age: Option<&str>| {
        if let (Some(c), Some(age)) = (c["iso_3166_1"].as_str(), age.map(str::trim).filter(|a| is_rating(a))) {
            ages.entry(c.to_string()).or_insert(age.to_string());
        }
    };
    for c in v["content_ratings"]["results"].as_array().into_iter().flatten() {
        add(c, c["rating"].as_str());
    }
    for c in v["release_dates"]["results"].as_array().into_iter().flatten() {
        // The one for cinemas, or else any.
        let all: Vec<&Value> = c["release_dates"].as_array().into_iter().flatten().filter(|r| r["certification"].as_str().is_some_and(|a| is_rating(a.trim()))).collect();
        add(c, all.iter().find(|r| r["type"] == 3).or(all.first()).and_then(|r| r["certification"].as_str()));
    }
    let id = v["imdb_id"].as_str().or(v["external_ids"]["imdb_id"].as_str()).unwrap_or("");
    Some((ages, id.to_string()))
}

fn score(v: &Value) -> String {
    v.as_str().filter(|s| s.parse::<f32>().is_ok()).unwrap_or("").to_string()
}

/// The scores at IMDb and Rotten Tomatoes, and the name at IMDb. None if it is not the title that was meant.
pub fn read_scores(json: &[u8], about: Option<&About>) -> Option<(String, String, String)> {
    let v: Value = serde_json::from_slice(json).ok()?;
    if v["Response"] != "True" || about.is_some_and(|a| !finder::same(a, [&v["Title"], &Value::Null], &v["Year"])) {
        return None;
    }
    let tomatoes = v["Ratings"].as_array().into_iter().flatten().find(|r| r["Source"] == "Rotten Tomatoes").and_then(|r| r["Value"].as_str()).filter(|r| r.ends_with('%')).unwrap_or("");
    Some((score(&v["imdbRating"]), tomatoes.into(), v["imdbID"].as_str().unwrap_or("").into()))
}

/// The scores of a season's episodes, by number.
pub fn read_season(json: &[u8]) -> Option<BTreeMap<u16, String>> {
    let v: Value = serde_json::from_slice(json).ok()?;
    let number = |v: &Value| v.as_str().and_then(|s| s.parse().ok()).or(v.as_u64().and_then(|n| n.try_into().ok()));
    Some(v["Episodes"].as_array()?.iter().filter_map(|e| Some((number(&e["Episode"])?, Some(score(&e["imdbRating"])).filter(|s| !s.is_empty())?))).collect())
}

/// What to ask about.
#[derive(Clone)]
pub struct Ask {
    pub about: About,
    /// The number at TMDB, if the provider tells it, or 0.
    pub tmdb: u64,
    /// The season of the episode that is looked at.
    pub season: Option<u16>,
}

impl Ask {
    /// All copies of a film share an answer.
    fn id(&self, look: &Look) -> String {
        // The two sources differ, so another key is another question.
        format!("rated{}:{}:{}:{}", if look.tmdb.is_empty() { "-free" } else { "" }, if self.about.series { "tv" } else { "film" }, shows::plain(&self.about.name), self.about.year.unwrap_or(0))
    }
}

/// What went wrong with a service.
type Problem = Option<&'static str>;
const NO_TMDB: &str = "TMDB did not accept the key. Check it in the settings";
const NO_OMDB: &str = "OMDb did not accept the key, or its limit for today is reached";

/// An error of a service, if it is about the key. Others pass by themselves.
fn refused(e: String, says: &'static str) -> Problem {
    e.contains("(401)").then_some(says)
}

fn server(real: &str) -> String {
    std::env::var("IPANATV_FINDER").ok().filter(|_| cfg!(debug_assertions)).unwrap_or(real.into())
}

/// Fills in what is missing. What can't be asked now stays as it was.
fn fetch(ask: &Ask, look: &Look, had: &mut Rated) -> Problem {
    let mut problem = None;
    if look.wants_ages() && now() - had.aged > OLD {
        match ages(ask, &look.tmdb) {
            Ok((ages, id)) => {
                (had.ages, had.aged) = (ages, now());
                if !id.is_empty() {
                    had.id = id;
                }
            }
            Err(e) => problem = refused(e, NO_TMDB),
        }
    }
    if look.wants_scores() {
        let link = |rest: String| format!("{}/?apikey={}&{rest}", server("https://www.omdbapi.com"), escape(&look.omdb));
        if now() - had.scored > OLD {
            match scores(ask, &had.id, &link) {
                Ok(found) => {
                    had.scored = now();
                    if let Some((imdb, tomatoes, id)) = found {
                        (had.imdb, had.tomatoes) = (imdb, tomatoes);
                        if !id.is_empty() {
                            had.id = id;
                        }
                    }
                }
                Err(e) => problem = refused(e, NO_OMDB).or(problem),
            }
        }
        if let Some(s) = ask.season.filter(|s| had.lacks_season(Some(*s))) {
            match net::fetch_bytes(&link(format!("i={}&Season={s}", escape(&had.id)))) {
                Ok(answer) => {
                    had.counted.insert(s, now());
                    if let Some(all) = read_season(&answer) {
                        had.seasons.insert(s, all);
                    }
                }
                Err(e) => problem = refused(e, NO_OMDB).or(problem),
            }
        }
    }
    problem
}

fn ages(ask: &Ask, key: &str) -> Result<(BTreeMap<String, String>, String), String> {
    if key.is_empty() {
        return Ok((wiki::ages(&ask.about)?, String::new()));
    }
    let (kind, more) = if ask.about.series { ("tv", "content_ratings") } else { ("movie", "release_dates") };
    let of = |id: u64| {
        let link = format!("{}/3/{kind}/{id}?api_key={}&append_to_response={more},external_ids", server("https://api.themoviedb.org"), escape(key));
        read_ages(&net::fetch_bytes(&link)?).ok_or("an unexpected answer".to_string())
    };
    // The provider's number may be wrong or out of date.
    if ask.tmdb > 0 {
        match of(ask.tmdb) {
            Err(e) if e.contains("(404)") => {}
            other => return other,
        }
    }
    finder::find_number(&ask.about, key)?.map_or(Ok(Default::default()), of)
}

type Scores = Option<(String, String, String)>;

fn scores(ask: &Ask, id: &str, link: &dyn Fn(String) -> String) -> Result<Scores, String> {
    if !id.is_empty() {
        return Ok(read_scores(&net::fetch_bytes(&link(format!("i={}", escape(id))))?, None));
    }
    let a = &ask.about;
    let by = format!("t={}&type={}", escape(&a.name), if a.series { "series" } else { "movie" });
    let find = |by: String| Ok::<_, String>(read_scores(&net::fetch_bytes(&link(by))?, Some(a)));
    if let Some(y) = a.year
        && let Some(found) = find(format!("{by}&y={y}"))?
    {
        return Ok(Some(found));
    }
    // A year may be off by one.
    find(by)
}

struct Job {
    ask: Ask,
    look: Look,
    /// Only what is on the disk.
    saved: bool,
}

#[derive(Default)]
struct State {
    had: Option<Arc<Rated>>,
    waits: bool,
    /// The seasons it was asked for, so that a failure is not repeated at once.
    tried: HashSet<Option<u16>>,
}

pub struct Ratings {
    known: HashMap<String, State>,
    jobs: mpsc::Sender<Job>,
    inbox: mpsc::Receiver<(String, Rated, bool, Problem)>,
    look: Look,
    /// What to tell the user in the settings.
    pub problem: Problem,
}

impl Ratings {
    pub fn new(wake: impl Fn() + Send + 'static) -> Self {
        let (jobs, todo) = mpsc::channel::<Job>();
        let (out, inbox) = mpsc::channel();
        std::thread::spawn(move || {
            while let Ok(job) = todo.recv() {
                let id = job.ask.id(&job.look);
                let path = info::file(&id);
                let mut rated: Rated = info::load(&path).unwrap_or_default();
                let ask = !job.saved && rated.lacks(&job.look, job.ask.season);
                let mut problem = None;
                if ask {
                    let before = rated.clone();
                    problem = fetch(&job.ask, &job.look, &mut rated);
                    if rated != before {
                        info::save(&path, &rated);
                    }
                }
                if out.send((id, rated, ask, problem)).is_err() {
                    return;
                }
                wake();
            }
        });
        Self { known: HashMap::new(), jobs, inbox, look: Look::default(), problem: None }
    }

    pub fn clear(&mut self) {
        self.known.clear();
        self.problem = None;
    }

    /// Whether there was an answer.
    pub fn update(&mut self) -> bool {
        let mut any = false;
        while let Ok((id, rated, asked, problem)) = self.inbox.try_recv() {
            let state = self.known.entry(id).or_default();
            (state.had, state.waits, any) = (Some(rated.into()), false, true);
            if asked {
                self.problem = problem;
            }
        }
        any
    }

    /// What is known, and whether an answer is on its way. The services are only asked with `ask`: when
    /// the user stays on the title.
    pub fn get(&mut self, what: &Ask, look: &Look, ask: bool) -> (Option<Arc<Rated>>, bool) {
        if !look.on() {
            return (None, false);
        }
        if self.look != *look {
            self.clear();
            self.look = look.clone();
        }
        if self.known.len() > 400 {
            self.known.clear();
        }
        let state = self.known.entry(what.id(look)).or_default();
        let first = state.had.is_none();
        let lacks = || state.had.as_ref().is_some_and(|h| h.lacks(look, what.season));
        if !state.waits && (first || ask && !state.tried.contains(&what.season) && lacks()) {
            if !first {
                state.tried.insert(what.season);
            }
            state.waits = self.jobs.send(Job { ask: what.clone(), look: look.clone(), saved: first }).is_ok();
        }
        (state.had.clone(), state.waits)
    }
}
