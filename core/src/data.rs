//! Reading playlists and TV guides, and the pure helpers around them.
use crate::shows::{self, Show};
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

const VIDEO: [&str; 7] = ["mkv", "mp4", "avi", "m4v", "mov", "mpg", "mpeg"];
pub const LIVE: &str = "live";

/// What the app keeps apart. `All` is only a choice of what to show, no title is of that kind.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, PartialEq, Debug, Default)]
#[serde(rename_all = "lowercase")]
pub enum Section {
    #[default]
    Live,
    Movies,
    Series,
    All,
}

impl Section {
    pub fn name(self) -> &'static str {
        ["Live TV", "Movies", "Series", "All"][self as usize]
    }
    /// The parts of a playlist.
    pub const PARTS: [Section; 3] = [Section::Live, Section::Movies, Section::Series];
    pub fn has(self, other: Section) -> bool {
        self == Section::All || self == other
    }
}

/// The kind of file and the section. The address decides where it can, as in ".../series/user/password/5.mkv".
fn sort_out(url: &str, title: &str) -> (&'static str, Section) {
    let kind = kind_of(url);
    let path = &url[..url.bytes().position(|b| b == b'?' || b == b'#').unwrap_or(url.len())];
    let named = path.rsplit('/').nth(3).unwrap_or("");
    let section = if named.eq_ignore_ascii_case("series") {
        Section::Series
    } else if named.eq_ignore_ascii_case("movie") {
        Section::Movies
    } else if kind == LIVE {
        Section::Live
    } else if shows::place(title).is_some_and(|p| p.sure) {
        Section::Series
    } else {
        Section::Movies
    };
    // A film in an unusual format is still a film, with a place to resume.
    (if kind == LIVE && section != Section::Live { "mp4" } else { kind }, section)
}

/// A piece of the playlist text. Hundreds of thousands of titles stay cheap this way.
type Span = (u32, u32);

struct Entry {
    title: Span,
    url: Span,
    guide_id: Span,
    logo: Span,
    group: u32,
    kind: &'static str,
    section: Section,
    /// For how many days the provider keeps what a channel has shown, if the playlist tells.
    kept: u8,
    /// Number of the show, or `NONE`.
    show: u32,
}

const NONE: u32 = u32::MAX;

#[derive(Clone, Copy)]
pub struct Item<'a> {
    pub title: &'a str,
    pub url: &'a str,
    pub guide_id: &'a str,
    pub logo: &'a str,
    pub group: usize,
    /// File extension of a film or episode, or `LIVE`.
    pub kind: &'static str,
    pub section: Section,
}

impl Item<'_> {
    pub fn is_live(&self) -> bool {
        self.kind == LIVE
    }
}

pub struct Group {
    pub name: String,
    pub search: String,
    /// How many titles it has in each section, and in all. A series counts as one.
    pub counts: [usize; 4],
}

impl Group {
    pub fn count(&self, section: Section) -> usize {
        self.counts[section as usize]
    }
}

#[derive(Default)]
pub struct Playlist {
    text: String,
    entries: Vec<Entry>,
    pub groups: Vec<Group>,
    pub shows: Vec<Show>,
    /// By title its place in the alphabet. Worked out when first needed.
    names: std::cell::OnceCell<Vec<u32>>,
    /// By title the end of its number in the address, which finds titles by their keys. Worked out in the same way.
    ends: std::cell::OnceCell<Vec<u32>>,
    /// Another name of an episode whose title does not tell the show, by its number.
    full: HashMap<u32, Span>,
    /// How to ask for what a channel has shown: the kind and the form of the address.
    past: HashMap<u32, (Span, Span)>,
    /// Guide address named in the playlist header, if any.
    pub guide_link: String,
    /// The entries that stand for a whole series.
    pub stubs: Vec<Stub>,
}

/// An entry that stands for a series of which the provider's list tells only the name.
#[derive(Clone, PartialEq, Debug)]
pub struct Stub {
    pub item: u32,
    /// The provider's number of the series, and when it was changed last.
    pub series: u64,
    pub changed: i64,
}

/// How the address of such an entry ends. It is never asked for.
pub const STUB: &str = "#series=";

/// Reads "...#series=12,1700000000".
fn stub(item: usize, url: &str) -> Option<Stub> {
    let (series, changed) = url.split_once(STUB)?.1.split_once(',')?;
    Some(Stub { item: item as u32, series: series.parse().ok()?, changed: changed.parse().unwrap_or(0) })
}

impl Playlist {
    pub fn len(&self) -> usize {
        self.entries.len()
    }
    pub fn text(&self) -> &str {
        &self.text
    }
    pub fn item(&self, n: usize) -> Item<'_> {
        let e = &self.entries[n];
        let part = |s: Span| &self.text[s.0 as usize..s.1 as usize];
        let title = if e.title.0 == e.title.1 { "(no name)" } else { part(e.title) };
        Item { title, url: part(e.url), guide_id: part(e.guide_id), logo: part(e.logo), group: e.group as usize, kind: e.kind, section: e.section }
    }
    /// How to ask for what a channel has shown: for how many days, the kind, and the form of the address.
    pub fn past(&self, n: usize) -> Option<(u8, &str, &str)> {
        let part = |s: &Span| &self.text[s.0 as usize..s.1 as usize];
        let e = self.entries.get(n).filter(|e| e.kept > 0)?;
        let (kind, form) = self.past.get(&(n as u32)).map_or(("", ""), |(k, f)| (part(k), part(f)));
        Some((e.kept, kind, form))
    }
    pub fn show_of(&self, n: usize) -> Option<usize> {
        Some(self.entries[n].show).filter(|s| *s != NONE).map(|s| s as usize)
    }
    /// A cover for a show: the first that any of its episodes has.
    pub fn show_logo(&self, show: usize) -> &str {
        let show = &self.shows[show];
        show.stub.iter().chain(show.episodes.iter().map(|e| &e.item)).map(|n| self.item(*n as usize).logo).find(|l| !l.is_empty()).unwrap_or("")
    }
    pub fn place_by_name(&self, n: usize) -> u32 {
        let places = self.names.get_or_init(|| {
            let name = |n: u32| self.item(n as usize).title.trim_start_matches(|c: char| !c.is_alphanumeric()).to_lowercase();
            let mut order: Vec<u32> = (0..self.len() as u32).collect();
            order.sort_by_cached_key(|n| name(*n));
            let mut places = vec![0; order.len()];
            for (place, n) in order.into_iter().enumerate() {
                places[n as usize] = place as u32;
            }
            places
        });
        places[n]
    }
    /// The place that another name would have among the titles.
    pub fn place_of_name(&self, name: &str) -> u32 {
        let name = name.to_lowercase();
        let mut order = vec![0; self.len()];
        (0..self.len()).for_each(|n| order[self.place_by_name(n) as usize] = n);
        order.partition_point(|n| self.item(*n).title.trim_start_matches(|c: char| !c.is_alphanumeric()).to_lowercase() < name) as u32
    }

    /// Sorts the episodes into shows, only by what the playlist tells.
    pub fn collect(&mut self) {
        let part = |s: Span| &self.text[s.0 as usize..s.1 as usize];
        let series = self.entries.iter().enumerate().filter(|(_, e)| e.section == Section::Series);
        let titles = series.map(|(n, e)| shows::Title { item: n as u32, title: part(e.title), full: self.full.get(&(n as u32)).map(|s| part(*s)), group: e.group as usize });
        let (shows, of) = shows::collect(titles);
        for (item, show) in of {
            self.entries[item as usize].show = show;
        }
        self.shows = shows;
        // What stands for a series is none of its episodes.
        let stubs: HashSet<u32> = self.stubs.iter().map(|s| s.item).collect();
        for s in &self.stubs {
            let show = &mut self.shows[self.entries[s.item as usize].show as usize];
            show.series.push((s.series, s.changed));
            show.stub.get_or_insert(s.item);
        }
        if !stubs.is_empty() {
            self.shows.iter_mut().filter(|s| s.stub.is_some()).for_each(|s| s.episodes.retain(|e| !stubs.contains(&e.item)));
        }
        self.count_shows();
    }

    /// Adds titles, written as a playlist. The numbers of the others stay. `collect` has to follow.
    pub fn add(&mut self, text: &str) {
        let (new, from) = (parse(text), self.text.len() as u32);
        if new.entries.is_empty() || self.text.len() + text.len() > u32::MAX as usize {
            return;
        }
        self.text.reserve_exact(text.len());
        self.text.push_str(text);
        let groups: Vec<u32> = new.groups.into_iter().map(|g| {
            let at = self.groups.iter().position(|o| o.name == g.name).unwrap_or_else(|| {
                self.groups.push(Group { counts: [0; 4], ..g });
                self.groups.len() - 1
            });
            at as u32
        }).collect();
        let shift = |s: Span| if s.0 == s.1 { (0, 0) } else { (s.0 + from, s.1 + from) };
        let first = self.entries.len() as u32;
        self.full.extend(new.full.into_iter().map(|(n, s)| (n + first, shift(s))));
        self.entries.extend(new.entries.into_iter().map(|e| Entry { title: shift(e.title), url: shift(e.url), guide_id: shift(e.guide_id), logo: shift(e.logo), group: groups[e.group as usize], ..e }));
        (self.names, self.ends) = Default::default();
    }

    /// The last digits of the number in a title's address, or `NONE`.
    fn end_of(&self, n: usize) -> u32 {
        self.ends.get_or_init(|| self.items().map(|i| numbered(i.url).map_or(NONE, |(_, id)| end_of(id))).collect())[n]
    }

    /// Season and number of a title: as they were put right, or as the title tells.
    pub fn place(&self, n: usize) -> Option<shows::Place> {
        let told = shows::place(self.item(n).title);
        let e = self.show_of(n).and_then(|s| self.shows[s].episodes.iter().find(|e| e.item as usize == n));
        match (e, told) {
            (Some(e), Some(p)) => Some(shows::Place { season: e.season, number: e.number, ..p }),
            (Some(e), None) if e.number > 0 => Some(shows::Place { name_end: 0, season: e.season, number: e.number, sure: true }),
            _ => told,
        }
    }

    /// Whether the title itself tells season and number without a doubt.
    pub fn is_sure(&self, n: usize) -> bool {
        let part = |s: &Span| &self.text[s.0 as usize..s.1 as usize];
        shows::place(self.full.get(&(n as u32)).map_or(self.item(n).title, part)).is_some_and(|p| p.sure)
    }

    /// Gives episodes the season and number that `of` tells by their address.
    pub fn put_right(&mut self, of: impl Fn(&str) -> Option<(u16, u16)>) {
        let mut shows = std::mem::take(&mut self.shows);
        for s in &mut shows {
            let mut any = false;
            for e in &mut s.episodes {
                if let Some(to) = of(self.item(e.item as usize).url).filter(|to| *to != (e.season, e.number)) {
                    ((e.season, e.number), any) = (to, true);
                }
            }
            if any {
                s.sort();
            }
        }
        self.shows = shows;
    }

    /// What tells this show from others, in its key. Working it out takes a slow TV long, so it is done once.
    pub fn show_mark(&self, show: &Show) -> u64 {
        *show.mark.get_or_init(|| show_mark(&self.groups[show.group].name, &show.base))
    }

    /// Joins shows as `into` tells for each.
    pub fn join(&mut self, into: &[usize]) {
        let new = shows::join(&mut self.shows, into);
        for e in self.entries.iter_mut().filter(|e| e.show != NONE) {
            e.show = new[e.show as usize];
        }
        self.count_shows();
    }

    fn count_shows(&mut self) {
        for g in &mut self.groups {
            g.counts[Section::All as usize] -= std::mem::take(&mut g.counts[Section::Series as usize]);
        }
        for s in &self.shows {
            self.groups[s.group].counts[Section::Series as usize] += 1;
            self.groups[s.group].counts[Section::All as usize] += 1;
        }
    }
    pub fn items(&self) -> impl Iterator<Item = Item<'_>> {
        (0..self.len()).map(|n| self.item(n))
    }
}

fn attr<'a>(line: &'a str, key: &str) -> &'a str {
    // `key` includes the trailing `="`.
    let Some(start) = line.find(key).map(|p| p + key.len()) else { return "" };
    line[start..].find('"').map_or("", |end| line[start..start + end].trim())
}

/// What every line about a title is asked for, found in one go: a playlist has hundreds of thousands.
#[derive(Default)]
struct Told<'a> {
    title: &'a str,
    group: &'a str,
    guide_id: &'a str,
    logo: &'a str,
}

impl<'a> Told<'a> {
    fn by(line: &'a str) -> Self {
        let bytes = line.as_bytes();
        let mut told: [Option<&str>; 3] = [None; 3];
        let (mut quoted, mut from) = (false, None);
        for (at, b) in bytes.iter().enumerate() {
            match b {
                b'"' => {
                    quoted = !quoted;
                    match from.take() {
                        Some((n, start)) if n < 3 => told[n] = Some(line[start..at].trim()),
                        Some(_) => {}
                        None if at > 0 && bytes[at - 1] == b'=' => {
                            let name = &bytes[..at - 1];
                            let which = if name.ends_with(b"tvg-id") { 0 } else if name.ends_with(b"tvg-logo") { 1 } else if name.ends_with(b"group-title") { 2 } else { 3 };
                            // The first of a name counts. The others are followed to their end too.
                            from = Some((if which < 3 && told[which].is_none() { which } else { 3 }, at + 1));
                        }
                        None => {}
                    }
                }
                // The title may have quotes too.
                b',' if !quoted && bytes[at..].contains(&b'"') => break,
                b',' if !quoted => {
                    let [guide_id, logo, group] = told.map(Option::unwrap_or_default);
                    return Told { title: line[at + 1..].trim(), group, guide_id, logo };
                }
                _ => {}
            }
        }
        // Something about it is unusual, so each is looked for on its own.
        Told { title: title_of(line), group: attr(line, "group-title=\""), guide_id: attr(line, "tvg-id=\""), logo: attr(line, "tvg-logo=\"") }
    }
}

fn title_of(line: &str) -> &str {
    let mut quoted = false;
    for (i, b) in line.bytes().enumerate() {
        match b {
            b'"' => quoted = !quoted,
            b',' if !quoted => return line[i + 1..].trim(),
            _ => {}
        }
    }
    line.rfind("\",").map_or("", |p| line[p + 2..].trim())
}

fn kind_of(url: &str) -> &'static str {
    let path = &url[..url.bytes().position(|b| b == b'?' || b == b'#').unwrap_or(url.len())];
    let file = path.rsplit('/').next().unwrap_or("");
    let ext = file.rsplit_once('.').map_or("", |(_, e)| e);
    VIDEO.iter().find(|v| v.eq_ignore_ascii_case(ext)).copied().unwrap_or(LIVE)
}

pub fn is_web_link(s: &str) -> bool {
    let has = |p: &str| s.len() > p.len() && s.is_char_boundary(p.len()) && s[..p.len()].eq_ignore_ascii_case(p);
    let plain = s.bytes().all(|b| b > b' ' && b < 0x7f && b != b'"');
    (has("http://") || has("https://")) && (plain || !s.contains(|c: char| c.is_whitespace() || c.is_control() || c == '"'))
}

/// Some providers leave codes of web pages in their titles, such as "Leif &amp; Billy".
pub fn without_codes(text: &str) -> std::borrow::Cow<'_, str> {
    const CODES: [(&str, &str); 6] = [("&amp;", "&"), ("&#39;", "'"), ("&#039;", "'"), ("&apos;", "'"), ("&quot;", "'"), ("&nbsp;", " ")];
    let mut text = std::borrow::Cow::Borrowed(text);
    if text.contains('&') {
        for (code, is) in CODES {
            if text.contains(code) {
                text = text.replace(code, is).into();
            }
        }
    }
    text
}

pub fn parse_playlist(text: String) -> Playlist {
    let text = tidied(text);
    let mut list = parse(&text);
    list.text = text;
    list.entries.shrink_to_fit();
    list.collect();
    list
}

fn tidied(text: String) -> String {
    // Only in the lines about titles. An address must stay as it is.
    let coded = |at: usize| ["&amp;", "&#", "&quot;", "&apos;", "&nbsp;"].iter().any(|c| text[at..].starts_with(c));
    if text.match_indices('&').any(|(at, _)| coded(at)) {
        text.split_inclusive('\n').map(|l| if l.trim_start().starts_with("#EXTINF") { without_codes(l) } else { l.into() }).collect()
    } else {
        text
    }
}

/// Raise this when `parse_playlist` makes something else of a text than before. `what_a_playlist_becomes` in
/// the tests tells when that is.
const PARSED: u32 = 2;

/// What `parse_playlist` has found, for doing without that the next time: a slow TV takes long for it. It holds
/// only places in the text and the names of shows. A number takes a byte for every seven bits.
struct Pen(Vec<u8>, i64);

impl Pen {
    fn number(&mut self, mut n: u64) {
        while n > 127 {
            self.0.push(n as u8 | 128);
            n >>= 7;
        }
        self.0.push(n as u8);
    }
    /// From where the one before ended, because most follow each other.
    fn span(&mut self, s: Span) {
        let step = s.0 as i64 - self.1;
        self.number((step << 1 ^ step >> 63) as u64);
        self.number((s.1 - s.0) as u64);
        self.1 = s.1 as i64;
    }
    fn text(&mut self, t: &str) {
        self.number(t.len() as u64);
        self.0.extend_from_slice(t.as_bytes());
    }
}

struct Eye<'a>(&'a [u8], i64, &'a str);

impl Eye<'_> {
    fn number(&mut self) -> Option<u64> {
        let mut n = 0;
        for shift in (0..64).step_by(7) {
            let (b, rest) = self.0.split_first()?;
            self.0 = rest;
            n |= ((b & 127) as u64) << shift;
            if b & 128 == 0 {
                return Some(n);
            }
        }
        None
    }
    fn small<T: TryFrom<u64>>(&mut self) -> Option<T> {
        self.number()?.try_into().ok()
    }
    /// How many follow. Each takes a byte at least.
    fn count(&mut self) -> Option<usize> {
        self.small().filter(|n| *n <= self.0.len())
    }
    fn span(&mut self) -> Option<Span> {
        let n = self.number()?;
        let from = self.1.checked_add((n >> 1) as i64 ^ -((n & 1) as i64))?;
        let to = from.checked_add(self.small()?)?;
        self.1 = to;
        self.2.get(usize::try_from(from).ok()?..usize::try_from(to).ok()?)?;
        Some((from as u32, to as u32))
    }
    fn text(&mut self) -> Option<String> {
        let n = self.count()?;
        let (t, rest) = self.0.split_at(n);
        self.0 = rest;
        String::from_utf8(t.into()).ok()
    }
}

impl Playlist {
    /// `of` tells which file the text is in.
    pub fn index(&self, of: &[u8]) -> Vec<u8> {
        let mut p = Pen(Vec::with_capacity(self.entries.len() * 16), 0);
        [PARSED, shows::RULES].iter().for_each(|n| p.number(*n as u64));
        p.number(of.len() as u64);
        p.0.extend_from_slice(of);
        p.number(self.text.len() as u64);
        p.text(&self.guide_link);
        p.number(self.groups.len() as u64);
        for g in &self.groups {
            p.text(&g.name);
            g.counts.iter().for_each(|n| p.number(*n as u64));
        }
        p.number(self.entries.len() as u64);
        for e in &self.entries {
            let kind = VIDEO.iter().position(|v| *v == e.kind).unwrap_or(VIDEO.len());
            p.number(e.section as u64 | (kind as u64) << 2);
            p.number(e.group as u64);
            p.number(e.kept as u64);
            p.number((e.show.wrapping_add(1)) as u64);
            [e.guide_id, e.logo, e.title, e.url].iter().for_each(|s| p.span(*s));
        }
        p.number(self.shows.len() as u64);
        for s in &self.shows {
            p.text(&s.name);
            p.text(&s.base);
            p.number(s.also.len() as u64);
            s.also.iter().for_each(|a| p.text(a));
            p.number(s.group as u64);
            p.number(s.episodes.len() as u64);
            s.episodes.iter().for_each(|e| [e.item, e.season as u32, e.number as u32].iter().for_each(|n| p.number(*n as u64)));
            p.number(s.series.len() as u64);
            s.series.iter().for_each(|(n, at)| [*n, *at as u64].iter().for_each(|n| p.number(*n)));
            p.number(s.stub.map_or(0, |n| n as u64 + 1));
            p.number(self.show_mark(s));
        }
        // In their order, so that the same list always gives the same.
        let mut full: Vec<_> = self.full.iter().collect();
        full.sort();
        p.number(full.len() as u64);
        for (n, s) in full {
            p.number(*n as u64);
            p.span(*s);
        }
        let mut past: Vec<_> = self.past.iter().collect();
        past.sort();
        p.number(past.len() as u64);
        for (n, (kind, form)) in past {
            p.number(*n as u64);
            p.span(*kind);
            p.span(*form);
        }
        p.number(self.stubs.len() as u64);
        for s in &self.stubs {
            [s.item as u64, s.series, s.changed as u64].iter().for_each(|n| p.number(*n));
        }
        p.0
    }

    /// The list again. The text comes back if the index is not of this one, was made by other rules, or is damaged.
    pub fn by_index(text: String, of: &[u8], index: &[u8]) -> Result<Self, String> {
        // It was tidied before it was saved, which only ever makes it shorter. Looking once more takes long.
        let text = if Self::length(of, index).is_some_and(|n| n == text.len()) { text } else { tidied(text) };
        match Self::read_index(&text, of, index) {
            Some(list) => Ok(Self { text, ..list }),
            None => Err(text),
        }
    }

    /// How long the text is that the index belongs to, or None if it is not of that file or by other rules.
    pub fn length(of: &[u8], index: &[u8]) -> Option<usize> {
        Self::begun(&mut Eye(index, 0, ""), of)
    }
    fn begun(e: &mut Eye, of: &[u8]) -> Option<usize> {
        if e.number()? != PARSED as u64 || e.number()? != shows::RULES as u64 || e.count()? != of.len() {
            return None;
        }
        e.0 = e.0.strip_prefix(of)?;
        e.small()
    }

    fn read_index(text: &str, of: &[u8], index: &[u8]) -> Option<Self> {
        let mut e = Eye(index, 0, text);
        if Self::begun(&mut e, of)? != text.len() {
            return None;
        }
        let mut list = Self { guide_link: e.text()?, ..Default::default() };
        for _ in 0..e.count()? {
            let name = e.text()?;
            let mut counts = [0; 4];
            for c in &mut counts {
                *c = e.small()?;
            }
            list.groups.push(Group { search: name.to_lowercase(), name, counts });
        }
        let groups = list.groups.len();
        let many = e.count()?;
        list.entries.reserve_exact(many);
        for _ in 0..many {
            let what = e.number()?;
            let section = [Section::Live, Section::Movies, Section::Series][..].get(what as usize & 3).copied()?;
            let kind = VIDEO.get((what >> 2) as usize).copied().unwrap_or(LIVE);
            let group = e.small().filter(|g| (*g as usize) < groups)?;
            let (kept, show) = (e.small()?, e.small::<u32>()?.wrapping_sub(1));
            let (guide_id, logo, title, url) = (e.span()?, e.span()?, e.span()?, e.span()?);
            list.entries.push(Entry { title, url, guide_id, logo, group, kind, section, kept, show });
        }
        let item = |e: &mut Eye| e.small::<u32>().filter(|n| (*n as usize) < many);
        for _ in 0..e.count()? {
            let (name, base) = (e.text()?, e.text()?);
            let also = (0..e.count()?).map(|_| e.text()).collect::<Option<_>>()?;
            let group = e.small().filter(|g| *g < groups)?;
            let episodes = (0..e.count()?).map(|_| Some(shows::Episode { item: item(&mut e)?, season: e.small()?, number: e.small()? })).collect::<Option<_>>()?;
            let series = (0..e.count()?).map(|_| Some((e.number()?, e.number()? as i64))).collect::<Option<_>>()?;
            let stub = match e.small::<u32>()? {
                0 => None,
                n => Some(n - 1).filter(|n| (*n as usize) < many).map(Some)?,
            };
            let mark = OnceLock::from(e.number()?);
            list.shows.push(Show { name, base, also, group, episodes, series, stub, mark });
        }
        if list.entries.iter().any(|e| e.show != NONE && e.show as usize >= list.shows.len()) {
            return None;
        }
        for _ in 0..e.count()? {
            list.full.insert(item(&mut e)?, e.span()?);
        }
        for _ in 0..e.count()? {
            list.past.insert(item(&mut e)?, (e.span()?, e.span()?));
        }
        for _ in 0..e.count()? {
            list.stubs.push(Stub { item: item(&mut e)?, series: e.number()?, changed: e.number()? as i64 });
        }
        (e.0.is_empty() && many > 0).then_some(list)
    }
}

fn parse(text: &str) -> Playlist {
    if text.len() > u32::MAX as usize {
        return Playlist::default();
    }
    let span = |part: &str| {
        // Every part is a slice of `text`, except the empty ones.
        if part.is_empty() { return (0, 0) }
        let start = part.as_ptr() as usize - text.as_ptr() as usize;
        (start as u32, (start + part.len()) as u32)
    };
    let mut list = Playlist::default();
    let mut index: HashMap<&str, usize> = HashMap::new();
    let mut entry: Option<&str> = None;
    let mut before = ("", 0);
    for (n, line) in text.trim_start_matches('\u{feff}').lines().enumerate() {
        let line = line.trim();
        if n == 0 && line.starts_with("#EXTM3U") {
            // Covers both url-tvg and x-tvg-url. Some playlists list several addresses.
            let link = [attr(line, "url-tvg=\""), attr(line, "tvg-url=\"")].into_iter().find(|l| !l.is_empty());
            let link = link.unwrap_or("").split(',').next().unwrap_or("").trim();
            if is_web_link(link) {
                list.guide_link = link.to_string();
            }
        } else if line.starts_with("#EXTINF") {
            entry = Some(line);
        } else if !line.is_empty() && !line.starts_with('#') {
            let Some(info) = entry.take() else { continue };
            if !is_web_link(line) {
                continue;
            }
            let about = Told::by(info);
            let name = about.group;
            let name = if name.is_empty() { "(no category)" } else { name };
            let groups = &mut list.groups;
            // Most follow another one of their category.
            if before.0 != name {
                before = (name, *index.entry(name).or_insert_with(|| {
                    groups.push(Group { name: name.to_string(), search: name.to_lowercase(), counts: [0; 4] });
                    groups.len() - 1
                }));
            }
            let group = before.1;
            let title = about.title;
            let (kind, section) = sort_out(line, title);
            if section == Section::Series && shows::nameless(title) {
                let full = attr(info, "tvg-name=\"");
                if shows::place(full).is_some() && !shows::nameless(full) {
                    list.full.insert(list.entries.len() as u32, span(full));
                }
            }
            if section != Section::Series {
                groups[group].counts[section as usize] += 1;
                groups[group].counts[Section::All as usize] += 1;
            }
            let mut kept = 0;
            if section == Section::Live && (info.contains("catchup") || info.contains("tvg-rec=") || info.contains("timeshift=")) {
                let (kind, form) = (attr(info, "catchup=\""), attr(info, "catchup-source=\""));
                let kind = if kind.is_empty() { attr(info, "catchup-type=\"") } else { kind };
                let days = ["catchup-days=\"", "tvg-rec=\"", " timeshift=\""].iter().find_map(|a| attr(info, a).parse::<u32>().ok());
                let none = ["none", "no", "0", "false", "off", "disabled"].iter().any(|n| kind.eq_ignore_ascii_case(n));
                kept = if none { 0 } else { days.unwrap_or(if kind.is_empty() && form.is_empty() { 0 } else { 3 }).min(30) as u8 };
                if kept > 0 && !(kind.is_empty() && form.is_empty()) {
                    list.past.insert(list.entries.len() as u32, (span(kind), span(form)));
                }
            }
            if section == Section::Series && line.contains(STUB) {
                list.stubs.extend(stub(list.entries.len(), line));
            }
            list.entries.push(Entry {
                title: span(title),
                url: span(line),
                guide_id: span(about.guide_id),
                logo: span(about.logo),
                group: group as u32,
                kind,
                section,
                kept,
                show: NONE,
            });
        }
    }
    list
}

pub fn words(text: &str) -> Vec<String> {
    text.to_lowercase().split_whitespace().map(str::to_string).collect()
}

pub fn has_words(text: &str, words: &[String]) -> bool {
    words.iter().all(|w| text.contains(w.as_str()))
}

/// Identifies a whole show. The provider has no number for it, so its name and category do.
pub fn show_key(account: &str, group: &str, name: &str) -> String {
    show_key_of(account, show_mark(group, name))
}
fn show_mark(group: &str, name: &str) -> u64 {
    hash(&format!("{group}\n{}", shows::same(name)))
}
pub fn show_key_of(account: &str, mark: u64) -> String {
    format!("{account}/show/{mark:016x}")
}
/// The marks of the shows among these keys.
pub fn marks_of<'a>(keys: impl Iterator<Item = &'a str>) -> HashSet<u64> {
    keys.filter_map(|k| u64::from_str_radix(k.split_once("/show/")?.1, 16).ok()).collect()
}

/// The same as versions before 1.4.2 made it, and those before 1.6.0.
pub fn old_show_keys(account: &str, group: &str, name: &str) -> [String; 2] {
    [shows::plain(name), shows::same_before(name)].map(|n| format!("{account}/show/{:016x}", hash(&format!("{group}\n{n}"))))
}

/// The titles of a section in the groups that `group` accepts, and that contain all words of the search.
pub fn filter(list: &Playlist, section: Section, group: impl Fn(usize, Section) -> bool, search: &str) -> Vec<usize> {
    let words = words(search);
    // A series may have another name than its episodes tell.
    let named: Vec<bool> = if words.is_empty() { vec![] } else { list.shows.iter().map(|s| s.name != s.base && has_words(&s.name.to_lowercase(), &words)).collect() };
    let hit = |n: usize, i: &Item| section.has(i.section) && group(i.group, i.section) && (words.is_empty() || has_words(&i.title.to_lowercase(), &words) || list.show_of(n).is_some_and(|s| named[s]));
    list.items().enumerate().filter(|(n, i)| hit(*n, i)).map(|(n, _)| n).collect()
}

/// The guide named in the playlist, or the usual address for "get.php" playlists.
pub fn guide_link(in_playlist: &str, playlist_link: &str) -> String {
    if !in_playlist.is_empty() {
        return in_playlist.to_string();
    }
    if let Some((base, query)) = playlist_link.split_once("/get.php?") {
        let login: Vec<_> = query.split('&').filter(|p| p.starts_with("username=") || p.starts_with("password=")).collect();
        if !login.is_empty() {
            return format!("{base}/xmltv.php?{}", login.join("&"));
        }
    }
    String::new()
}

pub fn host(link: &str) -> &str {
    let rest = link.split_once("://").map_or("", |(_, r)| r);
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = host.rsplit('@').next().unwrap_or("");
    host.split(':').next().unwrap_or("")
}

pub fn safe_file_name(title: &str, ext: &str) -> String {
    let clean: String = title.chars().map(|c| if c.is_control() || "<>:\"/\\|?*".contains(c) { '_' } else { c }).take(120).collect();
    let mut clean = clean.trim_matches([' ', '.']).to_string();
    let stem = clean.split('.').next().unwrap_or("").trim().to_uppercase();
    let numbered = |p: &str| stem.strip_prefix(p).is_some_and(|n| n.len() == 1 && n.as_bytes()[0].is_ascii_digit());
    if clean.is_empty() || ["CON", "PRN", "AUX", "NUL"].contains(&stem.as_str()) || numbered("COM") || numbered("LPT") {
        clean = format!("video {clean}").trim().to_string();
    }
    format!("{clean}.{ext}")
}

/// Identifies a title in the watch history. It survives playlist refreshes and never contains the login:
/// for ".../movie/user/password/123.mkv" it is "movie/123", for anything else a hash of the address.
/// The account keeps equal numbers from different playlists apart.
pub fn key(account: &str, url: &str) -> String {
    if let Some((rest, id)) = numbered(url) {
        // "http:", "", the host, and then at least a user and a password.
        let mut before = rest.rsplit('/');
        let (_, _, section) = (before.next(), before.next(), before.next());
        let many = rest.bytes().filter(|b| *b == b'/').count();
        if many >= 4 {
            return format!("{account}/{}/{id}", section.filter(|_| many > 4).unwrap_or(LIVE));
        }
    }
    format!("{account}/link/{:016x}", hash(url))
}

/// What is before the last "/" of an address, and the number after it, if it is one.
fn numbered(url: &str) -> Option<(&str, &str)> {
    // Few have either, and looking for one of them at a time is several times as quick.
    let cut = [b'?', b'#'].iter().any(|b| url.as_bytes().contains(b));
    let path = if cut { url.split(['?', '#']).next().unwrap_or("") } else { url };
    let (rest, file) = path.rsplit_once('/')?;
    let id = file.split('.').next().unwrap_or("");
    (!id.is_empty() && id.bytes().all(|b| b.is_ascii_digit())).then_some((rest, id))
}

/// Some keys that are looked for among all titles. It tells of nearly every title that it is none of them, without
/// making its key: that took a slow TV seconds.
pub struct Sought {
    /// How the numbers end.
    ends: HashSet<u32>,
    /// The same of even less of them.
    some: Vec<bool>,
    /// Some are made from a whole address.
    links: bool,
}

impl Sought {
    pub fn new<'a>(keys: impl Iterator<Item = &'a str>) -> Self {
        let mut s = Self { ends: HashSet::new(), some: vec![false; 4096], links: false };
        for key in keys {
            let id = key.rsplit('/').next().unwrap_or("");
            if key.contains("/link/") {
                s.links = true;
            } else if !key.contains("/show/") && !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()) {
                s.ends.insert(end_of(id));
                s.some[end_of(id) as usize % 4096] = true;
            }
        }
        s
    }
    /// False if this title is surely none of them.
    pub fn may_be(&self, list: &Playlist, n: usize) -> bool {
        self.links || !self.ends.is_empty() && self.is_end(list.end_of(n))
    }
    fn is_end(&self, end: u32) -> bool {
        self.some[end as usize % 4096] && self.ends.contains(&end)
    }
}

/// Of a number as it is written, which can be of any length. Zeros before it make no difference here.
fn end_of(id: &str) -> u32 {
    id.bytes().fold(0u32, |n, b| n.wrapping_mul(10).wrapping_add((b - b'0') as u32)).min(NONE - 1)
}

pub fn hash(text: &str) -> u64 {
    text.bytes().fold(0xcbf29ce484222325, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3))
}

/// Playback position as "1:02:03" or "2:03".
pub fn clock(ms: i64) -> String {
    let s = ms.max(0) / 1000;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}

/// New keys for titles that are gone from the playlist but are there again under the same name.
/// Providers renumber their films, and links that hold a login change with it.
pub fn moved<'a>(list: &Playlist, account: &str, known: impl Iterator<Item = (&'a str, &'a str)>) -> HashMap<String, String> {
    let mut gone: HashMap<&str, Vec<&str>> = HashMap::new();
    for (key, title) in known {
        gone.entry(title).or_default().push(key);
    }
    if gone.is_empty() || list.len() == 0 {
        return HashMap::new();
    }
    // Only titles with a known name need their key worked out.
    let mut there: HashMap<&str, Vec<String>> = HashMap::new();
    let wanted: HashSet<&str> = gone.values().flatten().copied().collect();
    let sought = Sought::new(wanted.iter().copied());
    let found: HashSet<String> = (0..list.len()).filter(|n| sought.may_be(list, *n)).map(|n| key(account, list.item(n).url)).filter(|k| wanted.contains(k.as_str())).collect();
    gone.retain(|_, keys| keys.iter().any(|k| !found.contains(*k)));
    if gone.is_empty() {
        return HashMap::new();
    }
    // Most titles are not even as long as one of those, or end in another way.
    let some = |t: &[u8]| t.iter().rev().take(4).fold(t.len(), |n, b| n * 7 + *b as usize) % 4096;
    let mut like = vec![false; 4096];
    gone.keys().for_each(|t| like[some(t.as_bytes())] = true);
    let all = list.text.as_bytes();
    let near = list.entries.iter().enumerate().filter(|(_, e)| like[some(&all[e.title.0 as usize..e.title.1 as usize])]).map(|(n, _)| list.item(n));
    for i in near.filter(|i| gone.contains_key(i.title)) {
        let key = key(account, i.url);
        if !found.contains(&key) {
            there.entry(i.title).or_default().push(key);
        }
    }
    let mut out = HashMap::new();
    for (title, keys) in gone {
        let new = there.remove(title).unwrap_or_default();
        // It could be the same episode of any series. Better no place to resume than a wrong one.
        if new.len() > 1 && shows::nameless(title) {
            continue;
        }
        out.extend(keys.into_iter().filter(|k| !found.contains(*k)).map(str::to_string).zip(new));
    }
    out
}

/// Words that say how a copy is encoded, not what it is. Some providers write them in small capitals.
const QUALITY: [&str; 34] = [
    "4k", "8k", "uhd", "fhd", "qhd", "hd", "sd", "lq", "hq", "hevc", "h264", "h265", "x264", "x265", "avc", "av1", "hdr", "hdr10",
    "2160p", "1440p", "1080p", "1080i", "720p", "576p", "480p", "50fps", "60fps", "ᴴᴰ", "ᶠᴴᴰ", "ᵁᴴᴰ", "ˢᴰ", "⁴ᴷ", "ᴴᴱⱽᶜ", "ᴿᴬᵂ",
];

/// The words of a title, each with whether it only tells the quality. "+" counts: "TV4+" is not "TV4".
fn title_words(title: &str) -> impl Iterator<Item = (&str, bool)> {
    title.split(|c: char| !c.is_alphanumeric() && c != '+').filter(|w| !w.is_empty()).map(|w| (w, QUALITY.iter().any(|q| q.eq_ignore_ascii_case(w))))
}

fn same_title(a: &str, b: &str) -> bool {
    let name = |t| title_words(t).filter(|(_, quality)| !quality).map(|(w, _)| w);
    let same = |(a, b): (&str, &str)| a.chars().flat_map(char::to_lowercase).eq(b.chars().flat_map(char::to_lowercase));
    let (mut a, mut b) = (name(a), name(b));
    let mut any = false;
    loop {
        match (a.next(), b.next()) {
            (None, None) => return any,
            (Some(x), Some(y)) if same((x, y)) => any = true,
            _ => return false,
        }
    }
}

/// "4K HEVC" for "Film 4K (HEVC)". Empty if the title doesn't say.
pub fn quality(title: &str) -> String {
    title_words(title).filter(|(_, quality)| *quality).map(|(w, _)| w.to_uppercase()).collect::<Vec<_>>().join(" ")
}

/// A name without words such as "4K".
pub fn without_quality(title: &str) -> String {
    let end = title.split_whitespace().rev().take_while(|w| title_words(w).all(|(_, quality)| quality)).count();
    let words: Vec<&str> = title.split_whitespace().collect();
    words[..words.len() - end].join(" ").trim_matches([' ', '-', '|', ':']).to_string()
}

/// The name of a channel without the country before it and the quality after it: "One" for
/// "FI: One | FHD". Only what is surely one of these goes.
pub fn tidy_name(title: &str) -> String {
    const LONG: [&str; 22] = ["SWE", "NOR", "FIN", "DEN", "DNK", "ISL", "GER", "DEU", "AUT", "SUI", "FRA", "ITA", "ESP", "POR", "POL", "NED", "NLD", "BEL", "USA", "CAN", "AUS", "EST"];
    let land = |s: &str| s.len() == 2 && s.bytes().all(|b| b.is_ascii_uppercase()) || LONG.contains(&s);
    let t = title.trim();
    let open = t.trim_start_matches(['|', '[', '(', '┃', ' ']);
    let end = open.find(|c: char| !c.is_ascii_uppercase()).unwrap_or(open.len());
    let (code, rest) = open.split_at(end);
    let after = rest.trim_start_matches(' ');
    // "SE: One", "|SE| One" and "SE - One", but not "AB One" or "TV-One".
    let marked = after.starts_with([':', '|', ']', ')', '┃', '★']) || rest.starts_with(" -") || rest.starts_with(" •");
    let name = if land(code) && marked { after.trim_start_matches([':', '|', ']', ')', '┃', '★', '-', '•', ' ']) } else { t };
    let short = without_quality(name);
    let short = short.trim_end_matches(['|', '-', '┃', '(', '[', ' ']);
    if short.chars().any(char::is_alphanumeric) { short.to_string() } else { t.to_string() }
}

/// "Film" of "Film (2024)", if it ends with this year.
pub fn without_year(title: &str, year: u16) -> &str {
    let t = title.trim_end();
    let short = [format!("({year})"), format!("[{year}]"), format!(" {year}")].iter().find_map(|y| t.strip_suffix(y.as_str())).unwrap_or(t);
    let short = short.trim_end_matches([' ', '-', '–', '|', ',']);
    if short.is_empty() { t } else { short }
}

/// How much a copy probably needs, going by its name. Only good for comparing copies of one title.
pub fn weight(title: &str) -> u32 {
    let has = |names: &[&str]| title_words(title).any(|(w, quality)| quality && names.iter().any(|n| n.eq_ignore_ascii_case(w)));
    let size = if has(&["8k", "4k", "uhd", "2160p", "ᵁᴴᴰ", "⁴ᴷ"]) {
        80
    } else if has(&["fhd", "qhd", "1440p", "1080p", "1080i", "ᶠᴴᴰ"]) {
        60
    } else if has(&["sd", "lq", "576p", "480p", "ˢᴰ"]) {
        20
    } else if has(&["hd", "720p", "ᴴᴰ"]) {
        40
    } else {
        30
    };
    if has(&["hevc", "h265", "x265", "av1", "ᴴᴱⱽᶜ"]) { size - 5 } else { size }
}

/// The best copies that are lighter than the one with this key, at most two.
pub fn lighter(list: &Playlist, account: &str, key: &str) -> Vec<(String, String, String)> {
    let Some(n) = list.items().position(|i| self::key(account, i.url) == key) else { return vec![] };
    let weight = |n: usize| self::weight(list.item(n).title);
    let mut copies: Vec<usize> = versions(list, n).into_iter().filter(|c| weight(*c) < weight(n)).collect();
    copies.sort_by_key(|c| std::cmp::Reverse(weight(*c)));
    copies.dedup_by_key(|c| weight(*c));
    let describe = |c: usize| {
        let i = list.item(c);
        let quality = quality(i.title);
        let name = if quality.is_empty() { "Standard".into() } else { quality };
        (self::key(account, i.url), name, format!("{}\n{}", i.title, list.groups[i.group].name))
    };
    copies.into_iter().take(2).map(describe).collect()
}

/// All copies of a title in the playlist, itself included.
pub fn versions(list: &Playlist, n: usize) -> Vec<usize> {
    let i = list.item(n);
    // "EP01" of one series is not a copy of "EP01" of another.
    if shows::nameless(i.title) {
        return vec![n];
    }
    let mut seen = std::collections::HashSet::new();
    let same = |o: &Item| o.is_live() == i.is_live() && same_title(o.title, i.title);
    list.items().enumerate().filter(|(_, o)| same(o)).filter(|(_, o)| seen.insert(o.url)).map(|(n, _)| n).collect()
}
