//! Series: which show an episode belongs to, and the order of its episodes. A playlist only has
//! separate titles such as "Alex S02E01", "Hassel S01 E09" or, without any name, "EP03 - Jakten".
use std::collections::HashMap;

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Episode {
    /// Its number in the playlist.
    pub item: u32,
    pub season: u16,
    pub number: u16,
}

pub struct Show {
    pub name: String,
    pub group: usize,
    /// By season and number.
    pub episodes: Vec<Episode>,
}

impl Show {
    pub fn seasons(&self) -> Vec<u16> {
        let mut all: Vec<u16> = self.episodes.iter().map(|e| e.season).collect();
        all.dedup();
        all
    }
    /// "2 seasons, 16 episodes"
    pub fn size(&self) -> String {
        let count = |n: usize, one: &str| format!("{n} {one}{}", if n == 1 { "" } else { "s" });
        format!("{}, {}", count(self.seasons().len(), "season"), count(self.episodes.len(), "episode"))
    }
    /// The first item after this one that is another episode. Copies of the same one are passed over.
    pub fn after(&self, item: usize) -> Option<usize> {
        let now = self.episodes.iter().find(|e| e.item as usize == item)?;
        self.episodes.iter().find(|e| (e.season, e.number) > (now.season, now.number)).map(|e| e.item as usize)
    }
}

/// What an episode is remembered by. A provider may give it another link, and add copies of it.
pub fn id(e: &Episode, title: &str) -> String {
    if e.number > 0 { format!("{}x{}", e.season, e.number) } else { title.to_string() }
}

/// How far a series has been watched. Copies of an episode count as one.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Progress {
    pub all: usize,
    pub done: usize,
    /// Came with a refresh after the series had been started, and not opened yet.
    pub new: usize,
}

impl Progress {
    /// Everything but the new episodes has been watched.
    pub fn caught_up(self) -> bool {
        self.new > 0 && self.done > 0 && self.done + self.new == self.all
    }
    pub fn text(self) -> Option<String> {
        match self {
            Progress { new: 1, .. } if self.caught_up() => Some("1 new episode".into()),
            Progress { new, .. } if self.caught_up() => Some(format!("{new} new episodes")),
            Progress { all, done, new } if new > 0 => Some(format!("{new} new, {done} of {all} watched")),
            Progress { done: 0, .. } => None,
            Progress { all, done, .. } if all == done => Some("Watched".into()),
            Progress { all, done, .. } => Some(format!("{done} of {all} watched")),
        }
    }
}

/// `seen` tells of an item that has been opened whether it was watched to its end.
pub fn progress(show: &Show, seen: impl Fn(usize) -> Option<bool>, new: impl Fn(&Episode) -> bool) -> Progress {
    let mut p = Progress::default();
    // An episode without a number is one of its own.
    for copies in show.episodes.chunk_by(|a, b| a.number > 0 && (a.season, a.number) == (b.season, b.number)) {
        let best = copies.iter().filter_map(|e| seen(e.item as usize)).max();
        p.all += 1;
        p.done += (best == Some(true)) as usize;
        p.new += (best.is_none() && new(&copies[0])) as usize;
    }
    p
}

/// Where to go on in a series. `last` is the episode watched last, `seen` tells what is finished.
pub fn go_on(show: &Show, last: Option<usize>, seen: impl Fn(usize) -> bool) -> Option<usize> {
    let first = show.episodes.first()?.item as usize;
    let mut at = last.unwrap_or(first);
    while seen(at) {
        match show.after(at) {
            Some(next) => at = next,
            None => break,
        }
    }
    Some(at)
}

/// Where a title tells its place in a series.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Place {
    /// The name of the show is what comes before this byte.
    pub name_end: usize,
    pub season: u16,
    pub number: u16,
    /// Found by a season and a number, not just by something like "EP03".
    pub sure: bool,
}

const SEASONS: [&str; 8] = ["season", "saison", "staffel", "sezon", "temporada", "stagione", "kausi", "series"];
const EPISODES: [&str; 9] = ["e", "ep", "episode", "folge", "episodio", "avsnitt", "jakso", "bolum", "odcinek"];

/// Some providers type the letter O for a zero: "SO1E06", or "SO1 EO6". Returns the word in lower
/// case, put right. The length stays the same.
fn with_zeros(word: &str) -> String {
    let lower = word.to_ascii_lowercase();
    let digits = |s: &str| s.bytes().any(|b| b.is_ascii_digit()) && s.bytes().all(|b| b.is_ascii_digit() || b == b'o');
    let ok = match lower.strip_prefix('s') {
        // Both numbers must have a real digit, so no ordinary word is meant.
        Some(rest) => match rest.split_once('e') {
            Some((s, e)) => digits(s) && digits(e.strip_prefix('p').unwrap_or(e)),
            None => digits(rest),
        },
        None => lower.strip_prefix('e').is_some_and(|e| digits(e.strip_prefix('p').unwrap_or(e))),
    };
    if ok && lower.contains('o') { lower.replace('o', "0") } else { lower }
}

/// "S01E02", "S01 E02", "1x02", "Season 1 Episode 2" or "EP02" somewhere in a title.
pub fn place(title: &str) -> Option<Place> {
    let number = |s: &str, max: usize| (!s.is_empty() && s.len() <= max && s.bytes().all(|b| b.is_ascii_digit())).then(|| s.parse::<u16>().ok()).flatten();
    // "02", and also the first of "02E03".
    let leading = |s: &str| number(&s[..s.bytes().position(|b| !b.is_ascii_digit()).unwrap_or(s.len())], 4);
    // "S01" or "E02": the letters and the number after them.
    let split = |w: &str| {
        let at = w.bytes().position(|b| b.is_ascii_digit())?;
        Some((w[..at].to_string(), at))
    };
    let start = |w: &str| w.as_ptr() as usize - title.as_ptr() as usize;
    let words: Vec<&str> = title.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let mut season: Option<(usize, u16)> = None;
    let mut weak = None;
    let mut n = 0;
    while n < words.len() {
        let (w, next) = (words[n], words.get(n + 1).copied().unwrap_or(""));
        let lower = with_zeros(w);
        // 1x02
        if let Some((a, b)) = lower.split_once('x')
            && let (Some(s), Some(e), 2..=3) = (number(a, 2), number(b, 3), b.len())
        {
            return Some(Place { name_end: start(w), season: s, number: e, sure: true });
        }
        if let Some((letters, at)) = split(&lower) {
            let rest = &lower[at..];
            if letters == "s" {
                // S01E02, S01EP02
                if let Some((a, b)) = rest.split_once('e')
                    && let (Some(s), Some(e)) = (number(a, 4), leading(b.strip_prefix('p').unwrap_or(b)))
                {
                    return Some(Place { name_end: start(w), season: s, number: e, sure: true });
                }
                if let Some(s) = number(rest, 4) {
                    season = Some((start(w), s));
                    n += 1;
                    continue;
                }
            }
            if letters == "e" || letters == "ep" {
                if let (Some((at, s)), Some(e)) = (season, leading(rest)) {
                    return Some(Place { name_end: at, season: s, number: e, sure: true });
                }
                // "E3" is also a fair, so without a season it takes "EP" or two digits.
                if let (Some(e), true) = (number(rest, 4), letters == "ep" || rest.len() >= 2) {
                    weak = weak.or(Some(Place { name_end: start(w), season: 1, number: e, sure: false }));
                }
            }
        } else if SEASONS.contains(&lower.as_str()) && n > 0 || SEASONS[..7].contains(&lower.as_str()) {
            if let Some(s) = number(next, 3) {
                season = Some((start(w), s));
                n += 2;
                continue;
            }
        } else if EPISODES.contains(&lower.as_str())
            && let Some(e) = number(next, 4)
        {
            if let Some((at, s)) = season {
                return Some(Place { name_end: at, season: s, number: e, sure: true });
            }
            if lower != "e" {
                weak = weak.or(Some(Place { name_end: start(w), season: 1, number: e, sure: false }));
            }
        }
        // A season counts only directly before the episode.
        season = None;
        n += 1;
    }
    weak
}

/// The show's name in an episode's title. Empty if the title has none.
pub fn name(title: &str) -> &str {
    place(title).map_or(title, |p| &title[..p.name_end]).trim_matches([' ', '-', '–', '—', ':', '|', '.', ',', '(', '[', '_'])
}

/// The episode's own name in "Alex - S01E02 - The Key", or nothing.
pub fn episode_name(title: &str) -> &str {
    let Some(p) = place(title) else { return title };
    // The place ends with the first word that gives the same result as the whole title does.
    let ends = title.char_indices().skip_while(|(n, _)| *n < p.name_end).filter(|(_, c)| !c.is_ascii_alphanumeric()).map(|(n, _)| n);
    let end = ends.skip_while(|n| place(&title[..*n]) != Some(p)).next().unwrap_or(title.len());
    let name = title[end..].trim_start_matches([' ', '-', '–', '—', ':', '|', '.', ',', '(', ')', '[', ']', '_']).trim_end_matches([' ', '-', '|', ':', ',']);
    // "(Key)" is "Key", but "Key (1)" stays.
    if name.contains(['(', '[']) { name } else { name.trim_end_matches([')', ']']) }
}

/// An episode whose title does not say which show it is from.
pub fn nameless(title: &str) -> bool {
    place(title).is_some() && name(title).is_empty()
}

/// Letters and digits in lower case, to compare names that are written differently.
pub fn plain(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for w in name.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()) {
        if !out.is_empty() {
            out.push(' ');
        }
        out.extend(w.chars().flat_map(char::to_lowercase));
    }
    out
}

/// Raise it when episodes are sorted into shows in another way. What then joins a show that had been
/// started is not a new episode.
pub const RULES: u32 = 2;

/// A name to tell whether two titles are of the same show: "Leif & Billy" is "Leif och Billy".
pub fn same(name: &str) -> String {
    const AND: [&str; 8] = ["and", "och", "og", "und", "ja", "et", "y", "en"];
    let plain = plain(name);
    let words: Vec<&str> = plain.split(' ').collect();
    let inside = |n: usize| n > 0 && n + 1 < words.len();
    words.iter().enumerate().filter(|(n, w)| !(inside(*n) && AND.contains(w))).map(|(_, w)| *w).collect::<Vec<_>>().join(" ")
}

/// Sorts episodes into shows. Each comes with its number in the playlist, title and category.
/// The second result tells the show of every episode, in the order given.
pub fn collect<'a>(episodes: impl Iterator<Item = (u32, &'a str, usize)>) -> (Vec<Show>, Vec<(u32, u32)>) {
    let mut shows: Vec<Show> = vec![];
    let mut of = vec![];
    let mut index: HashMap<(usize, String), usize> = HashMap::new();
    // By category the show of the last nameless episode, and its number.
    let mut last: HashMap<usize, (usize, u32, (u16, u16))> = HashMap::new();
    for (item, title, group) in episodes {
        let p = place(title);
        let (season, number) = p.map_or((1, 0), |p| (p.season, p.number));
        let own = name(title);
        let show = if own.is_empty() {
            // Nameless ones belong together while they follow each other and the numbers go up.
            match last.get(&group) {
                Some((show, before, at)) if before + 1 == item && (season, number) > *at => *show,
                _ => {
                    let rest = p.map_or(title, |p| title[p.name_end..].split_once([' ', '-', ':']).map_or("", |(_, r)| r)).trim_matches([' ', '-', '–', ':', '|']);
                    let name = if rest.is_empty() { "(no series name)".to_string() } else { format!("(no series name) {rest}") };
                    shows.push(Show { name, group, episodes: vec![] });
                    shows.len() - 1
                }
            }
        } else {
            *index.entry((group, same(own))).or_insert_with(|| {
                shows.push(Show { name: own.to_string(), group, episodes: vec![] });
                shows.len() - 1
            })
        };
        if own.is_empty() {
            last.insert(group, (show, item, (season, number)));
        }
        shows[show].episodes.push(Episode { item, season, number });
        of.push((item, show as u32));
    }
    for s in &mut shows {
        s.episodes.sort_by_key(|e| (e.season, e.number, e.item));
    }
    (shows, of)
}
