//! Posters, descriptions and age ratings from Wikipedia and Wikidata, which need neither a key nor an
//! account. Only asked if the user turns it on, and only told the name of a title and its year.
use crate::{accounts::escape, finder::{About, same}, net, now};
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicI64, Ordering};

/// What Wikipedia has about a film or series.
#[derive(Default, Clone, PartialEq, Debug)]
pub struct Page {
    pub cover: Option<String>,
    pub plot: Option<String>,
    /// What Wikidata calls it.
    pub item: Option<String>,
}

/// The fields for age ratings that Wikidata has, and the country of each: the film board of Finland, the
/// FSK in Germany, the BBFC in the United Kingdom, and the MPA in the United States.
const RATINGS: [(&str, &str); 4] = [("P5152", "FI"), ("P1981", "DE"), ("P2629", "GB"), ("P1657", "US")];

fn server(real: &str) -> String {
    std::env::var("IPANATV_FINDER").ok().filter(|_| cfg!(debug_assertions)).unwrap_or(real.into())
}

/// The page about this title among what was found. "2010 film by …" is how Wikipedia describes a film, and
/// "American television series" a series.
pub fn read_page(json: &[u8], about: &About) -> Option<Page> {
    let v: Value = serde_json::from_slice(json).ok()?;
    let mut pages: Vec<&Value> = v["query"]["pages"].as_array()?.iter().collect();
    pages.sort_by_key(|p| p["index"].as_u64().unwrap_or(u64::MAX));
    let fits = |p: &&&Value| {
        let what = p["description"].as_str().unwrap_or("").to_lowercase();
        let words: Vec<&str> = what.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
        let has = |w: &str| words.contains(&w);
        let year = words.iter().find(|w| w.len() == 4 && w.bytes().all(|b| b.is_ascii_digit())).copied().unwrap_or("");
        let right = if about.series {
            (has("series") || has("miniseries") || has("sitcom") || has("programme")) && !has("film") && !has("book") && !has("novel") && !has("episode")
        } else {
            // Not the people, songs and series of films.
            has("film") && !year.is_empty() && !["series", "director", "actor", "actress", "soundtrack", "album", "song", "character", "festival"].iter().any(|w| has(w))
        };
        // "Alex (2010 film)" is Alex.
        let name = p["title"].as_str().map(|t| t.split(" (").next().unwrap_or(t).to_string()).unwrap_or_default();
        right && same(about, [&Value::from(name), &Value::Null], &Value::from(year))
    };
    let p = pages.iter().find(fits)?;
    Some(Page {
        cover: p["thumbnail"]["source"].as_str().filter(|l| l.starts_with("http")).map(str::to_string),
        plot: p["extract"].as_str().map(str::trim).filter(|t| !t.is_empty()).map(|t| format!("{t} (From Wikipedia, CC BY-SA 4.0)")),
        item: p["pageprops"]["wikibase_item"].as_str().map(str::to_string),
    })
}

/// Until then they want no more questions, in seconds since 1970.
static BUSY: AtomicI64 = AtomicI64::new(0);

#[cfg(test)]
pub fn rested() {
    BUSY.store(0, Ordering::Relaxed);
}

fn ask(link: &str) -> Result<Vec<u8>, String> {
    if now() < BUSY.load(Ordering::Relaxed) {
        return Err("too many questions".into());
    }
    net::fetch_with(link, net::PROJECT, &[]).inspect_err(|e| {
        // They count by the minute.
        if e.contains("(429)") {
            BUSY.store(now() + 60, Ordering::Relaxed);
        }
    })
}

/// An error says nothing about whether there is such a page.
pub fn find(about: &About) -> Result<Option<Page>, String> {
    let year = about.year.map_or(String::new(), |y| format!(" {y}"));
    let words = format!("{} {}{year}", about.name, if about.series { "television series" } else { "film" });
    let link = format!("{}/w/api.php?action=query&format=json&formatversion=2&generator=search&gsrlimit=6&gsrsearch={}&prop=pageimages%7Cpageprops%7Cdescription%7Cextracts&piprop=thumbnail&pithumbsize=342&pilicense=any&pilimit=6&ppprop=wikibase_item&exintro=1&exchars=800&explaintext=1&exlimit=6", server("https://en.wikipedia.org"), escape(&words));
    Ok(read_page(&ask(&link)?, about))
}

/// The ratings of an item as Wikidata's names for them: country and item.
pub fn read_claims(json: &[u8], item: &str) -> Vec<(&'static str, String)> {
    let v: Value = serde_json::from_slice(json).unwrap_or_default();
    let claims = &v["entities"][item]["claims"];
    let id = |c: &Value| c["mainsnak"]["datavalue"]["value"]["id"].as_str().map(str::to_string);
    // A title that was rated again has several. The one that counts is marked, or else the last one does.
    let best = |all: &Vec<Value>| all.iter().rev().filter(|c| c["rank"] != "deprecated").max_by_key(|c| c["rank"] == "preferred").and_then(id);
    RATINGS.iter().filter_map(|(field, country)| Some((*country, best(claims[field].as_array()?)?))).collect()
}

/// "FSK 12", "12A certificate" and "for ages 12 and up" are short: "12", "12A" and "12".
pub fn short(label: &str) -> Option<String> {
    let words: Vec<&str> = label.split([' ', ',', '(', ')']).filter(|w| !w.is_empty()).collect();
    let known = |w: &&&str| ["G", "PG", "R", "NC-17", "U", "Uc", "X", "S", "K"].contains(*w);
    let age = words.iter().find(|w| w.len() <= 5 && w.contains(|c: char| c.is_ascii_digit()));
    match age.or_else(|| words.iter().find(known)) {
        Some(w) => Some(w.to_string()),
        None if label.contains("all") => Some("for all ages".into()),
        None => None,
    }
}

/// The names of items, by item.
pub fn read_labels(json: &[u8]) -> BTreeMap<String, String> {
    let v: Value = serde_json::from_slice(json).unwrap_or_default();
    v["entities"].as_object().into_iter().flatten().filter_map(|(id, e)| Some((id.clone(), e["labels"]["en"]["value"].as_str()?.to_string()))).collect()
}

/// The age ratings of a title, by country.
pub fn ages(about: &About) -> Result<BTreeMap<String, String>, String> {
    let Some(item) = find(about)?.and_then(|p| p.item).filter(|i| i.bytes().all(|b| b.is_ascii_alphanumeric())) else { return Ok(BTreeMap::new()) };
    let base = format!("{}/w/api.php?action=wbgetentities&format=json", server("https://www.wikidata.org"));
    let rated = read_claims(&ask(&format!("{base}&props=claims&ids={item}"))?, &item);
    if rated.is_empty() {
        return Ok(BTreeMap::new());
    }
    let mut ids: Vec<&str> = rated.iter().map(|r| r.1.as_str()).collect();
    ids.sort();
    ids.dedup();
    let names = read_labels(&ask(&format!("{base}&props=labels&languages=en&ids={}", ids.join("%7C")))?);
    Ok(rated.iter().filter_map(|(country, id)| Some((country.to_string(), short(names.get(id)?)?))).collect())
}
