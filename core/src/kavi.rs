//! Finland's age ratings, from the public register of KAVI, the authority that keeps them. It needs neither
//! a key nor an account, knows single episodes too, and is only asked if the country for age ratings is
//! Finland. It is only told the name of a title.
use crate::{accounts::escape, finder::{self, About}, net, shows::plain};
use serde_json::Value;
use std::collections::BTreeMap;

fn server() -> String {
    std::env::var("IPANATV_FINDER").ok().filter(|_| cfg!(debug_assertions)).unwrap_or("https://luokittelu.kavi.fi".into())
}

/// The register finds names that have words which begin like all of these. Signs between words differ from
/// one list to another. A single word has to be the whole name, or "It" would find hundreds.
fn words(name: &str, whole: bool) -> String {
    let all: Vec<String> = name.split_whitespace().map(|w| w.trim_matches(|c: char| !c.is_alphanumeric()).replace('"', "").to_lowercase()).filter(|w| !w.is_empty()).collect();
    if all.len() == 1 && whole { format!("\"{}\"", all[0]) } else { all.join(" ") }
}

fn ask(name: &str, kind: &str, whole: bool) -> Result<Vec<Value>, String> {
    let words = words(name, whole);
    if words.is_empty() {
        return Ok(vec![]);
    }
    let answer = net::fetch_with(&format!("{}/agelimit/{}?type={kind}", server(), escape(&words)), net::PROJECT, &[])?;
    serde_json::from_slice(&answer).map_err(|_| "an unexpected answer".to_string())
}

/// The register leaves the age out if a programme is for everybody. For films from before 2012, when the
/// law changed, that may also mean that it isn't known.
fn age(v: &Value) -> Option<String> {
    match v["agelimit"].as_u64() {
        Some(age) => Some(age.to_string()),
        None if v["type"] != "movie" || v["registrationDate"].as_str().is_some_and(|d| d >= "2012") => Some("for all ages".into()),
        None => None,
    }
}

/// The rating of a film or a whole series among what was found.
pub fn read(all: &[Value], about: &About) -> Option<String> {
    let name = plain(&about.name);
    // How well it fits: the whole name, the name without "(director's cut)", or the first part of a sequel's.
    let fit = |v: &Value| {
        let names = [&v["name"], &v["nameFi"], &v["nameSv"]].into_iter().chain(v["nameOthers"].as_array().into_iter().flatten()).filter_map(|n| n.as_str());
        names.filter_map(|n| {
            let main = n.split(" (").next().unwrap_or(n);
            if plain(n) == name { Some(0) } else if plain(main) == name { Some(1) } else if finder::is_sequel(about, main) { Some(2) } else { None }
        }).min()
    };
    let year = |v: &Value| v["year"].as_u64().and_then(|y| u16::try_from(y).ok());
    let apart = |v: &Value| about.year.zip(year(v)).map_or(0, |(a, b)| a.abs_diff(b));
    let fitting: Vec<(u16, u16, &Value)> = all.iter().filter_map(|v| Some((fit(v)?, apart(v), v))).filter(|f| f.1 <= 1).collect();
    let best = fitting.iter().map(|f| (f.0, f.1)).min()?;
    // Rated again, the newest counts. Of different ones with the same name, the strictest.
    let mut newest: BTreeMap<Option<u16>, &Value> = BTreeMap::new();
    for (_, _, v) in fitting.iter().filter(|f| (f.0, f.1) == best) {
        let had = newest.entry(year(v)).or_insert(v);
        let day = |v: &Value| v["registrationDate"].as_str().unwrap_or("").to_string();
        if day(v) > day(had) || day(v) == day(had) && v["agelimit"].as_u64() > had["agelimit"].as_u64() {
            *had = v;
        }
    }
    newest.values().filter_map(|v| age(v)).max_by_key(|a| a.parse::<u32>().unwrap_or(0))
}

pub fn find(about: &About) -> Result<Option<String>, String> {
    Ok(read(&ask(&about.name, if about.series { "series" } else { "movie" }, true)?, about))
}

/// The ratings of episodes, by season and number.
pub fn read_episodes(all: &[Value], about: &About) -> BTreeMap<u16, BTreeMap<u16, String>> {
    let mut out: BTreeMap<u16, BTreeMap<u16, String>> = BTreeMap::new();
    let number = |v: &Value| v.as_u64().and_then(|n| u16::try_from(n).ok());
    for v in all.iter().filter(|v| v["series"].as_str().is_some_and(|s| plain(s) == plain(&about.name))) {
        if let (Some(season), Some(episode), Some(age)) = (number(&v["season"]), number(&v["episode"]), age(v)) {
            out.entry(season).or_default().insert(episode, age);
        }
    }
    out
}

/// At most a hundred come in one answer. Of a long series some are missing, and then the series' own is told.
pub fn episodes(about: &About) -> Result<BTreeMap<u16, BTreeMap<u16, String>>, String> {
    Ok(read_episodes(&ask(&about.name, "episode", false)?, about))
}
