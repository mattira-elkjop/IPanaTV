//! Covers from public film databases, for titles whose own cover is missing. Off unless the user
//! turns it on, because it sends the names of the titles that are looked at. Nothing else is sent.
use crate::{accounts::escape, data, net, order, shows};
use serde_json::Value;

#[derive(Clone, PartialEq, Debug)]
pub struct About {
    pub series: bool,
    pub name: String,
    pub year: Option<u16>,
}

impl About {
    pub fn show(name: &str) -> Option<About> {
        // A nameless series can't be found by name.
        if name.starts_with('(') { None } else { Self::new(true, name) }
    }
    pub fn film(title: &str) -> Option<About> {
        Self::new(false, title)
    }
    fn new(series: bool, title: &str) -> Option<About> {
        let year = order::year(title);
        // "SE - Film (2024) 4K" is "Film".
        let code = |s: &str| (2..=4).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_uppercase());
        let rest = [" - ", ": ", "| ", " |"].iter().find_map(|m| title.split_once(m).filter(|(c, _)| code(c.trim_matches(['|', ' ', '['])))).map_or(title, |(_, r)| r);
        let main = rest.split(['(', '[']).next().unwrap_or("");
        let main = if main.trim().is_empty() { rest } else { main };
        let main = data::without_quality(main);
        let name = year.and_then(|y| main.strip_suffix(&y.to_string())).map(str::trim).filter(|m| !m.is_empty()).unwrap_or(&main).to_string();
        (!name.is_empty()).then_some(About { series, name, year })
    }
    /// Under this name the answer is remembered. It depends on which service was asked.
    pub fn id(&self, key: &str) -> String {
        let from = if key.is_empty() { "tvmaze" } else { "tmdb" };
        format!("find:{from}:{}:{}:{}", if self.series { "tv" } else { "film" }, shows::plain(&self.name), self.year.unwrap_or(0))
    }
    /// Without a key only series can be found.
    pub fn possible(&self, key: &str) -> bool {
        self.series || !key.is_empty()
    }
}

/// Whether what was found is what was meant. A wrong cover is worse than none.
fn same(about: &About, names: [&Value; 2], date: &Value) -> bool {
    let year: Option<u16> = date.as_str().and_then(|d| d.get(..4)?.parse().ok());
    let near = match (about.year, year) {
        (Some(a), Some(b)) => a.abs_diff(b) <= 1,
        _ => true,
    };
    near && names.iter().filter_map(|n| n.as_str()).any(|n| shows::plain(n) == shows::plain(&about.name))
}

pub fn read_tvmaze(json: &[u8], about: &About) -> Option<String> {
    let v: Value = serde_json::from_slice(json).ok()?;
    let show = v.as_array()?.iter().map(|r| &r["show"]).find(|s| same(about, [&s["name"], &Value::Null], &s["premiered"]) && s["image"]["medium"].is_string())?;
    Some(show["image"]["medium"].as_str()?.to_string())
}

pub fn read_tmdb(json: &[u8], about: &About) -> Option<String> {
    let v: Value = serde_json::from_slice(json).ok()?;
    let (names, date) = if about.series { (["name", "original_name"], "first_air_date") } else { (["title", "original_title"], "release_date") };
    let fits = |r: &&Value| same(about, names.map(|n| &r[n]), &r[date]) && r["poster_path"].is_string();
    let path = v["results"].as_array()?.iter().find(fits)?["poster_path"].as_str()?;
    Some(format!("https://image.tmdb.org/t/p/w342{path}"))
}

/// The address of a cover, or `None` if there is none. An error says nothing about that.
pub fn find(about: &About, key: &str) -> Result<Option<String>, String> {
    let test = std::env::var("IPANATV_FINDER").ok().filter(|_| cfg!(debug_assertions));
    let name = escape(&about.name);
    if key.is_empty() {
        let server = test.as_deref().unwrap_or("https://api.tvmaze.com");
        let answer = net::fetch_bytes(&format!("{server}/search/shows?q={name}"))?;
        return Ok(read_tvmaze(&answer, about));
    }
    let server = test.as_deref().unwrap_or("https://api.themoviedb.org");
    let kind = if about.series { "tv" } else { "movie" };
    let answer = net::fetch_bytes(&format!("{server}/3/search/{kind}?api_key={}&query={name}", escape(key)))?;
    Ok(read_tmdb(&answer, about))
}
