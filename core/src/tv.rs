//! The app for a TV, apart from drawing and playing: its places, lists, menus and settings, as a
//! remote control walks through them. What it knows and decides comes from `library`.
use crate::accounts::Account;
use crate::data::{self, Playlist, Section};
use crate::guide::{self, Guide};
use crate::info::{self, Info, Infos};
use crate::library::{self, Library, Line, Row, View, count};
use crate::names::{Names, Wanted};
use crate::order::{self, Only, Order, Sort};
use crate::skip::{Chapter, Skip};
use crate::store::{self, LIVE_BUFFERS, REFRESH_HOURS, Watched, refresh_name};
use crate::themes::{Colours, THEMES};
use crate::{now, shows, subscription, when};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// What the rail at the left goes to, in its order.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Place {
    Search,
    Live,
    /// Channels below each other, with their programmes along the time.
    Guide,
    Movies,
    Series,
    Favourites,
    Continue,
}

impl Place {
    pub const EVERY: [Place; 7] = [Place::Search, Place::Live, Place::Guide, Place::Movies, Place::Series, Place::Favourites, Place::Continue];

    fn section(self) -> Option<Section> {
        [Some(Section::All), Some(Section::Live), Some(Section::Live), Some(Section::Movies), Some(Section::Series), None, None][self as usize]
    }
}

/// An entry beside the list: a category, or a season of the open series.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Side {
    pub name: String,
    pub note: String,
    /// Something new that nobody has seen yet.
    pub news: bool,
}

/// Something to play, and where it starts.
#[derive(Clone, PartialEq, Debug)]
pub struct Play {
    pub row: usize,
    pub key: String,
    pub title: String,
    pub live: bool,
    pub start: i64,
    pub length: i64,
    pub url: String,
    /// The title of the next episode, and whether there is an earlier one.
    pub next: String,
    pub earlier: bool,
    /// It is an episode, so its intro may be known by its sound.
    pub listen: bool,
}

/// What a title is about, or what a channel shows.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct About {
    pub title: String,
    pub facts: String,
    pub text: String,
    /// More of it is on its way: ask again in a moment.
    pub waiting: bool,
    /// How much of a programme has been shown.
    pub part: Option<f32>,
}

/// A line of the settings: a heading if it has no value.
#[derive(Clone, PartialEq, Debug)]
pub struct Setting {
    pub name: &'static str,
    pub value: Option<String>,
}

/// How large everything can be drawn. A large TV that is far away needs more than a near one.
const SIZES: [(u32, &str); 6] = [(60, "Smallest"), (70, "Smaller"), (80, "Usual"), (90, "Larger"), (100, "Large"), (115, "Largest")];

#[derive(Clone, Copy, PartialEq, Debug)]
enum What {
    Heading(&'static str),
    Colours,
    Size,
    Covers,
    Images,
    Details,
    Next,
    Intro,
    Buffer,
    Refresh,
    Descriptions,
    Updates,
}

/// The settings in their order.
const SETTINGS: [What; 15] = [
    What::Heading("How it looks"), What::Colours, What::Size, What::Covers, What::Images, What::Details,
    What::Heading("Playing"), What::Next, What::Intro, What::Buffer,
    What::Heading("The app"), What::Updates,
    What::Heading("Playlist"), What::Refresh, What::Descriptions,
];

/// An entry of the menu that opens when OK is held.
#[derive(Clone, PartialEq, Debug)]
pub struct Offer {
    pub name: String,
    pub what: Deed,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Deed {
    /// Another menu.
    More(Vec<Offer>),
    Open(usize),
    Play { row: usize, begin: bool },
    Favourite(Row),
    MoveFavourite { row: usize, to: usize },
    /// Playlist items, and whether they are watched.
    Mark(Vec<usize>, bool),
    Forget(String),
    Hide(String, bool),
    MoveCategory { from: usize, to: usize },
    /// Lets the user move this category with the arrows, by its name.
    Carry(String),
    Order(Order),
    Sort(Sort),
    Only(Only),
    /// Shows these channels in the TV guide.
    Guide(View),
    /// Gives a setting, by its line, one of its values.
    Set(usize, usize),
    /// Removes the playlist in use.
    Remove,
    Nothing,
}

/// What the screen has to do after a deed.
#[derive(Clone, PartialEq, Debug)]
pub enum Then {
    /// Draw the lists anew, with this row chosen.
    Lists(usize),
    /// Show the next menu.
    Menu,
    Play(usize, bool),
    /// A series was opened, at this row.
    Opened(usize),
    Settings,
    /// The playlist was removed: begin anew.
    Begin,
    /// The arrows move this entry beside the list, until OK is pressed.
    Carry(usize),
}

const NOT_SAVED: &str = "Your watch history or favourites could not be saved. Is the storage full? The earlier copy is kept.";
/// After a refresh that failed, the next one waits this long.
const RETRY: Duration = Duration::from_secs(1800);
/// So long until the provider's lists are searched for names again.
const NAMES: Duration = Duration::from_secs(600);

#[derive(Default)]
pub struct Tv {
    pub lib: Library,
    /// Where a series was opened from: the list, the row in it, and what was searched for.
    back: Option<(View, usize, String)>,
    /// The search is open, or the TV guide.
    searching: bool,
    timeline: bool,
    opened: HashMap<String, bool>,
    new: Vec<usize>,
    offers: Vec<Offer>,
    tried: Option<Instant>,
    note: String,
    guide: Guide,
    texts: Option<guide::Reader>,
    guide_tried: Option<Instant>,
    infos: Option<Infos>,
    /// Counts what has arrived that rows may show, so that the screen draws them anew.
    news: u32,
    names_tried: Option<Instant>,
    skip: Skip,
    /// The key of what plays.
    playing: Option<String>,
    /// The channel that is playing, or played last, and the one before it.
    channels: [String; 2],
}

impl Tv {
    /// With everything that is saved, apart from the playlist. Returns the playlist's account.
    pub fn open(&mut self) -> Option<Account> {
        *self = Tv { lib: Library::open(), ..Default::default() };
        let s = &mut self.lib.settings;
        // The search looks in everything, but nobody wants to begin with that.
        if s.section == Section::All {
            s.section = Section::Live;
        }
        let account = s.accounts.iter().find(|a| a.id == s.active).or(s.accounts.first()).cloned()?;
        self.lib.names = Names::load(&account);
        self.lib.account = account.clone();
        Some(account)
    }

    /// A playlist that is entered again keeps its id, and with that its history and favourites.
    pub fn known_as(&self, mut new: Account) -> Account {
        if let Some(old) = self.lib.settings.accounts.iter().find(|a| a.same_as(&new)) {
            (new.id, new.name) = (old.id.clone(), old.name.clone());
            if new.guide.is_empty() {
                new.guide = old.guide.clone();
            }
        }
        new
    }

    /// Uses this playlist from now on. The others stay, with what was watched in them.
    pub fn use_account(&mut self, account: Account, list: Playlist) {
        self.stopped();
        if self.lib.account.id != account.id {
            (self.guide, self.guide_tried, self.names_tried, self.channels) = Default::default();
            self.texts = None;
            self.infos = None;
        }
        let s = &mut self.lib.settings;
        s.active = account.id.clone();
        match s.accounts.iter_mut().find(|a| a.id == account.id) {
            Some(old) => *old = account.clone(),
            None => s.accounts.push(account.clone()),
        }
        s.save();
        self.lib.names = Names::load(&account);
        (self.lib.account, self.lib.playlist, self.lib.view) = (account, Playlist::default(), View::All);
        self.lib.arrange();
        self.tried = Some(Instant::now());
        self.take(list, "");
    }

    /// The playlist after the one in use, if there are several.
    pub fn next_account(&self) -> Option<Account> {
        let all = &self.lib.settings.accounts;
        let at = all.iter().position(|a| a.id == self.lib.account.id)?;
        Some(all[(at + 1) % all.len()].clone()).filter(|_| all.len() > 1)
    }

    /// Takes a newer playlist into use. `key` is the title that is chosen now: returns its row.
    pub fn take(&mut self, list: Playlist, key: &str) -> usize {
        // They name titles by their numbers in the earlier playlist.
        self.offers.clear();
        self.lib.take(Some(list));
        if !matches!(self.lib.view, View::Show(_)) {
            self.back = None;
        }
        self.update();
        self.row_of(key).unwrap_or(0)
    }

    /// The row that was meant: the list may have changed since it was drawn.
    pub fn meant(&self, row: usize, key: &str) -> usize {
        if key.is_empty() || self.key_at(row) == key { row } else { self.row_of(key).unwrap_or(usize::MAX) }
    }

    /// Whether the playlist should be fetched again now. Never ask this during playback.
    pub fn due(&mut self, starting: bool) -> bool {
        let age = std::fs::metadata(self.lib.account.playlist_file()).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok());
        let due = self.tried.is_none_or(|t| t.elapsed() > RETRY) && store::refresh_due(self.lib.settings.refresh_hours, age, starting);
        if due {
            self.tried = Some(Instant::now());
        }
        due
    }

    /// The same for the TV guide.
    pub fn guide_due(&mut self, starting: bool) -> bool {
        let account = &self.lib.account;
        if account.link.is_empty() || account.guide_links(&self.lib.playlist.guide_link).is_empty() {
            return false;
        }
        let age = std::fs::metadata(account.guide_file(0)).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok());
        let due = self.guide_tried.is_none_or(|t| t.elapsed() > RETRY) && store::refresh_due(self.lib.settings.refresh_hours, age, starting);
        if due {
            self.guide_tried = Some(Instant::now());
        }
        due
    }

    /// Takes a newer TV guide into use.
    pub fn take_guide(&mut self, guide: Guide) {
        self.guide = guide;
        self.guide_tried = Some(Instant::now());
        self.news += 1;
        if let Some(t) = &mut self.texts {
            t.clear();
        }
    }

    /// Series whose names should be looked for now in the provider's lists, if any.
    pub fn nameless(&mut self) -> Option<(Vec<Wanted>, HashMap<String, HashSet<String>>)> {
        let tried = self.names_tried.is_some_and(|t| t.elapsed() < NAMES);
        if tried || self.playing.is_some() || !self.lib.settings.descriptions || self.lib.playlist.shows.is_empty() {
            return None;
        }
        self.names_tried = Some(Instant::now());
        self.lib.nameless()
    }

    /// Takes the names that were found into use. `key` is the title that is chosen now: returns its
    /// row, or None if nothing has changed.
    pub fn take_names(&mut self, names: Names, key: &str) -> Option<usize> {
        if self.lib.names == names {
            return None;
        }
        self.lib.names = names;
        self.offers.clear();
        self.lib.take(None);
        if !matches!(self.lib.view, View::Show(_)) {
            self.back = None;
        }
        self.update();
        Some(self.row_of(key).unwrap_or(0))
    }

    fn update(&mut self) {
        self.lib.update_rows();
        if self.searching && self.lib.view == View::All && self.lib.search.trim().is_empty() {
            // Everything there is would be no answer to nothing.
            self.lib.rows.clear();
            self.lib.found.clear();
        }
        self.opened = self.lib.opened_keys();
        self.new = self.lib.new_items();
    }

    // --- places ---

    pub fn has(&self, place: Place) -> bool {
        place.section().is_none_or(|s| self.lib.playlist.groups.iter().any(|g| g.count(s) > 0))
    }

    pub fn place(&self) -> Place {
        if self.searching {
            return Place::Search;
        }
        if self.timeline {
            return Place::Guide;
        }
        let view = match (&self.lib.view, &self.back) {
            (View::Show(_), Some((view, ..))) => view,
            (view, _) => view,
        };
        match view {
            View::Favourites => Place::Favourites,
            View::Continue | View::History | View::Downloads => Place::Continue,
            _ => match self.lib.section() {
                Section::Movies => Place::Movies,
                Section::Series => Place::Series,
                _ => Place::Live,
            },
        }
    }

    pub fn go(&mut self, place: Place) {
        let channels = |p| matches!(p, Place::Live | Place::Guide);
        // The TV guide shows the category that was open in the list, and the other way round.
        let keep = channels(self.place()) && channels(place) && matches!(self.lib.view, View::All | View::Group(_));
        self.back = None;
        self.lib.search.clear();
        (self.searching, self.timeline) = (place == Place::Search, place == Place::Guide);
        if !keep {
            self.lib.only = Only::Everything;
            self.lib.view = match place {
                Place::Favourites => View::Favourites,
                Place::Continue => View::Continue,
                _ => View::All,
            };
        }
        if let Some(section) = place.section().filter(|s| *s != self.lib.settings.section) {
            self.lib.settings.section = section;
            if place != Place::Search {
                self.lib.settings.save();
            }
        }
        self.update();
    }

    /// Looks for titles with these words.
    pub fn search(&mut self, words: &str) {
        if let (View::Show(_), Some((view, ..))) = (&self.lib.view, self.back.take()) {
            self.lib.view = view;
        }
        self.lib.search = words.into();
        self.update();
    }

    /// Which channels the TV guide shows, in words.
    pub fn guide_name(&self) -> String {
        match &self.lib.view {
            View::Group(name) => name.clone(),
            View::Favourites => "Favourite channels".into(),
            _ => "All channels".into(),
        }
    }

    /// Whether the list shows covers.
    pub fn covers(&self) -> bool {
        let films = match self.lib.view {
            View::All | View::Group(_) => matches!(self.lib.section(), Section::Movies | Section::Series),
            View::Favourites => matches!(self.lib.part, Section::Movies | Section::Series),
            _ => false,
        };
        films && !self.lib.settings.film_list
    }

    /// Categories in the order shown, by their number in the playlist.
    fn groups(&self) -> Vec<usize> {
        let section = self.lib.section();
        self.lib.groups.iter().copied().filter(|g| !self.lib.hidden[*g] && self.lib.playlist.groups[*g].count(section) > 0).collect()
    }

    /// The parts of a playlist that can be searched.
    const SEARCHED: [(Section, &str); 4] = [(Section::All, "Everything"), (Section::Live, "Channels"), (Section::Movies, "Movies"), (Section::Series, "Series")];
    const PARTS: [(Section, &str); 4] = [(Section::All, "All favourites"), (Section::Live, "Channels"), (Section::Movies, "Movies"), (Section::Series, "Series")];

    pub fn side(&self) -> Vec<Side> {
        let lib = &self.lib;
        let entry = |name: &str, n: usize| Side { name: name.into(), note: if n > 0 { count(n) } else { String::new() }, news: false };
        match lib.view {
            View::Show(show) => {
                let news = lib.seasons_with_news(show);
                let note = |p: shows::Progress| if p.done == p.all { "Watched".into() } else if p.done > 0 { format!("{} of {}", p.done, p.all) } else { p.all.to_string() };
                lib.progress_by_season(show).into_iter().map(|(s, p)| Side { name: shows::season_name(s), note: note(p), news: news.contains(&s) }).collect()
            }
            View::Favourites => Self::PARTS.map(|(part, name)| entry(name, lib.favourites.iter().filter(|r| part.has(lib.section_of(**r))).count())).into(),
            View::Continue | View::History | View::Downloads => {
                let news = lib.news().into_iter().map(|(n, p)| Side { name: lib.playlist.shows[n].name.clone(), note: format!("{} new", p.new), news: true });
                [entry("Continue watching", 0), entry("Watch history", 0)].into_iter().chain(news).collect()
            }
            View::All | View::Group(_) if self.searching => Self::SEARCHED.map(|p| entry(p.1, 0)).into(),
            View::All | View::Group(_) => {
                let section = lib.section();
                let all = ["All channels", "All movies", "All series", "Everything"][section as usize];
                let groups = self.groups().into_iter().map(|g| &lib.playlist.groups[g]).map(|g| entry(&g.name, g.count(section)));
                std::iter::once(entry(all, lib.titles(section))).chain(groups).collect()
            }
        }
    }

    /// Which entry beside the list is the one shown. In a series that depends on the row.
    pub fn side_at(&self, row: usize) -> usize {
        match &self.lib.view {
            View::Show(show) => {
                let rows = &self.lib.rows[..(row + 1).min(self.lib.rows.len())];
                let season = rows.iter().rev().find_map(|r| if let Row::Season(s) = r { Some(*s) } else { None });
                self.lib.playlist.shows[*show].seasons().iter().position(|s| Some(*s) == season).unwrap_or(0)
            }
            View::Favourites => Self::PARTS.iter().position(|p| p.0 == self.lib.part).unwrap_or(0),
            View::History => 1,
            _ if self.searching => Self::SEARCHED.iter().position(|p| p.0 == self.lib.settings.section).unwrap_or(0),
            View::Group(name) => self.groups().iter().position(|g| self.lib.playlist.groups[*g].name == *name).map_or(0, |n| n + 1),
            _ => 0,
        }
    }

    /// Shows what an entry beside the list stands for. Returns the row to choose.
    pub fn choose_side(&mut self, n: usize) -> usize {
        match self.lib.view {
            View::Show(show) => {
                let season = self.lib.playlist.shows[show].seasons().get(n).copied();
                return self.lib.rows.iter().position(|r| matches!(r, Row::Season(s) if Some(*s) == season)).map_or(0, |r| r + 1);
            }
            View::Favourites => self.lib.part = Self::PARTS.get(n).map_or(Section::All, |p| p.0),
            View::Continue | View::History | View::Downloads => match n {
                0 => self.lib.view = View::Continue,
                1 => self.lib.view = View::History,
                _ => {
                    if let Some((show, _)) = self.lib.news().get(n - 2).copied() {
                        return self.open_show(show, 0);
                    }
                }
            },
            View::All | View::Group(_) if self.searching => self.lib.settings.section = Self::SEARCHED.get(n).map_or(Section::All, |p| p.0),
            View::All | View::Group(_) => {
                let group = n.checked_sub(1).and_then(|n| self.groups().get(n).copied());
                self.lib.view = group.map_or(View::All, |g| View::Group(self.lib.playlist.groups[g].name.clone()));
            }
        }
        self.update();
        0
    }

    /// The name of the open series.
    pub fn show_name(&self) -> Option<&str> {
        if let View::Show(n) = self.lib.view { Some(&self.lib.playlist.shows[n].name) } else { None }
    }

    /// Opens a series from this row, and returns the row of the episode to go on with.
    pub fn open_show(&mut self, show: usize, from: usize) -> usize {
        if !matches!(self.lib.view, View::Show(_)) {
            // The words searched for would leave out episodes.
            self.back = Some((self.lib.view.clone(), from, std::mem::take(&mut self.lib.search)));
        }
        self.lib.view = View::Show(show);
        self.update();
        let next = self.lib.next_up(show).0.map(Row::Item);
        self.lib.rows.iter().position(|r| Some(*r) == next).unwrap_or(0)
    }

    /// Back to where the series was opened from. Returns the row to choose, or None if none is open.
    pub fn leave_show(&mut self) -> Option<usize> {
        if !matches!(self.lib.view, View::Show(_)) {
            return None;
        }
        let (view, row, search) = self.back.take().unwrap_or_default();
        (self.lib.view, self.lib.search) = (view, search);
        self.update();
        Some(row.min(self.lib.rows.len().saturating_sub(1)))
    }

    // --- the list ---

    pub fn line(&mut self, row: usize) -> Option<Line> {
        let what = *self.lib.rows.get(row)?;
        let mut line = self.lib.line(row, || &self.opened, &self.new);
        let Row::Item(n) = what else { return Some(line) };
        if self.lib.playlist.item(n).is_live() {
            let time = now();
            if let Some(p) = self.guide.on_now(self.lib.playlist.item(n).guide_id, time) {
                (line.text, line.end, line.part) = (Some(p.title.into()), format!("until {}", when(p.stop, "%H:%M")), Some(p.part(time)));
            }
        } else if matches!(self.lib.view, View::Show(_)) {
            let known = self.info_of(what, false).0;
            if let Some(e) = known.as_ref().and_then(|i| i.episodes.get(&info::number(&self.lib.key_of(what))?)) {
                if !line.number.is_empty() && !e.name.is_empty() {
                    line.title = e.name.clone();
                }
                if line.end.is_empty() && e.length > 0 {
                    line.end = library::length(e.length);
                }
            }
        }
        Some(line)
    }

    /// Rows may say something new when this has changed.
    pub fn news(&mut self) -> u32 {
        if self.infos.as_mut().is_some_and(Infos::update) {
            self.news += 1;
        }
        self.news
    }

    // --- what titles are about ---

    /// What is known about a film or series, and whether an answer is on its way. The provider is
    /// only asked with `ask`: when the user stays on the title.
    fn info_of(&mut self, row: Row, ask: bool) -> (Option<Arc<Info>>, bool) {
        let row = match row {
            Row::Item(n) => self.lib.playlist.show_of(n).map_or(row, Row::Show),
            row => row,
        };
        self.news();
        let infos = self.infos.get_or_insert_with(|| Infos::new(|| ()));
        let key = self.lib.info_key(row);
        let known = infos.saved(&self.lib.account, &key, || self.lib.ask_of(row));
        if ask && self.lib.settings.descriptions && !infos.waits(&key) && let Some(what) = self.lib.ask_of(row) {
            infos.rest_on(&self.lib.account, what, self.playing.is_some(), None);
        }
        (known, infos.waits(&key))
    }

    /// The text about a programme, or None while it is read from the disk.
    fn text_of(&mut self, at: Option<guide::TextAt>) -> Option<String> {
        if at.is_none() {
            return Some(String::new());
        }
        self.texts.get_or_insert_with(|| guide::Reader::new(|| ())).get(&self.guide, at).map(|t| t.to_string())
    }

    /// What a channel shows at this time, or now. `start` is that of a programme in the guide.
    fn about_channel(&mut self, n: usize, start: Option<i64>, whole: bool) -> About {
        let (time, i) = (now(), self.lib.playlist.item(n));
        let (id, name) = (i.guide_id, i.title.to_string());
        let shown = start.and_then(|s| self.guide.starting(id, s)).or_else(|| self.guide.on_now(id, time));
        let Some(p) = shown else {
            let text = if self.guide.is_empty() { "" } else { "The TV guide lists nothing for this channel." };
            return About { title: name, facts: self.lib.playlist.groups[i.group].name.clone(), text: text.into(), ..Default::default() };
        };
        let on = p.start <= time && time < p.stop;
        let day = if when(p.start, "%F") == when(time, "%F") { String::new() } else { when(p.start, "%A ") };
        let state = if on { library::left((p.stop - time) * 1000) } else { library::length((p.stop - p.start) as u32) };
        let mut facts = vec![name, format!("{day}{} – {}", when(p.start, "%H:%M"), when(p.stop, "%H:%M")), state];
        let (title, stop, text, part) = (p.title.to_string(), p.stop, p.text, on.then(|| p.part(time)));
        let next: Vec<String> = self.guide.upcoming(id, stop).filter(|p| p.start >= stop).take(if whole { 12 } else { 1 }).map(|p| format!("{}  {}", when(p.start, "%H:%M"), p.title)).collect();
        if !whole && start.is_none() {
            facts.extend(next.first().map(|n| format!("then {n}")));
        }
        let read = self.text_of(text);
        let waiting = read.is_none();
        let mut text = read.unwrap_or_default();
        if whole && !next.is_empty() {
            text = format!("{text}\n\nNext\n{}", next.join("\n")).trim_start().into();
        }
        About { title, facts: facts.join("  ·  "), text, waiting, part }
    }

    /// What the title in a row is about. The provider is asked about it, so do this only when the
    /// user stays there. `whole` adds what a page of its own has room for.
    pub fn about(&mut self, r: usize, whole: bool) -> About {
        let Some(row) = self.lib.rows.get(r).copied() else { return About::default() };
        let row = self.lib.item_at(r).map_or(row, Row::Item);
        match row {
            Row::Item(n) if self.lib.playlist.item(n).is_live() => self.about_channel(n, None, whole),
            Row::Item(_) | Row::Show(_) => self.about_title(row, whole),
            Row::Past(_) => About { title: self.lib.title_of(row).into(), facts: "No longer in your playlist".into(), ..Default::default() },
            _ => About::default(),
        }
    }

    fn about_title(&mut self, row: Row, whole: bool) -> About {
        let (known, waiting) = self.info_of(row, true);
        let info = known.clone().unwrap_or_default();
        let lib = &self.lib;
        let (mut title, mut facts, mut plot, group) = match row {
            Row::Show(n) => {
                let show = &lib.playlist.shows[n];
                (show.name.clone(), vec![info.year.clone(), info.genre.clone(), show.size(), Some(lib.show_note(n, &self.opened)).filter(|n| *n != show.size()).unwrap_or_default()], info.plot.clone(), show.group)
            }
            Row::Item(n) => {
                let (i, key) = (lib.playlist.item(n), lib.key_of(row));
                let past = lib.history.get(&key);
                let episode = info::number(&key).and_then(|id| info.episodes.get(&id)).cloned().unwrap_or_default();
                let show = lib.playlist.show_of(n).map(|s| &lib.playlist.shows[s]);
                let long = past.map(|e| (e.length / 1000) as u32).filter(|s| *s > 0).unwrap_or(if show.is_some() { episode.length } else { info.length });
                let year = order::year(i.title).map_or(info.year.clone(), |y| y.to_string());
                let mut facts = vec![year, info.genre.clone(), if long > 0 { library::length(long) } else { String::new() }, data::quality(i.title)];
                let mut title = order::year(i.title).map_or(i.title, |y| data::without_year(i.title, y)).to_string();
                if let (Some(show), Some(p)) = (show, shows::place(i.title)) {
                    let own = if episode.name.is_empty() { shows::episode_name(i.title) } else { &episode.name };
                    let number = shows::place_text(p.season, p.number);
                    title = if own.is_empty() { number.clone() } else { own.into() };
                    facts.insert(0, if own.is_empty() { show.name.clone() } else { format!("{}, {number}", show.name) });
                }
                facts.push(past.map(library::watched_text).unwrap_or_default());
                (title, facts, if episode.plot.is_empty() { info.plot.clone() } else { episode.plot }, i.group)
            }
            _ => return About::default(),
        };
        facts.retain(|f| !f.is_empty());
        if title.is_empty() {
            title = lib.title_of(row).into();
        }
        if whole {
            if plot.is_empty() && !waiting {
                plot = if !lib.settings.descriptions { "Descriptions are turned off in the settings." } else if known.is_some() { "Your provider has no description of this title." } else { "Nothing is known about this title." }.into();
            }
            for (name, text) in [("Director", &info.director), ("With", &info.cast), ("Category", &lib.playlist.groups[group].name)] {
                if !text.is_empty() {
                    plot += &format!("\n\n{name}: {text}");
                }
            }
        }
        About { title, facts: facts.join("  ·  "), text: plot.trim_start().into(), waiting, part: None }
    }

    // --- the TV guide ---

    fn guide_id(&self, row: usize) -> Option<&str> {
        self.lib.item_at(row).map(|n| self.lib.playlist.item(n).guide_id)
    }

    /// The programmes of a channel in the TV guide between two times: title, start and stop.
    pub fn programmes(&self, row: usize, from: i64, to: i64) -> Vec<(String, i64, i64)> {
        let Some(id) = self.guide_id(row) else { return vec![] };
        self.guide.upcoming(id, from).take_while(|p| p.start < to).map(|p| (p.title.to_string(), p.start, p.stop)).collect()
    }

    /// What the programme is about that starts at this time.
    pub fn programme(&mut self, row: usize, start: i64) -> About {
        self.lib.item_at(row).filter(|n| self.lib.playlist.item(*n).is_live()).map_or(About::default(), |n| self.about_channel(n, Some(start), false))
    }

    /// What a channel shows now, by its key: while it plays.
    pub fn on_now(&mut self, key: &str) -> About {
        let Some(n) = self.lib.find(key) else { return About::default() };
        if self.guide.on_now(self.lib.playlist.item(n).guide_id, now()).is_none() {
            return About::default();
        }
        self.about_channel(n, None, false)
    }

    /// The rows that are headings, which can't be chosen.
    pub fn headings(&self) -> Vec<usize> {
        self.lib.rows.iter().enumerate().filter(|(_, r)| matches!(r, Row::Season(_))).map(|(n, _)| n).collect()
    }

    /// The row with this title, after the list has changed.
    pub fn row_of(&self, key: &str) -> Option<usize> {
        self.lib.rows.iter().position(|r| self.lib.key_of(*r) == key)
    }

    pub fn key_at(&self, row: usize) -> String {
        self.lib.rows.get(row).map_or(String::new(), |r| self.lib.key_of(*r))
    }

    /// These episodes have been before somebody's eyes, so they are no news any more.
    pub fn saw(&mut self, rows: std::ops::Range<usize>) {
        let View::Show(show) = self.lib.view else { return };
        let rows = &self.lib.rows[rows.start.min(self.lib.rows.len())..rows.end.min(self.lib.rows.len())];
        let items: Vec<usize> = rows.iter().filter_map(|r| if let Row::Item(n) = r { Some(*n) } else { None }).collect();
        self.lib.saw(show, &items);
    }

    /// What pressing OK on a row does.
    pub fn press(&mut self, row: usize) -> Option<Then> {
        match *self.lib.rows.get(row)? {
            Row::Season(_) => None,
            Row::Show(n) => Some(Then::Opened(self.open_show(n, row))),
            _ => Some(Then::Play(row, false)),
        }
    }

    pub fn play(&mut self, row: usize, begin: bool) -> Option<Play> {
        let Some(n) = self.lib.item_at(row) else {
            self.note = "That title is no longer in your playlist.".into();
            return None;
        };
        Some(self.play_item(n, row, begin))
    }

    /// `row` is where it is in the list, or beyond that if it is not there.
    fn play_item(&mut self, n: usize, row: usize, begin: bool) -> Play {
        self.stopped();
        let (i, key) = (self.lib.playlist.item(n), self.lib.key_of(Row::Item(n)));
        let live = i.is_live();
        let past = self.lib.history.get(&key).filter(|_| !live);
        let start = past.and_then(Watched::resume).filter(|_| !begin).unwrap_or(0);
        let next = self.lib.beside(n, true).map_or(String::new(), |n| self.lib.playlist.item(n).title.into());
        let show = self.lib.playlist.show_of(n).filter(|_| self.lib.settings.skip_intro);
        let p = Play { row, title: i.title.into(), live, start, length: past.map_or(0, |e| e.length), url: i.url.into(), next, earlier: self.lib.beside(n, false).is_some(), listen: show.is_some(), key };
        if live && self.channels[0] != p.key {
            self.channels = [p.key.clone(), std::mem::take(&mut self.channels[0])];
        }
        if let Some(show) = show {
            let series = self.lib.key_of(Row::Show(show));
            self.skip.listen(&self.lib.account, &p.key, series, || ());
        }
        self.playing = Some(p.key.clone());
        p
    }

    fn play_key(&mut self, n: Option<usize>) -> Option<Play> {
        let n = n?;
        let row = self.row_of(&self.lib.key_of(Row::Item(n))).unwrap_or(self.lib.rows.len());
        Some(self.play_item(n, row, false))
    }

    /// The episode after or before this one, also if the list shows something else.
    pub fn beside(&mut self, key: &str, forward: bool) -> Option<Play> {
        let n = self.lib.find(key).and_then(|n| self.lib.beside(n, forward));
        self.play_key(n)
    }

    /// The channel that played before this one.
    pub fn last_channel(&mut self) -> Option<Play> {
        let n = if self.channels[1].is_empty() { None } else { self.lib.find(&self.channels[1]) };
        self.play_key(n)
    }

    /// Nothing plays any more, or something else.
    fn stopped(&mut self) {
        self.playing = None;
        self.skip.listened(&self.lib.account, self.lib.settings.skip_intro);
    }

    /// Follows an episode or film while it plays, as `Skip::look`. Returns where a skip leads now,
    /// and whether the button is new enough to be over the picture by itself.
    pub fn heard(&mut self, position: i64, busy: bool, levels: Vec<(i64, f32)>, chapters: &[Chapter]) -> Option<(i64, bool)> {
        if !self.lib.settings.skip_intro {
            return None;
        }
        self.skip.look(position, busy, levels, chapters);
        self.skip.to().map(|to| (to, self.skip.is_new()))
    }

    /// Remembers the language of the sound or the subtitles that was chosen. Empty means none.
    pub fn prefer(&mut self, subtitles: bool, name: &str) {
        let s = &mut self.lib.settings;
        *(if subtitles { &mut s.subtitle } else { &mut s.audio }) = Some(name.into());
        s.save();
    }

    /// The channel before or after this one: in the list, or else in its category.
    pub fn step(&mut self, key: &str, forward: bool) -> Option<Play> {
        let live = |t: &Self, r: usize| t.lib.item_at(r).is_some_and(|n| t.lib.playlist.item(n).is_live());
        let at = self.row_of(key)?;
        let next = if forward { (at + 1..self.lib.rows.len()).find(|r| live(self, *r)) } else { (0..at).rev().find(|r| live(self, *r)) };
        self.play(next?, false)
    }

    /// Writes down where something is being watched.
    pub fn record(&mut self, key: &str, title: &str, live: bool, position: i64, length: i64) {
        let (position, length) = if live { (0, 0) } else { (position, length) };
        self.lib.record(Watched { key: key.into(), title: title.into(), live, position, length, last: now(), done: false });
    }

    /// After playing: the lists show what was watched. Returns the row of that title, or this one.
    pub fn played(&mut self, key: &str, row: usize) -> usize {
        self.stopped();
        self.update();
        self.row_of(key).unwrap_or(row.min(self.lib.rows.len().saturating_sub(1)))
    }

    // --- the menu ---

    /// What can be done with a title.
    pub fn menu_of_row(&mut self, r: usize) -> &[Offer] {
        self.offers = self.offers_of_row(r);
        &self.offers
    }

    /// The same while that title plays. Marking it or removing it from the history would not last,
    /// because the player goes on writing down where it is.
    pub fn menu_while_playing(&mut self, r: usize) -> &[Offer] {
        let mut offers = self.offers_of_row(r);
        offers.retain(|o| matches!(o.what, Deed::Open(_) | Deed::Favourite(_)));
        if self.lib.item_at(r).is_some_and(|n| !self.lib.playlist.item(n).is_live()) {
            offers.insert(0, Offer { name: "Play from the beginning".into(), what: Deed::Play { row: r, begin: true } });
        }
        self.offers = offers;
        &self.offers
    }

    /// The same for a category.
    pub fn menu_of_side(&mut self, n: usize) -> &[Offer] {
        self.offers = self.offers_of_side(n);
        &self.offers
    }

    pub fn menu(&self) -> &[Offer] {
        &self.offers
    }

    fn offers_of_row(&self, r: usize) -> Vec<Offer> {
        let lib = &self.lib;
        let Some(row) = lib.rows.get(r).copied().filter(|r| !matches!(r, Row::Season(_))) else { return vec![] };
        let mut all = vec![];
        let mut offer = |name: &str, what: Deed| all.push(Offer { name: name.into(), what });
        let item = lib.item_at(r);
        let entry = match row {
            Row::Show(_) => None,
            _ => lib.history.get(&lib.key_of(row)),
        };
        if let Row::Show(n) = row {
            offer("Show the episodes", Deed::Open(n));
        } else if item.is_some() {
            if let Some(at) = entry.and_then(Watched::resume) {
                offer(&format!("Continue from {}", data::clock(at)), Deed::Play { row: r, begin: false });
                offer("Play from the beginning", Deed::Play { row: r, begin: true });
            } else {
                offer("Play", Deed::Play { row: r, begin: true });
            }
        }
        let show = match row {
            Row::Show(n) => Some(n),
            _ => item.and_then(|n| lib.playlist.show_of(n)),
        };
        if let (Some(n), false) = (show, matches!(row, Row::Show(_)) || matches!(lib.view, View::Show(_))) {
            offer("Show all episodes", Deed::Open(n));
        }
        if let Some(pick) = lib.pick_at(r) {
            offer(if lib.is_favourite(pick) { "Remove from favourites" } else { "Add to favourites" }, Deed::Favourite(pick));
        }
        if lib.can_move_favourites() {
            let last = lib.rows.len() - 1;
            let places = [(r > 1, "Move to the top", 0), (r > 0, "Move up", r.saturating_sub(1)), (r < last, "Move down", r + 1)];
            let more: Vec<Offer> = places.iter().filter(|p| p.0).map(|p| Offer { name: p.1.into(), what: Deed::MoveFavourite { row: r, to: p.2 } }).collect();
            if !more.is_empty() {
                offer("Move in the list", Deed::More(more));
            }
        }
        if let Some(n) = item.filter(|n| !lib.playlist.item(*n).is_live()) {
            let seen = entry.is_some_and(Watched::seen);
            offer(if seen { "Mark as not watched" } else { "Mark as watched" }, Deed::Mark(vec![n], !seen));
        }
        if let Some(show) = show.map(|n| &lib.playlist.shows[n]) {
            let some = |fits: &dyn Fn(&shows::Episode) -> bool| show.episodes.iter().filter(|e| fits(e)).map(|e| e.item as usize).collect::<Vec<_>>();
            let mut more = vec![];
            let mut mark = |name: String, items, watched| more.push(Offer { name, what: Deed::Mark(items, watched) });
            if let Some(now) = item.and_then(|n| show.episodes.iter().find(|e| e.item as usize == n)) {
                let season = shows::season_name(now.season);
                mark("This and all before it: watched".into(), some(&|e| (e.season, e.number) <= (now.season, now.number)), true);
                mark(format!("{season}: watched"), some(&|e| e.season == now.season), true);
                mark(format!("{season}: not watched"), some(&|e| e.season == now.season), false);
            }
            mark("Whole series: watched".into(), some(&|_| true), true);
            mark("Whole series: not watched".into(), some(&|_| true), false);
            // In a menu of its own, because a slip here would change many titles at once.
            offer("Whole series and seasons", Deed::More(more));
        }
        if let Some(e) = entry.filter(|e| !e.marked()) {
            offer("Remove from history", Deed::Forget(e.key.clone()));
        }
        if self.timeline {
            let on = |v: &View| if *v == lib.view { "✓  " } else { "" };
            let mut more = vec![(View::All, "All channels".to_string()), (View::Favourites, "Favourite channels".into())];
            more.extend(self.groups().into_iter().map(|g| lib.playlist.groups[g].name.clone()).map(|n| (View::Group(n.clone()), n)));
            offer("Choose a category", Deed::More(more.into_iter().map(|(v, name)| Offer { name: format!("{}{name}", on(&v)), what: Deed::Guide(v) }).collect()));
            offer("Sort the categories", Deed::More(self.orders()));
            if let (View::Group(name), true) = (&lib.view, self.groups().len() > 2) {
                offer("Move this category", Deed::Carry(name.clone()));
            }
        } else if lib.sortable() {
            offer("Sort the list", Deed::More(self.sorts()));
        }
        all
    }

    fn sorts(&self) -> Vec<Offer> {
        let s = &self.lib.settings;
        let fits = |sort: &Sort| *sort != Sort::Added || self.lib.numbered;
        let sort = |sort: Sort| {
            let on = sort == s.sort;
            let name = if on { format!("✓  {}: {}", sort.name(), sort.directions()[s.descending as usize]) } else { sort.name().into() };
            Offer { name, what: Deed::Sort(sort) }
        };
        let only = |o: Only| Offer { name: format!("{}{}", if o == self.lib.only { "✓  " } else { "" }, if o == Only::Everything { "Show everything" } else { o.name() }), what: Deed::Only(o) };
        Sort::EVERY.into_iter().filter(fits).map(sort).chain(Only::EVERY.map(only)).collect()
    }

    fn offers_of_side(&self, n: usize) -> Vec<Offer> {
        let lib = &self.lib;
        if !matches!(lib.view, View::All | View::Group(_)) {
            return vec![];
        }
        if self.searching {
            return vec![Offer { name: "Sort the list".into(), what: Deed::More(self.sorts()) }];
        }
        let mut all = vec![];
        let shown = self.groups();
        let place = |g: usize| lib.groups.iter().position(|o| *o == g).unwrap_or(0);
        if let Some(at) = n.checked_sub(1).filter(|n| *n < shown.len()) {
            let from = place(shown[at]);
            if at > 0 {
                all.push(Offer { name: "Move to the top".into(), what: Deed::MoveCategory { from, to: place(shown[0]) } });
                all.push(Offer { name: "Move up".into(), what: Deed::MoveCategory { from, to: place(shown[at - 1]) } });
            }
            if at + 1 < shown.len() {
                all.push(Offer { name: "Move down".into(), what: Deed::MoveCategory { from, to: place(shown[at + 1]) } });
            }
            if shown.len() > 2 {
                all.push(Offer { name: "Move with the arrows".into(), what: Deed::Carry(lib.playlist.groups[shown[at]].name.clone()) });
            }
            all.push(Offer { name: "Hide this category".into(), what: Deed::Hide(lib.playlist.groups[shown[at]].name.clone(), true) });
        }
        let hidden = lib.groups.iter().filter(|g| lib.hidden[**g] && lib.playlist.groups[**g].count(lib.section()) > 0);
        let back: Vec<Offer> = hidden.map(|g| lib.playlist.groups[*g].name.clone()).map(|name| Offer { name: name.clone(), what: Deed::Hide(name, false) }).collect();
        if !back.is_empty() {
            all.push(Offer { name: format!("Show a hidden category ({})", back.len()), what: Deed::More(back) });
        }
        all.push(Offer { name: "Sort the categories".into(), what: Deed::More(self.orders()) });
        all.push(Offer { name: "Sort the list".into(), what: Deed::More(self.sorts()) });
        all
    }

    /// The orders for the categories. The user's own only once there is one.
    fn orders(&self) -> Vec<Offer> {
        let now = self.lib.order();
        let moved = self.lib.picks.0.get(&self.lib.account.id).is_some_and(|p| !p.order.is_empty());
        // Without anything moved the user's own order is the playlist's.
        let on = |o: Order| o == now || o == Order::Playlist && now == Order::Own && !moved;
        Order::EVERY.into_iter().filter(|o| *o != Order::Own || moved).map(|o| Offer { name: format!("{}{}", if on(o) { "✓  " } else { "" }, o.name()), what: Deed::Order(o) }).collect()
    }

    /// Moves an entry beside the list to the place of the one before or after it. Returns where it is then.
    pub fn carry(&mut self, n: usize, down: bool) -> usize {
        let shown = self.groups();
        let beside = if down { n + 1 } else { n.saturating_sub(1) };
        let (Some(a), Some(b)) = (n.checked_sub(1).and_then(|n| shown.get(n)), beside.checked_sub(1).and_then(|n| shown.get(n))) else { return n };
        let place = |g: &usize| self.lib.groups.iter().position(|o| o == g).unwrap_or(0);
        self.move_category(place(a), place(b));
        beside
    }

    fn move_category(&mut self, from: usize, to: usize) {
        let names: Vec<String> = self.lib.groups.iter().map(|g| self.lib.playlist.groups[*g].name.clone()).collect();
        self.lib.own_picks().move_category(&names.iter().map(String::as_str).collect::<Vec<_>>(), from, to);
        self.lib.save_picks();
        self.lib.arrange();
    }

    /// Does what the menu offers at this place. `row` is the one that is chosen in the list.
    pub fn choose(&mut self, offer: usize, row: usize) -> Then {
        let Some(offer) = self.offers.get(offer).cloned() else { return Then::Lists(row) };
        let key = self.key_at(row);
        let mut to = None;
        match offer.what {
            Deed::More(more) => {
                self.offers = more;
                return Then::Menu;
            }
            Deed::Open(show) => return Then::Opened(self.open_show(show, row)),
            Deed::Play { row, begin } => return Then::Play(row, begin),
            Deed::Favourite(pick) => {
                let (key, title) = (self.lib.key_of(pick), self.lib.title_of(pick).to_string());
                self.lib.toggle_favourite(&key, &title);
            }
            Deed::MoveFavourite { row, to: beside } => {
                let (key, beside_key) = (self.key_at(row), self.key_at(beside));
                self.lib.own_picks().move_favourite(&key, &beside_key);
                self.lib.save_picks();
                self.lib.arrange();
                to = Some(beside);
            }
            Deed::Mark(items, watched) => {
                self.lib.mark(&items, watched);
                if !watched {
                    self.skip.forget(&self.lib.account, &self.lib.history.entries);
                }
            }
            Deed::Forget(key) => {
                self.lib.forget(&key);
                self.skip.forget(&self.lib.account, &self.lib.history.entries);
            }
            Deed::Hide(name, hide) => {
                let hidden = &mut self.lib.own_picks().hidden;
                if hide {
                    hidden.insert(name.clone());
                } else {
                    hidden.remove(&name);
                }
                self.lib.save_picks();
                self.lib.arrange();
                if hide && self.lib.view == View::Group(name) {
                    self.lib.view = View::All;
                }
            }
            Deed::MoveCategory { from, to } => {
                self.move_category(from, to);
            }
            Deed::Carry(name) => {
                // The guide has no list of categories beside it.
                if self.timeline {
                    self.go(Place::Live);
                }
                let at = self.groups().iter().position(|g| self.lib.playlist.groups[*g].name == name);
                return at.map_or(Then::Lists(row), |n| Then::Carry(n + 1));
            }
            Deed::Order(order) => self.lib.order_categories(order),
            Deed::Sort(sort) => {
                let s = &mut self.lib.settings;
                // The same again turns it round.
                s.descending = if s.sort == sort { !s.descending } else { sort.usually_down() };
                s.sort = sort;
                s.save();
                to = Some(0);
            }
            Deed::Only(only) => (self.lib.only, to) = (only, Some(0)),
            Deed::Guide(view) => {
                self.lib.part = if view == View::Favourites { Section::Live } else { Section::All };
                (self.lib.view, to) = (view, Some(0));
            }
            Deed::Set(line, value) => {
                self.set(line, value);
                return Then::Settings;
            }
            Deed::Remove => {
                self.stopped();
                let id = self.lib.account.id.clone();
                self.lib.remove_account(&id);
                return Then::Begin;
            }
            Deed::Nothing => return Then::Settings,
        }
        self.update();
        let last = self.lib.rows.len().saturating_sub(1);
        Then::Lists(to.or_else(|| self.row_of(&key)).unwrap_or(row).min(last))
    }

    // --- settings, and what the bottom line says ---

    pub fn settings(&self) -> Vec<Setting> {
        let line = |w: What| {
            let name = match w {
                What::Heading(name) => return Setting { name, value: None },
                What::Colours => "Colours",
                What::Size => "Size of everything",
                What::Covers => "Movies and series as",
                What::Images => "Covers and logos",
                What::Details => "What a title is about, above the list",
                What::Next => "Play the next episode by itself",
                What::Intro => "Offer to skip intros",
                What::Buffer => "Fetched ahead for channels",
                What::Refresh => "Refresh playlist and TV guide",
                What::Descriptions => "Ask your provider for descriptions",
                What::Updates => "Look for new versions of the app",
            };
            let (values, now) = self.values(w);
            Setting { name, value: Some(now.and_then(|n| values.get(n).cloned()).unwrap_or("Your own".into())) }
        };
        SETTINGS.map(line).into()
    }

    /// What a setting can be, and which of that it is.
    fn values(&self, w: What) -> (Vec<String>, Option<usize>) {
        let s = &self.lib.settings;
        let either = |names: [&str; 2], on: bool| (names.map(String::from).into(), Some(on as usize));
        let on = |on: bool| either(["Off", "On"], on);
        match w {
            What::Heading(_) => (vec![], None),
            What::Colours => (THEMES.iter().map(|t| t.0.to_string()).collect(), THEMES.iter().position(|t| (t.1, t.2) == (s.background, s.accent))),
            What::Size => (SIZES.iter().map(|(n, name)| format!("{name}, {n} %")).collect(), SIZES.iter().position(|(n, _)| *n == s.size)),
            What::Covers => either(["Covers", "List"], s.film_list),
            What::Images => on(s.images),
            What::Details => on(!s.compact),
            What::Next => on(s.next_episode),
            What::Intro => on(s.skip_intro),
            What::Buffer => (LIVE_BUFFERS.iter().map(|b| format!("{b} s")).collect(), LIVE_BUFFERS.iter().position(|b| *b == s.live_buffer)),
            What::Refresh => (REFRESH_HOURS.iter().map(|h| refresh_name(*h)).collect(), REFRESH_HOURS.iter().position(|h| *h == s.refresh_hours)),
            What::Descriptions => on(s.descriptions),
            What::Updates => on(s.update_check),
        }
    }

    fn set(&mut self, line: usize, n: usize) {
        let s = &mut self.lib.settings;
        let on = n == 1;
        match SETTINGS.get(line) {
            Some(What::Colours) if n < THEMES.len() => (s.background, s.accent) = (THEMES[n].1, THEMES[n].2),
            Some(What::Size) if n < SIZES.len() => s.size = SIZES[n].0,
            Some(What::Covers) => s.film_list = on,
            Some(What::Images) => s.images = on,
            Some(What::Details) => s.compact = !on,
            Some(What::Next) => s.next_episode = on,
            Some(What::Intro) => s.skip_intro = on,
            Some(What::Buffer) if n < LIVE_BUFFERS.len() => s.live_buffer = LIVE_BUFFERS[n],
            Some(What::Refresh) if n < REFRESH_HOURS.len() => s.refresh_hours = REFRESH_HOURS[n],
            Some(What::Descriptions) => s.descriptions = on,
            Some(What::Updates) => s.update_check = on,
            _ => return,
        }
        s.save();
    }

    /// Pressing a setting: turns it over, or shows a menu if it can be more than two things.
    pub fn change(&mut self, line: usize) -> Then {
        let Some(w) = SETTINGS.get(line) else { return Then::Settings };
        let (values, now) = self.values(*w);
        if values.len() <= 2 {
            self.set(line, 1 - now.unwrap_or(0));
            return Then::Settings;
        }
        self.offers = values.into_iter().enumerate().map(|(n, v)| Offer { name: if now == Some(n) { format!("✓  {v}") } else { v }, what: Deed::Set(line, n) }).collect();
        Then::Menu
    }

    /// Asks whether the playlist in use shall go.
    pub fn removal(&mut self) -> &[Offer] {
        self.offers = vec![Offer { name: "Keep it".into(), what: Deed::Nothing }, Offer { name: "Remove it, favourites and history".into(), what: Deed::Remove }];
        &self.offers
    }

    /// How large everything is drawn, 1 being what Android suggests.
    pub fn size(&self) -> f32 {
        self.lib.settings.size.clamp(50, 150) as f32 / 100.0
    }

    pub fn colours(&self) -> Colours {
        Colours::new(self.lib.settings.background, self.lib.settings.accent)
    }

    /// Whether this address of a cover or logo may be asked: never one that carries the login elsewhere.
    pub fn may_load(&self, image: &str) -> bool {
        self.lib.settings.images && data::is_web_link(image) && !self.lib.account.leaks(image)
    }

    pub fn tell(&mut self, note: String) {
        self.note = note;
    }

    /// The bottom line: what the list has, news about what was done, and the state of the playlist.
    pub fn status(&mut self) -> [String; 3] {
        if std::mem::take(&mut self.lib.not_saved) {
            self.note = NOT_SAVED.into();
        }
        let n = self.lib.count();
        let one = match (&self.lib.view, self.lib.section()) {
            (View::Show(_), _) => "episode",
            (View::All | View::Group(_), Section::Live) => "channel",
            (View::All | View::Group(_), Section::Movies) => "movie",
            (View::All | View::Group(_), Section::Series) => "series",
            _ => "title",
        };
        let s = if n == 1 || one == "series" { "" } else { "s" };
        let updated = std::fs::metadata(self.lib.account.playlist_file()).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|t| t.as_secs() as i64);
        let updated = updated.map(|t| format!("Playlist updated {}", when(t, if now() - t < 86_400 { "%H:%M" } else { "%d %b %H:%M" })));
        let end = self.lib.account.expires.map(|e| subscription(e, now()).0);
        let state = [updated, end].into_iter().flatten().collect::<Vec<_>>().join("   ");
        [format!("{} {one}{s}", count(n)), self.note.clone(), state]
    }

    /// When the subscription ends, as the provider tells.
    pub fn expires(&mut self, end: i64) {
        self.lib.account.expires = Some(end);
        let own = self.lib.account.id.clone();
        self.lib.settings.accounts.iter_mut().filter(|a| a.id == own).for_each(|a| a.expires = Some(end));
        self.lib.settings.save();
    }
}
