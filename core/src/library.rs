//! A playlist with what the user has done with it: the lists on screen, favourites, the watch history,
//! series and their new episodes. Every app shows this and passes on what was chosen.
use crate::accounts::Account;
use crate::data::{self, Playlist, Section};
use crate::finder::About;
use crate::info::{self, Ask, What};
use crate::names::{self, Names, Own, Wanted};
use crate::order::{self, Only, Sort};
use crate::shows::{self, Progress};
use crate::store::{AllPicks, Downloads, Favourite, History, Known, Picks, Settings, Watched};
use crate::{now, when};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;

#[derive(Clone, PartialEq, Debug, Default)]
pub enum View {
    #[default]
    All,
    Group(String),
    Favourites,
    Continue,
    History,
    Downloads,
    /// The episodes of a series, by its number.
    Show(usize),
}

/// What a line of the list stands for, with its number in the playlist or in the history.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Row {
    Item(usize),
    Show(usize),
    Past(usize),
    /// The heading above the episodes of a season.
    Season(u16),
    /// A downloaded file.
    File(usize),
}

/// What a row of the list says.
#[derive(Default, Clone, PartialEq, Debug)]
pub struct Line {
    /// At the left. Channels can be counted, episodes have a number of their own.
    pub number: String,
    /// None where there is no room for one, and empty if the title has none.
    pub logo: Option<String>,
    pub title: String,
    /// Beside the title, such as the programme that is on.
    pub sub: String,
    /// At the right.
    pub end: String,
    pub text: Option<Arc<str>>,
    /// How far it has been watched.
    pub part: Option<f32>,
    pub star: Option<bool>,
    pub playing: bool,
    pub new: bool,
}

/// Which part of what the user has decided about a series to undo.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Undo {
    Name,
    Join,
}

#[derive(Default)]
pub struct Library {
    pub settings: Settings,
    /// The playlist in use.
    pub account: Account,
    pub playlist: Playlist,
    /// What the provider's lists tell about series without a name.
    pub names: Names,
    pub history: History,
    pub downloads: Downloads,
    pub picks: AllPicks,
    /// The favourites that are in the playlist.
    pub favourites: Vec<Row>,
    /// Categories in the user's order, and by category whether it is hidden.
    pub groups: Vec<usize>,
    pub hidden: Vec<bool>,
    /// Series in this playlist with new episodes that nobody has seen in the list yet.
    pub news: Vec<usize>,
    /// The addresses have the provider's numbers, which tell what was added last.
    pub numbered: bool,
    pub view: View,
    pub search: String,
    pub only: Only,
    /// Which favourites are shown.
    pub part: Section,
    pub rows: Vec<Row>,
    /// In the history views, the playlist item behind each row, if it is still there.
    pub found: Vec<Option<usize>>,
    /// Something could not be saved. The app takes this and tells the user.
    pub not_saved: bool,
}

impl Library {
    /// With everything that is saved, apart from the playlist.
    pub fn open() -> Self {
        Self { settings: Settings::load(), history: History::load(), downloads: Downloads::load(), picks: AllPicks::load(), part: Section::All, ..Default::default() }
    }

    pub fn save_history(&mut self) {
        self.not_saved |= !self.history.save();
    }

    pub fn save_history_after_delete(&mut self) {
        self.not_saved |= !self.history.save_after_delete();
    }

    pub fn save_picks(&mut self) {
        self.not_saved |= !self.picks.save();
    }

    /// Takes a newer playlist into use, or sorts the episodes of this one into series again. An open
    /// series stays open. If it is gone, the view is `All`.
    pub fn take(&mut self, list: Option<Playlist>) {
        let show = if let View::Show(n) = self.view { Some(self.key_of(Row::Show(n))) } else { None };
        let regrouped = list.is_none();
        self.remember_episodes();
        match list {
            Some(list) => self.playlist = list,
            None => self.playlist.collect(),
        }
        self.sort_into_series();
        if !regrouped {
            self.follow_moved();
        }
        self.follow_renamed_shows();
        self.find_new_episodes(regrouped);
        self.arrange();
        if let Some(key) = show {
            // The series may have another number now, or be gone.
            self.view = self.find_show(&key).map_or(View::All, View::Show);
        }
        if let View::Group(name) = &self.view
            && !self.playlist.groups.iter().any(|g| g.name == *name && g.count(self.section()) > 0)
        {
            // The provider has renamed or removed the category. An empty list would look like a fault.
            self.view = View::All;
        }
    }

    /// Writes down where something is being watched.
    pub fn record(&mut self, entry: Watched) {
        self.history.record(entry);
        self.save_history();
    }

    /// Marks playlist items as watched, or forgets that they were.
    pub fn mark(&mut self, items: &[usize], watched: bool) {
        let titles: Vec<(String, String)> = items.iter().map(|n| (self.key_of(Row::Item(*n)), self.title_of(Row::Item(*n)).to_string())).collect();
        if watched {
            self.history.mark(&titles, now());
            self.save_history();
        } else {
            self.history.unmark(&titles);
            self.save_history_after_delete();
        }
    }

    pub fn forget(&mut self, key: &str) {
        self.history.entries.retain(|e| e.key != key);
        self.save_history_after_delete();
    }

    pub fn toggle_favourite(&mut self, key: &str, title: &str) {
        self.own_picks().toggle(key, title);
        self.save_picks();
        self.arrange();
    }

    /// Names a series. Returns whether that changes anything: the playlist has to be sorted
    /// again then, with `take(None)`.
    pub fn name_series(&mut self, key: &str, name: &str) -> bool {
        let Some(n) = self.find_show(key) else { return false };
        let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
        if name == self.playlist.shows[n].name {
            return false;
        }
        let same = name == self.playlist.shows[n].base;
        self.own_of(n).name = if same { String::new() } else { name };
        self.tidy_own();
        true
    }

    /// Joins two series, and returns the name of both. `take(None)` puts it into effect.
    pub fn join_series(&mut self, key: &str, with: &str) -> Option<String> {
        let (mut n, mut to) = (self.find_show(key)?, self.find_show(with)?);
        // The one with a name gives it to both.
        let bare = |n: usize| self.playlist.shows[n].name.starts_with(shows::NAMELESS);
        if bare(to) && !bare(n) {
            (n, to) = (to, n);
        }
        if n == to {
            return None;
        }
        let target = self.key_of(Row::Show(to));
        let name = self.playlist.shows[to].name.clone();
        let (favourite, other) = (self.is_favourite(Row::Show(n)), self.is_favourite(Row::Show(to)));
        if self.playlist.shows[to].nameless() {
            self.own_of(to);
        }
        let own = self.own_of(n);
        (own.join, own.favourite, own.lent) = (target, favourite, favourite && !other);
        self.tidy_own();
        Some(name)
    }

    pub fn undo_naming(&mut self, key: &str, what: Undo) -> bool {
        let own = &mut self.own_picks().own;
        let Some(o) = own.iter_mut().find(|o| o.show == key) else { return false };
        match what {
            Undo::Name => o.name.clear(),
            Undo::Join => {
                let (was, join) = (o.clone(), std::mem::take(&mut o.join));
                (o.favourite, o.lent) = (false, false);
                let picks = self.own_picks();
                // Each takes along the marks of its own new episodes.
                if let Some(known) = picks.series.get(&join).cloned() {
                    picks.series.entry(key.into()).or_insert(known);
                }
                if was.lent {
                    picks.favourites.retain(|f| f.key != join);
                }
                if was.favourite && !picks.has(key) {
                    picks.favourites.push(Favourite { key: key.into(), title: if was.name.is_empty() { was.base } else { was.name } });
                }
            }
        }
        self.tidy_own();
        true
    }

    /// What says nothing any more goes, except as the other half of a pair.
    fn tidy_own(&mut self) {
        let own = &mut self.own_picks().own;
        let pairs: HashSet<String> = own.iter().map(|o| o.join.clone()).collect();
        own.retain(|o| !o.name.is_empty() || !o.join.is_empty() || !o.episodes.is_empty() && pairs.contains(&o.show));
        self.save_picks();
    }

    /// How many titles a section has, without the hidden categories.
    pub fn titles(&self, section: Section) -> usize {
        self.playlist.groups.iter().zip(&self.hidden).filter(|(_, hidden)| !**hidden).map(|(g, _)| g.count(section)).sum()
    }

    /// The chosen section, or all if this playlist has nothing in it.
    pub fn section(&self) -> Section {
        let chosen = self.settings.section;
        if self.playlist.groups.iter().any(|g| g.count(chosen) > 0) { chosen } else { Section::All }
    }

    pub fn own_picks(&mut self) -> &mut Picks {
        self.picks.0.entry(self.account.id.clone()).or_default()
    }

    pub fn is_favourite(&self, row: Row) -> bool {
        self.picks.0.get(&self.account.id).is_some_and(|p| !p.favourites.is_empty() && p.has(&self.key_of(row)))
    }

    /// What identifies the title of a row, also after the playlist has changed.
    pub fn key_of(&self, row: Row) -> String {
        match row {
            Row::Item(n) => data::key(&self.account.id, self.playlist.item(n).url),
            Row::Show(n) => {
                let show = &self.playlist.shows[n];
                data::show_key(&self.account.id, &self.playlist.groups[show.group].name, &show.base)
            }
            Row::Past(n) => self.history.entries[n].key.clone(),
            Row::Season(_) => String::new(),
            Row::File(n) => self.downloads.files[n].key.clone(),
        }
    }

    pub fn title_of(&self, row: Row) -> &str {
        match row {
            Row::Item(n) => self.playlist.item(n).title,
            Row::Show(n) => &self.playlist.shows[n].name,
            Row::Past(n) => &self.history.entries[n].title,
            Row::Season(_) => "",
            Row::File(n) => self.downloads.files[n].path.file_stem().and_then(|n| n.to_str()).unwrap_or("?"),
        }
    }

    /// Where to go on in a series: the episode watched last, or the next one if that is finished.
    /// Also how many of its episodes have been started.
    pub fn next_up(&self, show: usize) -> (Option<usize>, usize) {
        let show = &self.playlist.shows[show];
        let watched: HashMap<&str, &Watched> = self.own_history().map(|(_, e)| (e.key.as_str(), e)).collect();
        if watched.is_empty() {
            return (show.episodes.first().map(|e| e.item as usize), 0);
        }
        let mut seen: Vec<(&Watched, usize)> = vec![];
        for e in &show.episodes {
            let key = data::key(&self.account.id, self.playlist.item(e.item as usize).url);
            seen.extend(watched.get(key.as_str()).map(|w| (*w, e.item as usize)));
        }
        let last = seen.iter().max_by_key(|(w, _)| w.last).map(|(_, item)| *item);
        let next = shows::go_on(show, last, |n| seen.iter().any(|(w, item)| *item == n && w.seen()));
        (next, seen.len())
    }

    /// Whether a row passes the chosen filter.
    pub fn passes(&self, row: Row, watched: &std::collections::HashSet<&str>, seen: &HashMap<String, bool>) -> bool {
        let each = |n: usize| {
            let i = self.playlist.item(n);
            match self.only {
                Only::Everything => true,
                Only::New => watched.is_empty() || !watched.contains(data::key(&self.account.id, i.url).as_str()),
                Only::Uhd => data::weight(i.title) >= 75 || data::weight(&self.playlist.groups[i.group].name) >= 75,
            }
        };
        match row {
            Row::Item(n) => each(n),
            // A series is new until one of its episodes has been started, and again when more come after the last.
            Row::Show(n) if self.only == Only::New => {
                self.playlist.shows[n].episodes.iter().all(|e| each(e.item as usize)) || self.progress(n, seen).caught_up()
            }
            Row::Show(n) => self.playlist.shows[n].episodes.iter().any(|e| each(e.item as usize)),
            Row::Past(_) | Row::File(_) | Row::Season(_) => true,
        }
    }

    pub fn sort_rows(&mut self) {
        let down = self.settings.descending;
        let mut rows = std::mem::take(&mut self.rows);
        let list = &self.playlist;
        // A series goes by its newest or last watched episode.
        let best = |row: &Row, value: &dyn Fn(usize) -> Option<u64>| match row {
            Row::Item(n) => value(*n),
            Row::Show(s) => list.shows[*s].episodes.iter().filter_map(|e| value(e.item as usize)).max(),
            Row::Past(_) | Row::File(_) | Row::Season(_) => None,
        };
        match self.settings.sort {
            Sort::Playlist if down => rows.reverse(),
            Sort::Playlist => {}
            Sort::Name => order::sort(&mut rows, down, |row| match row {
                Row::Item(n) => Some(list.place_by_name(*n)),
                Row::Show(s) if list.shows[*s].name != list.shows[*s].base => Some(list.place_of_name(&list.shows[*s].name)),
                Row::Show(s) => list.shows[*s].episodes.first().map(|e| list.place_by_name(e.item as usize)),
                Row::Past(_) | Row::File(_) | Row::Season(_) => None,
            }),
            Sort::Added => order::sort(&mut rows, down, |row| best(row, &|n| order::number(list.item(n).url))),
            Sort::Year => order::sort(&mut rows, down, |row| match row {
                Row::Show(s) => order::year(&list.shows[*s].name),
                row => order::year(self.title_of(*row)),
            }),
            Sort::Watched => {
                let last: HashMap<&str, i64> = self.own_history().filter(|(_, e)| !e.marked()).map(|(_, e)| (e.key.as_str(), e.last)).collect();
                if !last.is_empty() {
                    order::sort(&mut rows, down, |row| best(row, &|n| last.get(data::key(&self.account.id, list.item(n).url).as_str()).map(|t| *t as u64)));
                }
            }
        }
        self.rows = rows;
    }

    /// The playlist item with this key.
    pub fn find(&self, key: &str) -> Option<usize> {
        self.playlist.items().position(|i| data::key(&self.account.id, i.url) == key)
    }

    /// History entries of the playlist in use.
    pub fn own_history(&self) -> impl Iterator<Item = (usize, &Watched)> {
        let id = &self.account.id;
        self.history.entries.iter().enumerate().filter(move |(_, e)| e.key.split('/').next() == Some(id))
    }

    pub fn in_history(&self) -> bool {
        matches!(self.view, View::Continue | View::History)
    }

    /// The playlist item behind a row. A history entry may no longer be in the playlist.
    pub fn item_at(&self, row: usize) -> Option<usize> {
        match *self.rows.get(row)? {
            Row::Item(n) => Some(n),
            Row::Show(_) | Row::Season(_) => None,
            Row::Past(_) | Row::File(_) => *self.found.get(row)?,
        }
    }

    /// What becomes a favourite with this row: the title itself, or the series.
    pub fn pick_at(&self, row: usize) -> Option<Row> {
        self.show_at(row).map(Row::Show).or(self.item_at(row).map(Row::Item))
    }

    /// The history entry of a row.
    pub fn entry_at(&self, row: usize) -> Option<&Watched> {
        if let Row::Past(n) = self.rows.get(row)? { self.history.entries.get(*n) } else { None }
    }

    /// How many titles the list has.
    pub fn count(&self) -> usize {
        self.rows.iter().filter(|r| !matches!(r, Row::Season(_))).count()
    }

    pub fn show_at(&self, row: usize) -> Option<usize> {
        if let Row::Show(n) = self.rows.get(row)? { Some(*n) } else { None }
    }

    /// The history goes by time and a series by episode. Everything else can be sorted.
    pub fn sortable(&self) -> bool {
        matches!(self.view, View::All | View::Group(_) | View::Favourites)
    }

    /// Keeps history and favourites with titles that the provider has given another number.
    pub fn follow_moved(&mut self) {
        let account = &self.account.id;
        let history = self.own_history().map(|(_, e)| (e.key.as_str(), e.title.as_str()));
        let new = data::moved(&self.playlist, account, history);
        let taken: std::collections::HashSet<String> = self.history.entries.iter().map(|e| e.key.clone()).collect();
        let mut changed = false;
        for e in &mut self.history.entries {
            if let Some(key) = new.get(&e.key).filter(|k| !taken.contains(*k)) {
                (e.key, changed) = (key.clone(), true);
            }
        }
        if changed {
            self.save_history();
        }
        let Some(picks) = self.picks.0.get_mut(&self.account.id) else { return };
        let new = data::moved(&self.playlist, &self.account.id, picks.favourites.iter().filter(|f| !f.key.contains("/show/")).map(|f| (f.key.as_str(), f.title.as_str())));
        if !new.is_empty() {
            for f in &mut picks.favourites {
                if let Some(key) = new.get(&f.key) {
                    f.key = key.clone();
                }
            }
            self.save_picks();
        }
    }

    pub fn episode_ids(&self, show: usize) -> impl Iterator<Item = String> {
        self.playlist.shows[show].episodes.iter().map(|e| shows::id(e, self.playlist.item(e.item as usize).title))
    }

    /// Call it before a newer playlist takes the place of this one: remembers the episodes of every
    /// series that has been started, and forgets series that are no longer in the history.
    pub fn remember_episodes(&mut self) {
        let opened = self.opened_keys();
        let mut started = BTreeSet::new();
        for (n, show) in self.playlist.shows.iter().enumerate() {
            if !opened.is_empty() && show.episodes.iter().any(|e| opened.contains_key(&self.key_of(Row::Item(e.item as usize)))) {
                started.insert(n);
            }
        }
        let mut changed = false;
        if self.picks.0.get(&self.account.id).is_some_and(|p| !p.series.is_empty()) {
            let gone: Vec<String> = (0..self.playlist.shows.len()).filter(|n| !started.contains(n)).map(|n| self.key_of(Row::Show(n))).collect();
            let series = &mut self.own_picks().series;
            for key in gone {
                changed |= series.remove(&key).is_some();
            }
        }
        if !started.is_empty() && self.own_picks().series.is_empty() {
            self.own_picks().rules = shows::RULES;
        }
        for n in started {
            let (key, ids) = (self.key_of(Row::Show(n)), self.episode_ids(n).collect::<Vec<_>>());
            let known = self.own_picks().series.entry(key).or_default();
            let before = known.episodes.len();
            known.episodes.extend(ids);
            changed |= known.episodes.len() != before;
        }
        if changed {
            self.save_picks();
        }
    }

    /// Call it after the playlist has changed: finds the series that go on.
    /// `regrouped` tells that only the sorting into series has changed, so that nothing is new.
    pub fn find_new_episodes(&mut self, regrouped: bool) {
        self.news.clear();
        if self.picks.0.get(&self.account.id).is_none_or(|p| p.series.is_empty()) {
            return;
        }
        // After an update of the app, a show may have got episodes that were there all the time.
        let regrouped = regrouped || !self.playlist.shows.is_empty() && self.own_picks().rules != shows::RULES;
        let mut changed = regrouped;
        if regrouped {
            self.own_picks().rules = shows::RULES;
        }
        for n in 0..self.playlist.shows.len() {
            let key = self.key_of(Row::Show(n));
            if !self.own_picks().series.contains_key(&key) {
                continue;
            }
            let ids: Vec<String> = self.episode_ids(n).collect();
            let Some(known) = self.own_picks().series.get_mut(&key) else { continue };
            if regrouped {
                // What was joined with this series may have been taken out again.
                known.unseen.retain(|id| ids.contains(id));
                known.new.retain(|id| ids.contains(id));
                known.episodes.extend(ids);
            } else {
                changed |= known.meet(ids.into_iter());
            }
            if !known.unseen.is_empty() {
                self.news.push(n);
            }
        }
        if changed {
            self.save_picks();
        }
    }

    /// Favourite and started shows that were saved under another key: by an earlier version, or before
    /// shows were joined.
    pub fn follow_renamed_shows(&mut self) {
        let Some(picks) = self.picks.0.get(&self.account.id) else { return };
        let mut left: BTreeSet<&str> = picks.favourites.iter().map(|f| f.key.as_str()).filter(|k| k.contains("/show/")).chain(picks.series.keys().map(String::as_str)).collect();
        if left.is_empty() {
            return;
        }
        for n in 0..self.playlist.shows.len() {
            left.remove(self.key_of(Row::Show(n)).as_str());
        }
        if left.is_empty() {
            return;
        }
        let mut new: HashMap<String, String> = HashMap::new();
        for (n, show) in self.playlist.shows.iter().enumerate() {
            let group = &self.playlist.groups[show.group].name;
            let own = show.also.iter().chain([&show.base]).map(String::as_str);
            let names: BTreeSet<&str> = show.episodes.iter().flat_map(|e| { let t = self.playlist.item(e.item as usize).title; [shows::name(t), t] }).chain(own).collect();
            for name in names {
                for old in data::old_show_keys(&self.account.id, group, name).into_iter().chain([data::show_key(&self.account.id, group, name)]) {
                    if left.contains(old.as_str()) {
                        new.insert(old, self.key_of(Row::Show(n)));
                    }
                }
            }
        }
        if !new.is_empty() {
            let mut had = BTreeSet::new();
            let picks = self.own_picks();
            for f in picks.favourites.iter_mut() {
                if let Some(key) = new.get(&f.key) {
                    f.key = key.clone();
                }
            }
            picks.favourites.retain(|f| had.insert(f.key.clone()));
            for (old, key) in new {
                if let Some(known) = picks.series.remove(&old) {
                    picks.series.entry(key).or_default().add(known);
                }
            }
            self.save_picks();
        }
    }

    pub fn known(&self, show: usize) -> Option<&Known> {
        self.picks.0.get(&self.account.id).filter(|p| !p.series.is_empty())?.series.get(&self.key_of(Row::Show(show)))
    }

    /// Episodes of the open series that came with a refresh and have not been played.
    pub fn new_items(&self) -> Vec<usize> {
        let View::Show(show) = self.view else { return vec![] };
        let Some(known) = self.known(show).filter(|k| !k.new.is_empty()) else { return vec![] };
        let new = |n: usize, e: &shows::Episode| known.new.contains(&shows::id(e, self.playlist.item(n).title)) && self.history.get(&self.key_of(Row::Item(n))).is_none();
        self.playlist.shows[show].episodes.iter().filter(|e| new(e.item as usize, e)).map(|e| e.item as usize).collect()
    }

    /// Seasons with an episode that nobody has seen in the list yet.
    pub fn seasons_with_news(&self, show: usize) -> Vec<u16> {
        let Some(known) = self.known(show).filter(|k| !k.unseen.is_empty()) else { return vec![] };
        self.playlist.shows[show].episodes.iter().filter(|e| known.unseen.contains(&shows::id(e, self.playlist.item(e.item as usize).title))).map(|e| e.season).collect()
    }

    /// Keys of everything in this playlist that has been opened, and whether it was watched to its
    /// end at some time. Collect them once for a whole list.
    pub fn opened_keys(&self) -> HashMap<String, bool> {
        self.own_history().filter(|(_, e)| !e.live).map(|(_, e)| (e.key.clone(), e.ever_seen())).collect()
    }

    /// These episodes of a series have been before somebody's eyes, so they are no news any more.
    pub fn saw(&mut self, show: usize, items: &[usize]) {
        let ids: Vec<String> = self.playlist.shows[show].episodes.iter().filter(|e| items.contains(&(e.item as usize))).map(|e| shows::id(e, self.playlist.item(e.item as usize).title)).collect();
        let key = self.key_of(Row::Show(show));
        let Some(known) = self.picks.0.get_mut(&self.account.id).and_then(|p| p.series.get_mut(&key)) else { return };
        let before = known.unseen.len();
        known.unseen.retain(|id| !ids.contains(id));
        let left = known.unseen.len();
        if left == 0 {
            self.news.retain(|n| *n != show);
        }
        if left != before {
            self.save_picks();
        }
    }

    /// How far each season of a series has been watched.
    pub fn progress_by_season(&self, show: usize) -> Vec<(u16, Progress)> {
        let opened = self.opened_keys();
        shows::progress_by_season(&self.playlist.shows[show], |n| opened.get(&self.key_of(Row::Item(n))).copied(), |_| false)
    }

    pub fn progress(&self, show: usize, opened: &HashMap<String, bool>) -> Progress {
        if opened.is_empty() {
            return Progress::default();
        }
        let known = self.known(show).filter(|k| !k.new.is_empty());
        let new = |e: &shows::Episode| known.is_some_and(|k| k.new.contains(&shows::id(e, self.playlist.item(e.item as usize).title)));
        shows::progress(&self.playlist.shows[show], |n| opened.get(&self.key_of(Row::Item(n))).copied(), new)
    }

    /// What the lists say about a series: how far it has been watched, or else its size.
    pub fn show_note(&self, show: usize, opened: &HashMap<String, bool>) -> String {
        self.progress(show, opened).text().unwrap_or_else(|| self.playlist.shows[show].size())
    }

    /// The series with new episodes that nobody has seen in the list yet. First those that had been
    /// watched to the last episode.
    pub fn news(&self) -> Vec<(usize, Progress)> {
        if self.news.is_empty() {
            return vec![];
        }
        let opened = self.opened_keys();
        let mut all: Vec<_> = self.news.iter().map(|n| (*n, self.progress(*n, &opened))).filter(|(_, p)| p.new > 0).collect();
        all.sort_by_key(|(_, p)| !p.caught_up());
        all
    }

    /// Call it after the playlist was sorted into series by its titles.
    pub fn sort_into_series(&mut self) {
        let mut own = self.picks.0.get_mut(&self.account.id).map(|p| std::mem::take(&mut p.own)).unwrap_or_default();
        let changed = names::apply(&mut self.playlist, &self.account.id, &self.names, &mut own);
        if !own.is_empty() {
            self.own_picks().own = own;
        }
        if changed {
            self.save_picks();
        }
    }

    /// The episode after or before a title, whatever the list shows.
    pub fn beside(&self, item: usize, forward: bool) -> Option<usize> {
        let show = &self.playlist.shows[self.playlist.show_of(item)?];
        if forward {
            return show.after(item);
        }
        let at = show.episodes.iter().position(|e| e.item as usize == item)?;
        let place = |n: usize| (show.episodes[n].season, show.episodes[n].number);
        // The first copy of the episode before it.
        let before = (0..at).rev().find(|n| place(*n) != place(at))?;
        show.episodes.iter().position(|e| (e.season, e.number) == place(before)).map(|n| show.episodes[n].item as usize)
    }

    /// What to ask about a title. An episode is asked about as its series.
    pub fn ask_of(&self, row: Row) -> Option<Ask> {
        let list = &self.playlist;
        let own = self.account.status_link().is_some();
        let (what, about) = match row {
            Row::Item(n) if list.item(n).is_live() => return None,
            Row::Item(n) => (What::Film(info::number(&self.key_of(row)).unwrap_or(0)), About::of(list, n)),
            Row::Show(n) => {
                let last = list.shows[n].episodes.last().and_then(|e| info::number(&self.key_of(Row::Item(e.item as usize))));
                (What::Series(list.shows[n].name.clone(), last.unwrap_or(0)), About::show(&list.shows[n].name))
            }
            Row::Past(_) | Row::File(_) | Row::Season(_) => return None,
        };
        let known = !matches!(what, What::Film(0) | What::Series(_, 0));
        let about = about.filter(|_| self.settings.find_covers);
        ((own && known) || about.is_some()).then(|| Ask { key: self.info_key(row), what, about })
    }

    /// Under this key the answer is kept. A series that got another name is asked about again, by that.
    pub fn info_key(&self, row: Row) -> String {
        let key = self.key_of(row);
        match row {
            Row::Show(n) if self.playlist.shows[n].name != self.playlist.shows[n].base => format!("{key}/{}", self.playlist.shows[n].name),
            _ => key,
        }
    }

    /// Series without a name that the provider's lists may tell, and the names known in each category.
    /// None if there is nothing to look for.
    pub fn nameless(&self) -> Option<(Vec<Wanted>, HashMap<String, HashSet<String>>)> {
        self.account.status_link()?;
        let list = &self.playlist;
        let group = |s: &shows::Show| list.groups[s.group].name.clone();
        let ids = |s: &shows::Show| s.episodes.iter().filter_map(|e| info::number(&data::key(&self.account.id, list.item(e.item as usize).url))).collect::<Vec<_>>();
        let unknown = list.shows.iter().filter(|s| s.nameless() && s.name == s.base).map(|s| (group(s), ids(s)));
        let wanted: Vec<Wanted> = unknown.filter(|(_, ids)| ids.iter().any(|i| !self.names.missing.contains(i))).collect();
        if wanted.is_empty() {
            return None;
        }
        let mut known: HashMap<String, HashSet<String>> = HashMap::new();
        for s in &list.shows {
            known.entry(group(s)).or_default().extend(s.also.iter().chain([&s.base, &s.name]).map(|n| shows::same(n)));
        }
        Some((wanted, known))
    }

    /// Removes a playlist with everything that is saved about it. Another one has to be opened if it
    /// was in use. False if there is none with this id.
    pub fn remove_account(&mut self, id: &str) -> bool {
        let Some(n) = self.settings.accounts.iter().position(|a| a.id == id) else { return false };
        self.settings.accounts.remove(n).delete_files();
        self.history.entries.retain(|e| e.key.split('/').next() != Some(id));
        self.save_history_after_delete();
        self.picks.0.remove(id);
        self.save_picks();
        self.settings.save_after_delete();
        true
    }

    /// The series with this key, or the one that it was joined with.
    pub fn find_show(&self, key: &str) -> Option<usize> {
        let shows = &self.playlist.shows;
        let was = |n: &usize| shows[*n].also.iter().any(|b| data::show_key(&self.account.id, &self.playlist.groups[shows[*n].group].name, b) == key);
        (0..shows.len()).find(|n| self.key_of(Row::Show(*n)) == key).or_else(|| (0..shows.len()).find(was))
    }

    /// The user's own entry about a series, made if there is none.
    pub fn own_of(&mut self, n: usize) -> &mut Own {
        let (key, show) = (self.key_of(Row::Show(n)), &self.playlist.shows[n]);
        let mut new = Own { show: key.clone(), base: show.base.clone(), ..Default::default() };
        if show.nameless() {
            new.episodes = show.episodes.iter().map(|e| self.key_of(Row::Item(e.item as usize))).collect();
        }
        let own = &mut self.own_picks().own;
        let at = own.iter().position(|o| o.show == key).unwrap_or_else(|| {
            own.push(new);
            own.len() - 1
        });
        &mut own[at]
    }

    /// The series of the same category, those with a similar name first.
    pub fn partners(&self, n: usize, search: &str) -> Vec<usize> {
        let words = data::words(&shows::unmarked(search));
        let shows = &self.playlist.shows;
        let plain = |n: usize| shows::unmarked(&shows[n].name);
        let own: Vec<String> = shows::plain(&plain(n)).split(' ').filter(|w| w.chars().count() > 2).map(str::to_string).collect();
        let mut all: Vec<(usize, String, usize)> = (0..shows.len()).filter(|o| *o != n && shows[*o].group == shows[n].group).map(|o| (plain(o), o)).filter(|(name, _)| data::has_words(name, &words)).map(|(name, o)| {
            let alike = own.iter().filter(|w| name.contains(w.as_str())).count();
            (usize::MAX - alike, name, o)
        }).collect();
        all.sort();
        all.into_iter().map(|(_, _, o)| o).collect()
    }

    /// Which part of the playlist a row belongs to.
    pub fn section_of(&self, row: Row) -> Section {
        match row {
            Row::Item(n) => self.playlist.item(n).section,
            Row::Show(_) => Section::Series,
            Row::Past(_) | Row::File(_) | Row::Season(_) => Section::All,
        }
    }

    /// What a row says. `opened` are the `opened_keys`, and `new` the `new_items`.
    pub fn line<'a>(&self, r: usize, opened: impl FnOnce() -> &'a HashMap<String, bool>, new: &[usize]) -> Line {
        let row = self.rows[r];
        let text = |s: &str| Some(s).filter(|s| !s.is_empty()).map(Arc::from);
        let logo = || Some(self.found.get(r).copied().flatten().map_or("", |n| self.playlist.item(n).logo).into());
        let part = |e: &Watched| e.resume().map(|at| at as f32 / e.length.max(1) as f32).filter(|_| e.length > 0);
        let end = |e: &Watched| if e.resume().is_some() && e.length > 0 { left(e.length - e.position) } else { watched_text(e) };
        match row {
            Row::Item(n) => {
                let i = self.playlist.item(n);
                let group = text(&self.playlist.groups[i.group].name);
                let mut line = Line { logo: Some(i.logo.into()), title: i.title.into(), star: Some(self.is_favourite(row)), text: group, ..Default::default() };
                if i.is_live() {
                    return line;
                }
                match self.history.get(&self.key_of(row)) {
                    Some(e) => (line.part, line.end) = (part(e), end(e)),
                    None => line.new = new.contains(&n),
                }
                if let View::Show(show) = self.view {
                    let number = self.playlist.shows[show].episodes.iter().find(|e| e.item as usize == n).map_or(0, |e| e.number);
                    (line.logo, line.text) = (None, None);
                    if number > 0 && number != shows::WHOLE {
                        let name = shows::episode_name(i.title);
                        (line.number, line.title) = (number.to_string(), if name.is_empty() { format!("Episode {number}") } else { name.into() });
                    }
                    // Copies of one episode look alike otherwise.
                    line.sub = data::quality(i.title);
                }
                line
            }
            Row::Show(n) => {
                let show = &self.playlist.shows[n];
                let group = text(&self.playlist.groups[show.group].name);
                Line { logo: Some(self.playlist.show_logo(n).into()), title: show.name.clone(), end: self.show_note(n, opened()), text: group, star: Some(self.is_favourite(row)), ..Default::default() }
            }
            Row::Season(s) => Line { title: shows::season_name(s), ..Default::default() },
            Row::Past(n) => {
                let e = &self.history.entries[n];
                let last = format!("Last watched {}", when(e.last, "%a %d %b %Y, %H:%M"));
                Line { logo: logo(), title: e.title.clone(), end: end(e), text: text(&last), part: part(e), ..Default::default() }
            }
            Row::File(n) => {
                let f = &self.downloads.files[n];
                let place = f.path.parent().map_or(String::new(), |p| p.display().to_string());
                Line { logo: logo(), title: self.title_of(row).into(), end: if f.done { String::new() } else { "Not complete".into() }, text: text(&place), ..Default::default() }
            }
        }
    }

    pub fn can_move_favourites(&self) -> bool {
        self.view == View::Favourites && self.settings.sort == Sort::Playlist && !self.settings.descending && self.only == Only::Everything && self.search.trim().is_empty()
    }

    /// Makes the list for the chosen view, section, search, order and filter.
    pub fn update_rows(&mut self) {
        let words = data::words(&self.search);
        let history = |unfinished: bool| {
            let keep = |e: &Watched| !e.marked() && (!unfinished || e.resume().is_some()) && data::has_words(&e.title.to_lowercase(), &words);
            self.own_history().filter(|(_, e)| keep(e)).map(|(n, _)| Row::Past(n)).collect()
        };
        // Episodes are shown as their series.
        let mut shown = vec![false; self.playlist.shows.len()];
        let mut sorted = |found: Vec<usize>| -> Vec<Row> {
            let row = |n| match self.playlist.show_of(n) {
                Some(s) => (!std::mem::replace(&mut shown[s], true)).then_some(Row::Show(s)),
                None => Some(Row::Item(n)),
            };
            found.into_iter().filter_map(row).collect()
        };
        self.rows = match &self.view {
            View::All => sorted(data::filter(&self.playlist, self.section(), |g| !self.hidden[g], &self.search)),
            View::Group(name) => match self.playlist.groups.iter().position(|g| g.name == *name) {
                Some(g) => sorted(data::filter(&self.playlist, self.section(), |n| n == g, &self.search)),
                None => vec![],
            },
            View::Favourites => self.favourites.iter().copied().filter(|r| self.part.has(self.section_of(*r)) && data::has_words(&self.title_of(*r).to_lowercase(), &words)).collect(),
            View::Show(s) => {
                let show = &self.playlist.shows[*s];
                let fits = |e: &&shows::Episode| words.is_empty() || data::has_words(&self.playlist.item(e.item as usize).title.to_lowercase(), &words);
                let several = show.seasons().len() > 1;
                let found: Vec<&shows::Episode> = show.episodes.iter().filter(fits).collect();
                let part = |p: &[&shows::Episode]| several.then_some(Row::Season(p[0].season)).into_iter().chain(p.iter().map(|e| Row::Item(e.item as usize))).collect::<Vec<_>>();
                found.chunk_by(|a, b| a.season == b.season).flat_map(part).collect()
            }
            View::Continue => history(true),
            View::History => history(false),
            // The latest first, and only what is still there.
            View::Downloads => self.downloads.files.iter().enumerate().rev().filter(|(n, f)| f.path.exists() && data::has_words(&self.title_of(Row::File(*n)).to_lowercase(), &words)).map(|(n, _)| Row::File(n)).collect(),
        };
        if self.sortable() {
            if self.only != Only::Everything {
                let watched = self.own_history().map(|(_, e)| e.key.as_str()).collect();
                let seen = self.opened_keys();
                self.rows = self.rows.iter().copied().filter(|r| self.passes(*r, &watched, &seen)).collect();
            }
            self.sort_rows();
        }
        self.found.clear();
        if self.in_history() || self.view == View::Downloads {
            // One pass over the playlist, instead of a search per row.
            let keys: HashMap<&str, usize> = self.rows.iter().enumerate().filter_map(|(row, r)| match r {
                Row::Past(n) => Some((self.history.entries[*n].key.as_str(), row)),
                Row::File(n) => Some((self.downloads.files[*n].key.as_str(), row)),
                _ => None,
            }).collect();
            let mut found = vec![None; self.rows.len()];
            for (n, i) in self.playlist.items().enumerate() {
                if let Some(row) = keys.get(data::key(&self.account.id, i.url).as_str()) {
                    found[*row] = Some(n);
                }
            }
            self.found = found;
        }
    }

    /// The order that the categories are in.
    pub fn order(&self) -> order::Order {
        self.picks.0.get(&self.account.id).map(|p| p.sorted).unwrap_or_default()
    }

    pub fn order_categories(&mut self, order: order::Order) {
        self.own_picks().sorted = order;
        self.save_picks();
        self.arrange();
    }

    /// Brings favourites and categories in line with the playlist. Call it when either has changed.
    pub fn arrange(&mut self) {
        let none = Picks::default();
        let picks = self.picks.0.get(&self.account.id).unwrap_or(&none);
        let all = &self.playlist.groups;
        self.groups = match picks.sorted {
            order::Order::Own => picks.arrange(all.iter().map(|g| g.name.as_str())),
            _ => (0..all.len()).collect(),
        };
        match picks.sorted {
            order::Order::Own | order::Order::Playlist => {}
            order::Order::Name => self.groups.sort_by_cached_key(|g| order::Order::key(&all[*g].search)),
            order::Order::Reversed => self.groups.sort_by_cached_key(|g| std::cmp::Reverse(order::Order::key(&all[*g].search))),
            order::Order::Most => self.groups.sort_by_key(|g| std::cmp::Reverse(all[*g].count(Section::All))),
        }
        self.hidden = self.playlist.groups.iter().map(|g| picks.hidden.contains(&g.name)).collect();
        let mut left: HashMap<&str, usize> = picks.favourites.iter().enumerate().map(|(n, f)| (f.key.as_str(), n)).collect();
        let mut found = vec![];
        if !left.is_empty() {
            for (n, i) in self.playlist.items().enumerate() {
                if let Some(place) = left.remove(data::key(&self.account.id, i.url).as_str()) {
                    found.push((place, Row::Item(n)));
                }
            }
            if left.keys().any(|k| k.contains("/show/")) {
                for n in 0..self.playlist.shows.len() {
                    if let Some(place) = left.remove(self.key_of(Row::Show(n)).as_str()) {
                        found.push((place, Row::Show(n)));
                    }
                }
            }
        }
        self.numbered = self.playlist.items().take(200).any(|i| order::number(i.url).is_some());
        found.sort_by_key(|f| f.0);
        self.favourites = found.into_iter().map(|(_, n)| n).collect();
    }
}

/// How far something has been watched, in words.
pub fn watched_text(e: &Watched) -> String {
    match e {
        e if e.live => "Live".into(),
        e if e.finished() || (e.done && e.resume().is_none()) => "Watched".into(),
        e if e.done => format!("Watched, now at {}", data::clock(e.position)),
        e if e.length > 0 => format!("{} of {}", data::clock(e.position), data::clock(e.length)),
        e => data::clock(e.position),
    }
}

/// "54 min left"
pub fn left(ms: i64) -> String {
    let minutes = (ms + 59_999) / 60_000;
    if minutes >= 60 { format!("{} h {} min left", minutes / 60, minutes % 60) } else { format!("{minutes} min left") }
}

/// "1 h 45 min"
pub fn length(seconds: u32) -> String {
    let minutes = (seconds + 30) / 60;
    if minutes >= 60 && minutes.is_multiple_of(60) {
        format!("{} h", minutes / 60)
    } else if minutes >= 60 { format!("{} h {} min", minutes / 60, minutes % 60) } else { format!("{} min", minutes.max(1)) }
}

/// "18,402"
pub fn count(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}
