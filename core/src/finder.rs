//! Covers and descriptions from public film databases, for titles that lack their own. Off unless the user
//! turns it on, because it sends the names of the titles that are looked at. Nothing else is sent.
use crate::{accounts::escape, data, info, net, now, order, shows, wiki};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, PartialEq, Debug)]
pub struct About {
    pub series: bool,
    pub name: String,
    pub year: Option<u16>,
}

impl About {
    /// What to look for if a title lacks something of its own. An episode gets that of its series.
    pub fn of(list: &data::Playlist, n: usize) -> Option<About> {
        match (list.show_of(n), list.item(n)) {
            (Some(show), _) => About::show(&list.shows[show].name),
            (None, i) if i.is_live() => None,
            (None, i) => About::film(i.title),
        }
    }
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
        let from = if key.is_empty() { "free" } else { "tmdb" };
        format!("find:{from}:{}:{}:{}", if self.series { "tv" } else { "film" }, shows::plain(&self.name), self.year.unwrap_or(0))
    }
    /// As text for an app that isn't written in Rust, and back. The answer depends on which service is
    /// asked, so that is in it too. The key is not.
    pub fn text(&self, key: &str) -> String {
        let from = if key.is_empty() { "free" } else { "tmdb" };
        format!("{from}\t{}\t{}\t{}", if self.series { "tv" } else { "film" }, self.year.unwrap_or(0), self.name)
    }
    pub fn from_text(text: &str) -> Option<About> {
        let mut f = text.splitn(4, '\t').skip(1);
        let (kind, year, name) = (f.next()?, f.next()?.parse().ok()?, f.next()?);
        (!name.is_empty()).then(|| About { series: kind == "tv", name: name.into(), year: Some(year).filter(|y| *y > 0) })
    }
}

/// Whether what was found is what was meant. A wrong cover is worse than none.
pub fn same(about: &About, names: [&Value; 2], date: &Value) -> bool {
    let year: Option<u16> = date.as_str().and_then(|d| d.get(..4)?.parse().ok());
    let near = match (about.year, year) {
        (Some(a), Some(b)) => a.abs_diff(b) <= 1,
        _ => true,
    };
    near && names.iter().filter_map(|n| n.as_str()).any(|n| shows::plain(n) == shows::plain(&about.name) || is_sequel(about, n))
}

/// "Home Alone 2" is the film with the full name "Home Alone 2: Lost in New York".
pub fn is_sequel(about: &About, full: &str) -> bool {
    let name = shows::plain(&about.name);
    let numbered = name.rsplit_once(' ').is_some_and(|(_, n)| n.len() <= 2 && n.bytes().all(|b| b.is_ascii_digit()));
    !about.series && numbered && [": ", " - ", " – "].iter().any(|m| full.split_once(m).is_some_and(|(first, _)| shows::plain(first) == name))
}

/// What a service knows about a title.
#[derive(Clone, Copy, PartialEq)]
pub enum Want {
    /// The address of its cover.
    Cover,
    /// What it is about.
    Plot,
    /// What TMDB calls it.
    Number,
}

pub fn read_tvmaze(json: &[u8], about: &About, want: Want) -> Option<String> {
    let v: Value = serde_json::from_slice(json).ok()?;
    let of = |s: &Value| match want {
        Want::Cover => s["image"]["medium"].as_str().map(str::to_string),
        Want::Plot => s["summary"].as_str().map(without_tags),
        Want::Number => None,
    };
    v.as_array()?.iter().map(|r| &r["show"]).filter(|s| same(about, [&s["name"], &Value::Null], &s["premiered"])).find_map(of)
}

/// "<p>A <b>word</b></p>" is "A word".
fn without_tags(html: &str) -> String {
    let text: String = html.split('<').enumerate().map(|(n, p)| if n == 0 { p } else { p.split_once('>').map_or("", |(_, r)| r) }).collect();
    data::without_codes(&text).into_owned()
}

pub fn read_tmdb(json: &[u8], about: &About, want: Want) -> Option<String> {
    let v: Value = serde_json::from_slice(json).ok()?;
    let (names, date) = if about.series { (["name", "original_name"], "first_air_date") } else { (["title", "original_title"], "release_date") };
    let of = |r: &Value| match want {
        Want::Cover => r["poster_path"].as_str().map(|p| format!("https://image.tmdb.org/t/p/w342{p}")),
        Want::Plot => r["overview"].as_str().filter(|t| !t.is_empty()).map(str::to_string),
        Want::Number => r["id"].as_u64().map(|n| n.to_string()),
    };
    v["results"].as_array()?.iter().filter(|r| same(about, names.map(|n| &r[n]), &r[date])).find_map(of)
}

/// The address of a cover, or `None` if there is none. An error says nothing about that.
pub fn find(about: &About, key: &str) -> Result<Option<String>, String> {
    ask(about, key, Want::Cover)
}

/// Where a cover was found, or that there is none, for an app that keeps no images by itself.
#[derive(Serialize, Deserialize)]
struct Found {
    link: Option<String>,
    at: i64,
}

fn found_file(about: &About, key: &str) -> std::path::PathBuf {
    info::file(&format!("cover:{}", about.id(key)))
}

/// What was found in the last month, without asking anyone. `None` if it has to be looked for.
pub fn found(about: &About, key: &str) -> Option<Option<String>> {
    let f: Found = info::load(&found_file(about, key))?;
    (0..30 * 86_400).contains(&(now() - f.at)).then_some(f.link)
}

/// Like `find`, and keeps the answer for `found`.
pub fn find_and_keep(about: &About, key: &str) -> Result<Option<String>, String> {
    let link = find(about, key)?;
    keep(about, key, link.clone(), now());
    Ok(link)
}

pub fn keep(about: &About, key: &str, link: Option<String>, at: i64) {
    info::save(&found_file(about, key), &Found { link, at });
}

/// The number at TMDB, for which there has to be a key.
pub fn find_number(about: &About, key: &str) -> Result<Option<u64>, String> {
    Ok(ask(about, key, Want::Number)?.and_then(|n| n.parse().ok()))
}

pub fn find_plot(about: &About, key: &str) -> Result<Option<String>, String> {
    ask(about, key, Want::Plot)
}

fn ask(about: &About, key: &str, want: Want) -> Result<Option<String>, String> {
    let test = std::env::var("IPANATV_FINDER").ok().filter(|_| cfg!(debug_assertions));
    let name = escape(&about.name);
    if key.is_empty() {
        if about.series {
            let server = test.as_deref().unwrap_or("https://api.tvmaze.com");
            let found = read_tvmaze(&net::fetch_bytes(&format!("{server}/search/shows?q={name}"))?, about, want);
            if found.is_some() {
                return Ok(found);
            }
        }
        let page = wiki::find(about)?.unwrap_or_default();
        return Ok(match want {
            Want::Cover => page.cover,
            Want::Plot => page.plot,
            Want::Number => None,
        });
    }
    let server = test.as_deref().unwrap_or("https://api.themoviedb.org");
    let kind = if about.series { "tv" } else { "movie" };
    let answer = net::fetch_bytes(&format!("{server}/3/search/{kind}?api_key={}&query={name}", escape(key)))?;
    Ok(read_tmdb(&answer, about, want))
}
