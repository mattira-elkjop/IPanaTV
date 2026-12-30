//! Episodes of series that only the provider's own lists tell (Xtream, without a playlist file). Those
//! lists have just the names of all series, so the episodes come when a series is opened, and are kept.
use crate::accounts::Account;
use crate::data::{self, Playlist};
use crate::{info, net, portal, shows};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::time::Duration;

/// So many series that have changed are asked about with one refresh, for the sake of the server.
const MOST: usize = 60;

#[derive(Serialize, Deserialize, Default, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Episode {
    pub id: u64,
    pub season: u16,
    pub number: u16,
    pub name: String,
    /// The kind of file.
    pub kind: String,
    /// What a portal calls it.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub cmd: String,
}

#[derive(Serialize, Deserialize, Default, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Series {
    /// When the provider had changed it last, as its list told then.
    pub changed: i64,
    pub episodes: Vec<Episode>,
}

/// By the provider's number of the series.
#[derive(Serialize, Deserialize, Default, Clone, PartialEq, Debug)]
#[serde(transparent)]
pub struct Known(pub BTreeMap<u64, Series>);

impl Known {
    pub fn load(account: &Account) -> Self {
        info::load(&account.episodes_file()).unwrap_or_default()
    }
}

/// The episodes in an answer about one series. None if it is no such answer.
pub fn read(json: &[u8]) -> Option<Vec<Episode>> {
    let v: Value = serde_json::from_slice(json).ok()?;
    v.get("info").or(v.get("episodes"))?;
    let mut all: Vec<Episode> = info::episodes(&v).filter_map(|(season, e)| {
        let kind: String = e["container_extension"].as_str().unwrap_or("").chars().filter(char::is_ascii_alphanumeric).take(5).collect();
        let (season, number) = info::place(season, e);
        let title = data::without_codes(e["title"].as_str().unwrap_or("")).split_whitespace().collect::<Vec<_>>().join(" ");
        let name = if shows::place(&title).is_some() { shows::episode_name(&title).to_string() } else { title };
        Some(Episode { id: info::episode_number(e)?, season, number, name, kind: if kind.is_empty() { "mp4".into() } else { kind }, cmd: String::new() })
    }).collect();
    all.sort_by_key(|e| (e.season, e.number, e.id));
    Some(all)
}

fn ask(account: &Account, id: u64, changed: i64) -> Option<Series> {
    if portal::has(account) {
        return Some(Series { changed, episodes: portal::episodes(account, id)? });
    }
    let link = format!("{}&action=get_series_info&series_id={id}", account.status_link()?);
    Some(Series { changed, episodes: read(&net::fetch_small(&link)?)? })
}

/// Asks for the episodes of these series, each with when it was changed. False if none came.
pub fn fetch(account: &Account, series: &[(u64, i64)]) -> bool {
    let mut known = Known::load(account);
    let mut any = false;
    for (id, changed) in series {
        if let Some(s) = ask(account, *id, *changed) {
            (_, any) = (known.0.insert(*id, s), true);
        }
    }
    if any {
        info::save(&account.episodes_file(), &known);
    }
    any
}

/// Asks again about the series that have been opened here and that the provider has changed since.
pub fn refresh(account: &Account, list: &Playlist) {
    if list.stubs.is_empty() {
        return;
    }
    let known = Known::load(account);
    let changed = |s: &&data::Stub| known.0.get(&s.series).is_some_and(|k| k.changed != s.changed || k.changed == 0);
    let mut todo: Vec<(u64, i64)> = list.stubs.iter().filter(changed).map(|s| (s.series, s.changed)).collect();
    // What was changed last is most likely to have a new episode.
    todo.sort_by_key(|t| std::cmp::Reverse(t.1));
    let mut new = known.clone();
    let mut failed = 0;
    for (id, changed) in todo.into_iter().take(MOST) {
        match ask(account, id, changed) {
            // An empty answer about a series that had episodes is more likely a fault than the truth.
            Some(s) if s.episodes.is_empty() && known.0.get(&id).is_some_and(|k| !k.episodes.is_empty()) => {}
            Some(s) => drop(new.0.insert(id, s)),
            None => failed += 1,
        }
        if failed > 2 {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    if new != known {
        info::save(&account.episodes_file(), &new);
    }
}

/// Puts the episodes that are known into the playlist.
pub fn fill(account: &Account, list: &mut Playlist) {
    if !list.stubs.is_empty() {
        let text = text(account, list, &Known::load(account));
        list.add(&text);
    }
}

/// The episodes as lines of a playlist, with titles that sort them into their series.
fn text(account: &Account, list: &Playlist, known: &Known) -> String {
    let mut out = String::new();
    if known.0.is_empty() {
        return out;
    }
    for s in &list.stubs {
        let Some(series) = known.0.get(&s.series).filter(|k| !k.episodes.is_empty()) else { continue };
        let i = list.item(s.item as usize);
        // "Alex S02" has its season in the name.
        let name = shows::name(i.title);
        for e in &series.episodes {
            let own = e.name.replace('"', "'");
            let own = if own.is_empty() || own.eq_ignore_ascii_case(name) { String::new() } else { format!(" - {own}") };
            let link = if portal::has(account) { portal::episode_link(account, e) } else { account.stream_link("series", &e.id.to_string(), &e.kind) };
            out += &format!("#EXTINF:-1 tvg-logo=\"{}\" group-title=\"{}\",{name} S{:02}E{:02}{own}\n{link}\n", i.logo, list.groups[i.group].name, e.season, e.number);
        }
    }
    out
}
