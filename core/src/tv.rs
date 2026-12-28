//! The app for a TV, apart from drawing and playing: its places, lists, menus and settings, as a
//! remote control walks through them. What it knows and decides comes from `library`.
use crate::accounts::Account;
use crate::data::{self, Playlist, Section};
use crate::library::{Library, Line, Row, View, count};
use crate::names::Names;
use crate::order::{Only, Sort};
use crate::store::{self, LIVE_BUFFERS, REFRESH_HOURS, Watched, refresh_name};
use crate::themes::{Colours, THEMES};
use crate::{now, shows, subscription, when};
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// What the rail at the left goes to, in its order.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Place {
    Live,
    Movies,
    Series,
    Favourites,
    Continue,
}

impl Place {
    pub const EVERY: [Place; 5] = [Place::Live, Place::Movies, Place::Series, Place::Favourites, Place::Continue];

    fn section(self) -> Option<Section> {
        [Some(Section::Live), Some(Section::Movies), Some(Section::Series), None, None][self as usize]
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
}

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
    Sort(Sort),
    Only(Only),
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
}

const NOT_SAVED: &str = "Your watch history or favourites could not be saved. Is the storage full? The earlier copy is kept.";
/// After a refresh that failed, the next one waits this long.
const RETRY: Duration = Duration::from_secs(1800);

#[derive(Default)]
pub struct Tv {
    pub lib: Library,
    /// Where a series was opened from: the list, and the row in it.
    back: Option<(View, usize)>,
    opened: HashMap<String, bool>,
    new: Vec<usize>,
    offers: Vec<Offer>,
    tried: Option<Instant>,
    note: String,
}

impl Tv {
    /// With everything that is saved, apart from the playlist. Returns the playlist's account.
    pub fn open(&mut self) -> Option<Account> {
        *self = Tv { lib: Library::open(), ..Default::default() };
        let s = &self.lib.settings;
        let account = s.accounts.iter().find(|a| a.id == s.active).or(s.accounts.first()).cloned()?;
        self.lib.names = Names::load(&account);
        self.lib.account = account.clone();
        Some(account)
    }

    /// A playlist that is entered again keeps its id, and with that its history and favourites.
    pub fn known_as(&self, mut new: Account) -> Account {
        if let Some(old) = self.lib.settings.accounts.iter().find(|a| a.same_as(&new)) {
            (new.id, new.name) = (old.id.clone(), old.name.clone());
        }
        new
    }

    /// Uses this playlist from now on. The others stay, with what was watched in them.
    pub fn use_account(&mut self, account: Account, list: Playlist) {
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

    fn update(&mut self) {
        self.lib.update_rows();
        self.opened = self.lib.opened_keys();
        self.new = self.lib.new_items();
    }

    // --- places ---

    pub fn has(&self, place: Place) -> bool {
        place.section().is_none_or(|s| self.lib.playlist.groups.iter().any(|g| g.count(s) > 0))
    }

    pub fn place(&self) -> Place {
        let view = match (&self.lib.view, &self.back) {
            (View::Show(_), Some((view, _))) => view,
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
        self.back = None;
        self.lib.only = Only::Everything;
        self.lib.view = match place {
            Place::Favourites => View::Favourites,
            Place::Continue => View::Continue,
            _ => View::All,
        };
        if let Some(section) = place.section().filter(|s| *s != self.lib.settings.section) {
            self.lib.settings.section = section;
            self.lib.settings.save();
        }
        self.update();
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
            self.back = Some((self.lib.view.clone(), from));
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
        let (view, row) = self.back.take().unwrap_or((View::All, 0));
        self.lib.view = view;
        self.update();
        Some(row.min(self.lib.rows.len().saturating_sub(1)))
    }

    // --- the list ---

    pub fn line(&self, row: usize) -> Option<Line> {
        (row < self.lib.rows.len()).then(|| self.lib.line(row, || &self.opened, &self.new))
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
        let (i, key) = (self.lib.playlist.item(n), self.lib.key_of(Row::Item(n)));
        let past = self.lib.history.get(&key).filter(|_| !i.is_live());
        let start = past.and_then(Watched::resume).filter(|_| !begin).unwrap_or(0);
        Some(Play { row, title: i.title.into(), live: i.is_live(), start, length: past.map_or(0, |e| e.length), url: i.url.into(), key })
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
        if lib.sortable() {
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
            all.push(Offer { name: "Hide this category".into(), what: Deed::Hide(lib.playlist.groups[shown[at]].name.clone(), true) });
        }
        let hidden = lib.groups.iter().filter(|g| lib.hidden[**g] && lib.playlist.groups[**g].count(lib.section()) > 0);
        let back: Vec<Offer> = hidden.map(|g| lib.playlist.groups[*g].name.clone()).map(|name| Offer { name: name.clone(), what: Deed::Hide(name, false) }).collect();
        if !back.is_empty() {
            all.push(Offer { name: format!("Show a hidden category ({})", back.len()), what: Deed::More(back) });
        }
        all.push(Offer { name: "Sort the list".into(), what: Deed::More(self.sorts()) });
        all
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
            Deed::Mark(items, watched) => self.lib.mark(&items, watched),
            Deed::Forget(key) => self.lib.forget(&key),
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
                let names: Vec<String> = self.lib.groups.iter().map(|g| self.lib.playlist.groups[*g].name.clone()).collect();
                self.lib.own_picks().move_category(&names.iter().map(String::as_str).collect::<Vec<_>>(), from, to);
                self.lib.save_picks();
                self.lib.arrange();
            }
            Deed::Sort(sort) => {
                let s = &mut self.lib.settings;
                // The same again turns it round.
                s.descending = if s.sort == sort { !s.descending } else { sort.usually_down() };
                s.sort = sort;
                s.save();
                to = Some(0);
            }
            Deed::Only(only) => (self.lib.only, to) = (only, Some(0)),
        }
        self.update();
        let last = self.lib.rows.len().saturating_sub(1);
        Then::Lists(to.or_else(|| self.row_of(&key)).unwrap_or(row).min(last))
    }

    // --- settings, and what the bottom line says ---

    pub fn settings(&self) -> Vec<(&'static str, String)> {
        let s = &self.lib.settings;
        let on = |on: bool| if on { "On" } else { "Off" }.to_string();
        let theme = THEMES.iter().find(|t| (t.1, t.2) == (s.background, s.accent)).map_or("Your own", |t| t.0);
        vec![
            ("Colours", theme.into()),
            ("Movies and series as", if s.film_list { "List" } else { "Covers" }.into()),
            ("Covers and logos", on(s.images)),
            ("Refresh the playlist", refresh_name(s.refresh_hours)),
            ("Fetched ahead for channels", format!("{} s", s.live_buffer)),
        ]
    }

    /// Changes a setting to its next value.
    pub fn change(&mut self, n: usize) {
        fn after<T: Copy + PartialEq>(all: &[T], now: T) -> T {
            all[all.iter().position(|a| *a == now).map_or(0, |n| (n + 1) % all.len())]
        }
        let s = &mut self.lib.settings;
        match n {
            0 => {
                let themes = THEMES.map(|t| (t.1, t.2));
                (s.background, s.accent) = after(&themes, (s.background, s.accent));
            }
            1 => s.film_list = !s.film_list,
            2 => s.images = !s.images,
            3 => s.refresh_hours = after(&REFRESH_HOURS, s.refresh_hours),
            4 => s.live_buffer = after(LIVE_BUFFERS, s.live_buffer),
            _ => return,
        }
        s.save();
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
