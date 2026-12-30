//! Reading playlists and TV guides, and the pure helpers around them.
use crate::shows::{self, Show};
use std::collections::{HashMap, HashSet};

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
    pub fn has(self, other: Section) -> bool {
        self == Section::All || self == other
    }
}

/// The kind of file and the section. The address decides where it can, as in ".../series/user/password/5.mkv".
fn sort_out(url: &str, title: &str) -> (&'static str, Section) {
    let kind = kind_of(url);
    let path = url.split(['?', '#']).next().unwrap_or("");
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
        self.names = Default::default();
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
    let path = url.split(['?', '#']).next().unwrap_or("");
    let file = path.rsplit('/').next().unwrap_or("");
    let ext = file.rsplit_once('.').map_or("", |(_, e)| e);
    VIDEO.iter().find(|v| v.eq_ignore_ascii_case(ext)).copied().unwrap_or(LIVE)
}

pub fn is_web_link(s: &str) -> bool {
    let has = |p: &str| s.len() > p.len() && s.is_char_boundary(p.len()) && s[..p.len()].eq_ignore_ascii_case(p);
    (has("http://") || has("https://")) && !s.contains(|c: char| c.is_whitespace() || c.is_control() || c == '"')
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

pub fn parse_playlist(mut text: String) -> Playlist {
    // Only in the lines about titles. An address must stay as it is.
    if ["&amp;", "&#", "&quot;", "&apos;", "&nbsp;"].iter().any(|c| text.contains(c)) {
        text = text.split_inclusive('\n').map(|l| if l.trim_start().starts_with("#EXTINF") { without_codes(l) } else { l.into() }).collect();
    }
    let mut list = parse(&text);
    list.text = text;
    list.entries.shrink_to_fit();
    list.collect();
    list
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
            let name = attr(info, "group-title=\"");
            let name = if name.is_empty() { "(no category)" } else { name };
            let groups = &mut list.groups;
            let group = *index.entry(name).or_insert_with(|| {
                groups.push(Group { name: name.to_string(), search: name.to_lowercase(), counts: [0; 4] });
                groups.len() - 1
            });
            let title = title_of(info);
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
                guide_id: span(attr(info, "tvg-id=\"")),
                logo: span(attr(info, "tvg-logo=\"")),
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
    format!("{account}/show/{:016x}", hash(&format!("{group}\n{}", shows::same(name))))
}

/// The same as versions before 1.4.2 made it, and those before 1.6.0.
pub fn old_show_keys(account: &str, group: &str, name: &str) -> [String; 2] {
    [shows::plain(name), shows::same_before(name)].map(|n| format!("{account}/show/{:016x}", hash(&format!("{group}\n{n}"))))
}

/// The titles of a section in the groups that `group` accepts, and that contain all words of the search.
pub fn filter(list: &Playlist, section: Section, group: impl Fn(usize) -> bool, search: &str) -> Vec<usize> {
    let words = words(search);
    // A series may have another name than its episodes tell.
    let named: Vec<bool> = if words.is_empty() { vec![] } else { list.shows.iter().map(|s| s.name != s.base && has_words(&s.name.to_lowercase(), &words)).collect() };
    let hit = |n: usize, i: &Item| section.has(i.section) && group(i.group) && (words.is_empty() || has_words(&i.title.to_lowercase(), &words) || list.show_of(n).is_some_and(|s| named[s]));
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
    let path = url.split(['?', '#']).next().unwrap_or("");
    let parts: Vec<&str> = path.split('/').skip(3).collect();
    let id = parts.last().map_or("", |f| f.split('.').next().unwrap_or(""));
    if parts.len() >= 3 && !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()) {
        let section = if parts.len() > 3 { parts[parts.len() - 4] } else { LIVE };
        return format!("{account}/{section}/{id}");
    }
    format!("{account}/link/{:016x}", hash(url))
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
    let wanted: std::collections::HashSet<&str> = gone.values().flatten().copied().collect();
    let mut found = std::collections::HashSet::new();
    for i in list.items() {
        let key = key(account, i.url);
        if wanted.contains(key.as_str()) {
            found.insert(key);
        } else if gone.contains_key(i.title) {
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
