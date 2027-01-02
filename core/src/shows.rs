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

/// The number of a title that names only its season, such as "Alex S02". It comes last in it.
pub const WHOLE: u16 = u16::MAX;
/// How the name of a show begins whose episodes do not tell it.
pub const NAMELESS: &str = "(no series name)";

pub struct Show {
    /// As it is shown. The user or the provider may have named it.
    pub name: String,
    /// As its titles have it. Together with the category this identifies the show.
    pub base: String,
    /// The same of other shows that were joined with this one.
    pub also: Vec<String>,
    pub group: usize,
    /// By season and number.
    pub episodes: Vec<Episode>,
    /// Of a series whose episodes are only told when it is opened: the provider's numbers of it, each with
    /// when it was changed last, and the title in the playlist that stands for it.
    pub series: Vec<(u64, i64)>,
    pub stub: Option<u32>,
    /// Kept by `Playlist::show_mark`. It has to be emptied when `base` changes.
    pub mark: std::sync::OnceLock<u64>,
}

impl Show {
    fn new(name: &str, group: usize) -> Self {
        Self { name: name.into(), base: name.into(), also: vec![], group, episodes: vec![], series: vec![], stub: None, mark: Default::default() }
    }
    pub fn nameless(&self) -> bool {
        self.base.starts_with(NAMELESS)
    }
    pub fn sort(&mut self) {
        self.episodes.sort_by_key(|e| (e.season, e.number, e.item));
    }
    pub fn seasons(&self) -> Vec<u16> {
        let mut all: Vec<u16> = self.episodes.iter().map(|e| e.season).collect();
        all.dedup();
        all
    }
    /// Nobody has asked yet which episodes there are.
    pub fn is_unknown(&self) -> bool {
        self.episodes.is_empty() && !self.series.is_empty()
    }
    /// "2 seasons, 16 episodes", or nothing as long as that is not known.
    pub fn size(&self) -> String {
        if self.is_unknown() {
            return String::new();
        }
        let count = |n: usize, one: &str| format!("{n} {one}{}", if n == 1 { "" } else { "s" });
        format!("{}, {}", count(self.seasons().len(), "season"), count(self.episodes.len(), "episode"))
    }
    /// The first item after this one that is another episode. Copies of the same one are passed over.
    pub fn after(&self, item: usize) -> Option<usize> {
        let now = self.episodes.iter().find(|e| e.item as usize == item)?;
        self.episodes.iter().find(|e| (e.season, e.number) > (now.season, now.number) && e.number != WHOLE).map(|e| e.item as usize)
    }
}

/// What an episode is remembered by. A provider may give it another link, and add copies of it.
pub fn id(e: &Episode, title: &str) -> String {
    if e.number > 0 && e.number != WHOLE { format!("{}x{}", e.season, e.number) } else { title.to_string() }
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
    progress_in(&show.episodes, seen, new)
}

/// The same for each season.
pub fn progress_by_season(show: &Show, seen: impl Fn(usize) -> Option<bool>, new: impl Fn(&Episode) -> bool) -> Vec<(u16, Progress)> {
    show.episodes.chunk_by(|a, b| a.season == b.season).map(|part| (part[0].season, progress_in(part, &seen, &new))).collect()
}

fn progress_in(episodes: &[Episode], seen: impl Fn(usize) -> Option<bool>, new: impl Fn(&Episode) -> bool) -> Progress {
    let mut p = Progress::default();
    // A title that is only a season comes on top of its episodes, and nobody has to watch it too.
    let numbered = episodes.iter().any(|e| e.number != WHOLE);
    // An episode without a number is one of its own.
    for copies in episodes.chunk_by(|a, b| a.number > 0 && a.number != WHOLE && (a.season, a.number) == (b.season, b.number)) {
        if numbered && copies[0].number == WHOLE {
            continue;
        }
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
            // The last one is finished, but maybe not all before it.
            None => {
                // Another copy of an episode that was watched, such as one in 4K, is nothing new.
                // A title that is only a season does not have to be watched on top of its episodes.
                let same = |a: &Episode, b: &Episode| a.item == b.item || a.number > 0 && (a.season, a.number) == (b.season, b.number);
                let done: Vec<&Episode> = show.episodes.iter().filter(|e| seen(e.item as usize)).collect();
                let numbered = show.episodes.iter().any(|e| e.number != WHOLE);
                let left = show.episodes.iter().find(|e| !(numbered && e.number == WHOLE) && !done.iter().any(|d| same(d, e)));
                return Some(left.map_or(at, |e| e.item as usize));
            }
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
fn with_zeros(word: &str, lower: &mut String) {
    lower.clear();
    lower.push_str(word);
    lower.make_ascii_lowercase();
    // Most words are something else.
    if !lower.contains('o') || !lower.starts_with(['s', 'e']) {
        return;
    }
    let digits = |s: &str| s.bytes().any(|b| b.is_ascii_digit()) && s.bytes().all(|b| b.is_ascii_digit() || b == b'o');
    let ok = match lower.strip_prefix('s') {
        // Both numbers must have a real digit, so no ordinary word is meant.
        Some(rest) => match rest.split_once('e') {
            Some((s, e)) => digits(s) && digits(e.strip_prefix('p').unwrap_or(e)),
            None => digits(rest),
        },
        None => lower.strip_prefix('e').is_some_and(|e| digits(e.strip_prefix('p').unwrap_or(e))),
    };
    if ok {
        *lower = lower.replace('o', "0");
    }
}

/// "S01E02", "S01 E02", "1x02", "Season 1 Episode 2" or "EP02" somewhere in a title.
pub fn place(title: &str) -> Option<Place> {
    // Every way to tell it has a digit.
    if !title.bytes().any(|b| b.is_ascii_digit()) {
        return None;
    }
    let number = |s: &str, max: usize| (!s.is_empty() && s.len() <= max && s.bytes().all(|b| b.is_ascii_digit())).then(|| s.parse::<u16>().ok()).flatten();
    // "02", and also the first of "02E03".
    let leading = |s: &str| number(&s[..s.bytes().position(|b| !b.is_ascii_digit()).unwrap_or(s.len())], 4);
    // "S01" or "E02": the letters and the number after them.
    fn split(w: &str) -> Option<(&str, usize)> {
        let at = w.bytes().position(|b| b.is_ascii_digit())?;
        Some((&w[..at], at))
    }
    let start = |w: &str| w.as_ptr() as usize - title.as_ptr() as usize;
    let words: Vec<&str> = title.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let mut season: Option<(usize, u16)> = None;
    let mut weak = None;
    let mut n = 0;
    let mut lower = String::new();
    while n < words.len() {
        let (w, next) = (words[n], words.get(n + 1).copied().unwrap_or(""));
        with_zeros(w, &mut lower);
        let lower = lower.as_str();
        // 1x02
        if let Some((a, b)) = lower.split_once('x')
            && let (Some(s), Some(e), 2..=3) = (number(a, 2), number(b, 3), b.len())
        {
            return Some(Place { name_end: start(w), season: s, number: e, sure: true });
        }
        if let Some((letters, at)) = split(lower) {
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
        } else if SEASONS.contains(&lower) && n > 0 || SEASONS[..7].contains(&lower) {
            if let Some(s) = number(next, 3) {
                season = Some((start(w), s));
                n += 2;
                continue;
            }
        } else if EPISODES.contains(&lower)
            && let Some(e) = number(next, 4)
        {
            if let Some((at, s)) = season {
                return Some(Place { name_end: at, season: s, number: e, sure: true });
            }
            if lower != "e" {
                weak = weak.or(Some(Place { name_end: start(w), season: 1, number: e, sure: false }));
            }
        }
        // A season counts only directly before the episode, or at the end: "Alex S02", "Alex S02 SE".
        let language = n + 1 == words.len() && matches!(w.len(), 2 | 3) && w.bytes().all(|b| b.is_ascii_uppercase());
        if !language {
            season = None;
        }
        n += 1;
    }
    let whole = season.filter(|(at, _)| title[..*at].contains(char::is_alphanumeric));
    weak.or(whole.map(|(name_end, season)| Place { name_end, season, number: WHOLE, sure: false }))
}

/// "Season 2, episode 3"
/// "Season 2"
pub fn season_name(season: u16) -> String {
    if season == 0 { "Specials".into() } else { format!("Season {season}") }
}

pub fn place_text(season: u16, number: u16) -> String {
    if number == WHOLE { format!("Season {season}") } else { format!("Season {season}, episode {number}") }
}

/// The same where there is little room.
pub fn place_code(season: u16, number: u16) -> String {
    if number == WHOLE { format!("S{season}") } else { format!("S{season} E{number}") }
}

/// The show's name in an episode's title. Empty if the title has none.
pub fn name(title: &str) -> &str {
    name_by(title, place(title))
}

/// The same, with its place known already.
fn name_by(title: &str, place: Option<Place>) -> &str {
    place.map_or(title, |p| &title[..p.name_end]).trim_matches([' ', '-', '–', '—', ':', '|', '.', ',', '(', '[', '_'])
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
    place(title).is_some_and(|p| name_by(title, Some(p)).is_empty())
}

/// Letters and digits in lower case, to compare names that are written differently.
pub fn plain(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    if name.is_ascii() {
        for b in name.bytes() {
            if b.is_ascii_alphanumeric() {
                out.push(b.to_ascii_lowercase() as char);
            } else if !out.is_empty() && !out.ends_with(' ') {
                out.push(' ');
            }
        }
        out.truncate(out.trim_end().len());
        return out;
    }
    for w in name.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()) {
        if !out.is_empty() {
            out.push(' ');
        }
        out.extend(w.chars().flat_map(char::to_lowercase));
    }
    out
}

/// Raise it when episodes are sorted into shows in another way. What then joins a show that had been
/// started is not a new episode. The keys of shows come from `same`: if that changes, `old_show_keys`
/// must know how it was, and what the user has named or joined (`names::Own`) must follow too.
pub const RULES: u32 = 3;

const MARKS: [(&str, &str); 25] = [
    ("a", "àáâãäåāăą"), ("c", "çćĉċč"), ("d", "ďđð"), ("e", "èéêëēĕėęě"), ("g", "ĝğġģ"), ("h", "ĥħ"), ("i", "ìíîïĩīĭįı"), ("j", "ĵ"), ("k", "ķ"),
    ("l", "ĺļľŀł"), ("n", "ñńņňŋ"), ("o", "òóôõöøōŏő"), ("r", "ŕŗř"), ("s", "śŝşšș"), ("t", "ţťŧț"), ("u", "ùúûüũūŭůűų"), ("w", "ŵ"), ("y", "ýÿŷ"),
    ("z", "źżž"), ("ae", "æ"), ("oe", "œ"), ("ss", "ß"), ("th", "þ"), ("ij", "ĳ"), ("s", "ſ"),
];
/// How the same letters are written out in full: "paa" for "på", "Maedchen" for "Mädchen".
const WRITTEN_OUT: [(char, &str); 5] = [('å', "aa"), ('ä', "ae"), ('ö', "oe"), ('ø', "oe"), ('ü', "ue")];

/// Letters without their marks, in lower case.
pub fn unmarked(name: &str) -> String {
    if name.is_ascii() {
        return name.to_ascii_lowercase();
    }
    let mut out = String::with_capacity(name.len());
    for c in name.chars().flat_map(char::to_lowercase) {
        match c {
            _ if c.is_ascii() => out.push(c),
            // A mark that is written as a character of its own, after its letter.
            '\u{300}'..='\u{36f}' => {}
            _ => match MARKS.iter().find(|(_, with)| with.contains(c)) {
                Some((letter, _)) => out.push_str(letter),
                None => out.push(c),
            },
        }
    }
    out
}

/// "Pørni" for "Pørni - Pörni": one name that is given in two spellings.
fn once(name: &str) -> &str {
    if !name.contains(" - ") {
        return name;
    }
    let mut parts = name.split(" - ");
    let first = parts.next().unwrap_or("");
    let is = plain(&unmarked(first));
    let mut more = parts.peekable();
    if !is.is_empty() && more.peek().is_some() && more.all(|p| plain(&unmarked(p)) == is) { first.trim() } else { name }
}

fn without_and(plain: &str) -> String {
    const AND: [&str; 8] = ["and", "och", "og", "und", "ja", "et", "y", "en"];
    let last = plain.rfind(' ').map_or(0, |n| n + 1);
    let mut out = String::with_capacity(plain.len());
    let mut at = 0;
    for w in plain.split(' ') {
        if at == 0 || at == last || !AND.contains(&w) {
            if at > 0 {
                out.push(' ');
            }
            out.push_str(w);
        }
        at += w.len() + 1;
    }
    out
}

/// A name to tell whether two titles are of the same show: "Leif & Billy" is "Leif och Billy", and
/// "Gåsmamman" is "Gasmamman".
pub fn same(name: &str) -> String {
    without_and(&plain(&unmarked(once(name))))
}

/// The same as version 1.4.2 and 1.5.0 made it.
pub fn same_before(name: &str) -> String {
    without_and(&plain(name))
}

/// `same` of the name with one of its marked letters written out, or all of them.
fn written_out(name: &str) -> Vec<String> {
    let lower = once(name).to_lowercase();
    let one = WRITTEN_OUT.iter().filter(|(m, _)| lower.contains(*m)).map(|(m, out)| lower.replace(*m, out));
    let all = WRITTEN_OUT.iter().fold(lower.clone(), |s, (m, out)| s.replace(*m, out));
    one.chain([all]).filter(|w| *w != lower).map(|w| same(&w)).collect()
}

/// How many letters of a name have marks. More of them is the better spelling.
fn marks(name: &str) -> usize {
    name.chars().filter(|c| !c.is_ascii() && c.is_alphabetic()).count()
}

/// An episode as the playlist has it.
pub struct Title<'a> {
    pub item: u32,
    pub title: &'a str,
    /// The same with the name of the show, if the playlist has that elsewhere and the title does not.
    pub full: Option<&'a str>,
    pub group: usize,
}

/// Sorts episodes into shows. The second result tells the show of every episode, in the order given.
pub fn collect<'a>(episodes: impl Iterator<Item = Title<'a>>) -> (Vec<Show>, Vec<(u32, u32)>) {
    let mut shows: Vec<Show> = vec![];
    let mut of = vec![];
    let mut index: HashMap<(usize, String), usize> = HashMap::new();
    // By category the show of the last nameless episode, and its number.
    let mut last: HashMap<usize, (usize, u32, (u16, u16))> = HashMap::new();
    // Most episodes follow another one of their show, with the name written in the same way.
    let mut before: Option<(usize, &str, usize)> = None;
    for Title { item, title, full, group } in episodes {
        let title = full.unwrap_or(title);
        let p = place(title);
        let (season, number) = p.map_or((1, 0), |p| (p.season, p.number));
        let own = name_by(title, p);
        let show = if own.is_empty() {
            // Nameless ones belong together while they follow each other and the numbers go up.
            match last.get(&group) {
                Some((show, before, at)) if before + 1 == item && (season, number) > *at => *show,
                _ => {
                    let rest = p.map_or(title, |p| title[p.name_end..].split_once([' ', '-', ':']).map_or("", |(_, r)| r)).trim_matches([' ', '-', '–', ':', '|']);
                    shows.push(Show::new(format!("{NAMELESS} {rest}").trim(), group));
                    shows.len() - 1
                }
            }
        } else if let Some((_, _, show)) = before.filter(|b| (b.0, b.1) == (group, own)) {
            show
        } else {
            let spelt = once(own);
            let show = *index.entry((group, same(own))).or_insert_with(|| {
                shows.push(Show::new(spelt, group));
                shows.len() - 1
            });
            if !spelt.is_ascii() && marks(spelt) > marks(&shows[show].name) {
                (shows[show].name, shows[show].base) = (spelt.into(), spelt.into());
            }
            before = Some((group, own, show));
            show
        };
        if own.is_empty() {
            last.insert(group, (show, item, (season, number)));
        }
        shows[show].episodes.push(Episode { item, season, number });
        of.push((item, show as u32));
    }
    // "Seriemordene paa Østerbro" is the show with "på", if there is one.
    let mut into: Vec<usize> = (0..shows.len()).collect();
    for (n, s) in shows.iter().enumerate().filter(|(_, s)| !s.name.is_ascii()) {
        for w in written_out(&s.name) {
            if let Some(other) = index.get(&(s.group, w)).copied()
                && into[n] == n
                && into[other] == other
            {
                into[other] = n;
            }
        }
    }
    let new = join(&mut shows, &into);
    for (_, show) in &mut of {
        *show = new[*show as usize];
    }
    shows.iter_mut().for_each(Show::sort);
    (shows, of)
}

/// Puts every show into the one that `into` tells, or leaves it if that is itself. Returns the new
/// number of each.
pub fn join(shows: &mut Vec<Show>, into: &[usize]) -> Vec<u32> {
    // Follows a chain to its end. One that goes round has none, and changes nothing.
    let end = |n: usize| {
        let mut at = n;
        for _ in 0..into.len() {
            if into[at] == at {
                return at;
            }
            at = into[at];
        }
        n
    };
    let mut new = vec![0; shows.len()];
    if into.iter().enumerate().all(|(n, to)| n == *to) {
        return (0..shows.len() as u32).collect();
    }
    let old = std::mem::take(shows);
    let mut leave = vec![];
    for (n, s) in old.into_iter().enumerate() {
        if end(n) == n {
            new[n] = shows.len() as u32;
            shows.push(s);
        } else {
            leave.push((n, s));
        }
    }
    for (n, s) in leave {
        new[n] = new[end(n)];
        let to = &mut shows[new[n] as usize];
        to.also.push(s.base);
        to.also.extend(s.also);
        to.episodes.extend(s.episodes);
        to.series.extend(s.series);
        to.stub = to.stub.or(s.stub);
        to.sort();
    }
    new
}
