//! Names for series that the titles alone do not sort out: from the provider's lists, and as the
//! user has named and joined them.
use crate::accounts::Account;
use crate::data::{self, Playlist};
use crate::{info, net, now, shows};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// What the user has decided about a series.
#[derive(Serialize, Deserialize, Default, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Own {
    /// Its key, and its name in the playlist.
    pub show: String,
    pub base: String,
    /// The user's name for it, or nothing.
    pub name: String,
    /// The key of the series it is joined with, or nothing.
    pub join: String,
    /// The keys of its episodes, if they do not tell a name. The first of them may leave the playlist.
    pub episodes: BTreeSet<String>,
    /// It was a favourite when it was joined, and the other one was not.
    pub favourite: bool,
    pub lent: bool,
}

/// What the provider's lists tell about episodes without the name of their series.
#[derive(Serialize, Deserialize, Default, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Names {
    /// By the provider's number of the episode.
    pub names: BTreeMap<u64, String>,
    /// Series that have been asked about, and episodes that are in none of them.
    asked: BTreeSet<u64>,
    pub missing: BTreeSet<u64>,
    /// Season and number of episodes whose titles do not tell them for sure, by the provider's number.
    pub places: BTreeMap<u64, (u16, u16)>,
    /// When the asking began. It begins again after a while.
    since: i64,
}

impl Names {
    pub fn load(account: &Account) -> Self {
        let mut names: Self = info::load(&account.names_file()).unwrap_or_default();
        if now() - names.since > 14 * 86_400 {
            (names.asked, names.missing, names.since) = (BTreeSet::new(), BTreeSet::new(), now());
        }
        names
    }
}

fn key_of(list: &Playlist, account: &str, n: usize) -> String {
    let s = &list.shows[n];
    data::show_key_of(account, list.show_mark(s))
}

/// Brings the names and joined series into a playlist that is sorted by its titles only. Returns
/// whether something in `own` has changed.
pub fn apply(list: &mut Playlist, account: &str, names: &Names, own: &mut [Own]) -> bool {
    if !names.places.is_empty() {
        list.put_right(|url| names.places.get(&info::number(&data::key(account, url))?).copied());
    }
    if names.names.is_empty() && own.is_empty() {
        return false;
    }
    let mut changed = false;
    let mut into: Vec<usize> = (0..list.shows.len()).collect();
    let mut keys: HashMap<String, usize> = HashMap::new();
    if !own.is_empty() {
        for n in 0..list.shows.len() {
            keys.entry(key_of(list, account, n)).or_insert(n);
        }
    }
    let mut decided = HashSet::new();
    let nameless: Vec<(usize, Vec<String>)> = (0..list.shows.len()).filter(|n| list.shows[*n].nameless()).map(|n| (n, list.shows[n].episodes.iter().map(|e| data::key(account, list.item(e.item as usize).url)).collect())).collect();
    for o in own.iter_mut() {
        let found = nameless.iter().map(|(n, ids)| (ids.iter().filter(|k| o.episodes.contains(*k)).count(), *n, ids)).filter(|f| f.0 > 0).max_by_key(|f| f.0);
        let n = match found {
            Some((_, n, ids)) => {
                let before = o.episodes.len();
                o.episodes.extend(ids.iter().cloned());
                changed |= o.episodes.len() != before;
                // It keeps its key when its first episode is gone.
                let show = &mut list.shows[n];
                (show.base, show.name, show.mark) = (o.base.clone(), o.base.clone(), Default::default());
                keys.insert(o.show.clone(), n);
                n
            }
            None if o.base == shows::NAMELESS => continue,
            None => match keys.get(&o.show) {
                Some(n) => *n,
                None => continue,
            },
        };
        if !o.name.is_empty() {
            list.shows[n].name = o.name.clone();
        }
        if !o.name.is_empty() || !o.join.is_empty() {
            decided.insert(n);
        }
    }
    if !names.names.is_empty() && !nameless.is_empty() {
        let mut index: HashMap<(usize, String), usize> = list.shows.iter().enumerate().filter(|(_, s)| !s.nameless()).map(|(n, s)| ((s.group, shows::same(&s.base)), n)).collect();
        for (n, ids) in nameless.iter().filter(|(n, _)| !decided.contains(n)) {
            let Some(name) = ids.iter().find_map(|k| names.names.get(&info::number(k)?)) else { continue };
            list.shows[*n].name = name.clone();
            into[*n] = *index.entry((list.shows[*n].group, shows::same(name))).or_insert(*n);
        }
    }
    for o in own.iter().filter(|o| !o.join.is_empty()) {
        if let (Some(n), Some(to)) = (keys.get(&o.show), keys.get(&o.join))
            && list.shows[*n].group == list.shows[*to].group
        {
            into[*n] = *to;
        }
    }
    list.join(&into);
    changed
}

/// A nameless series to look for: its category, and the numbers of its episodes.
pub type Wanted = (String, Vec<u64>);

/// Looks for nameless series in the provider's lists. Those have only the names of all series, so the
/// episodes are asked for one series at a time, and only of those that the playlist seems to lack.
pub fn search(account: &Account, mut names: Names, mut wanted: Vec<Wanted>, known: &HashMap<String, HashSet<String>>, stop: &AtomicBool) -> Names {
    let before = names.clone();
    let link = |action: &str| Some(format!("{}&action={action}", account.status_link()?));
    let list = |action: &str| -> Option<Vec<Value>> { serde_json::from_slice(&net::fetch_bytes(&link(action)?).ok()?).ok() };
    let (Some(categories), Some(series)) = (list("get_series_categories"), list("get_series")) else { return names };
    let text = |v: &Value| match v {
        Value::String(s) => data::without_codes(s).trim().to_string(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    };
    let plain = |s: &str| shows::plain(s);
    let categories: HashMap<String, String> = categories.iter().map(|c| (text(&c["category_id"]), plain(&text(&c["category_name"])))).collect();
    let there: HashSet<&String> = categories.values().collect();
    let known: HashMap<String, &HashSet<String>> = known.iter().map(|(g, k)| (plain(g), k)).collect();
    // A category that the lists call something else could be any.
    let any = wanted.iter().any(|(g, _)| !there.contains(&plain(g)));
    let groups: HashSet<String> = wanted.iter().map(|(g, _)| plain(g)).collect();
    let mut ask: Vec<(bool, u64, String)> = vec![];
    for s in &series {
        let (name, id) = (text(&s["name"]), text(&s["series_id"]).parse::<u64>());
        let (Ok(id), false) = (id, name.is_empty()) else { continue };
        let category = categories.get(&text(&s["category_id"])).cloned().unwrap_or_default();
        let here = groups.contains(&category);
        let short = name.rfind(" (").map_or(name.as_str(), |n| &name[..n]);
        let is = [shows::same(&name), shows::same(short)];
        let had = |k: &HashSet<String>| is.iter().any(|n| k.contains(n));
        let had = if here { known.get(&category).is_some_and(|k| had(k)) } else { known.values().any(|k| had(k)) };
        if (here || any) && !had && !names.asked.contains(&id) {
            ask.push((!here, id, name));
        }
    }
    // First those of the right category.
    ask.sort_by_key(|(other, ..)| *other);
    let start = Instant::now();
    let (mut failed, mut all) = (0, true);
    for (_, id, name) in ask {
        if wanted.is_empty() {
            break;
        }
        if stop.load(Ordering::Relaxed) || failed > 2 || start.elapsed() > Duration::from_secs(90) {
            all = false;
            break;
        }
        let answer = link(&format!("get_series_info&series_id={id}")).and_then(|l| net::fetch_small(&l)).and_then(|b| serde_json::from_slice::<Value>(&b).ok());
        let Some(answer) = answer else {
            failed += 1;
            all = false;
            continue;
        };
        failed = 0;
        names.asked.insert(id);
        if names.since == 0 {
            names.since = now();
        }
        let has: HashSet<u64> = info::episodes(&answer).filter_map(|(_, e)| info::episode_number(e)).collect();
        wanted.retain(|(_, ids)| {
            let found = ids.iter().any(|i| has.contains(i));
            if found {
                names.names.extend(ids.iter().map(|i| (*i, name.clone())));
            }
            !found
        });
        // Not all at once, for the sake of the server.
        #[cfg(not(target_family = "wasm"))]
        std::thread::sleep(Duration::from_millis(50));
    }
    if all {
        names.missing.extend(wanted.into_iter().flat_map(|w| w.1));
    }
    if names != before {
        info::save(&account.names_file(), &names);
    }
    names
}
