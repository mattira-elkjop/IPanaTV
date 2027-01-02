//! A playlist with what the user has done with it: the lists on screen, favourites, the watch history,
//! series and their new episodes. Every app shows this and passes on what was chosen.
use crate::laps::lap;
use crate::accounts::Account;
use crate::data::{self, Playlist, Section};
use crate::events::{self, Met};
use crate::finder::About;
use crate::info::{self, Ask, What};
use crate::names::{self, Names, Own, Wanted};
use crate::order::{self, Only, Sort};
use crate::shows::{self, Progress};
use crate::guide::{Found, Guide, Tuned};
use crate::past::{self, Kept};
use crate::rewind::{self, Mode, Rewind, Want};
use crate::recorder::{self, How, Order, Recorder, Recording};
use crate::schedule::{Plan, Schedule, State};
use crate::store::{AllPicks, Downloads, Favourite, Folder, Follow, Gone, History, Known, Picks, Reminder, Settings, Watched, is_in, put_in};
use crate::{now, secret, when};
use std::path::PathBuf;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

#[derive(serde::Serialize, serde::Deserialize, Clone, PartialEq, Debug, Default)]
pub enum View {
    #[default]
    All,
    Group(String),
    /// One of the user's own categories.
    Own(String),
    /// Those of the open part.
    Favourites,
    /// What was watched last, and where it goes on.
    Continue,
    /// Films and episodes that the user wants to watch next.
    Next,
    Downloads,
    Recordings,
    /// The episodes of a series, by its number.
    Show(usize),
}

/// What a line of the list stands for, with its number in the playlist or in the history.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Row {
    Item(usize),
    Show(usize),
    Past(usize),
    /// The heading above the episodes of a season.
    Season(u16),
    /// A downloaded file.
    File(usize),
    /// A recording, by its number in `recordings`.
    Rec(usize),
    /// What is planned to be recorded, by its number in `plans`.
    Plan(usize),
    /// A programme that was searched for, by its number in `aired`. Otherwise it is as its channel.
    Aired(usize),
    /// The heading above a part of what was found.
    Heading(&'static str),
}

impl Row {
    /// A line that only tells what follows, and can't be chosen.
    pub fn is_heading(self) -> bool {
        matches!(self, Row::Season(_) | Row::Heading(_))
    }
}

/// What a row of the list says.
#[derive(Default, Clone, PartialEq, Debug)]
pub struct Line {
    /// At the left. Channels can be counted, episodes have a number of their own.
    pub number: String,
    /// The provider keeps what this channel shows.
    pub keeps: bool,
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
    /// Watched to the end, for a series all of it.
    pub done: bool,
    /// On the cover of a series that has been started: what is left of it or new.
    pub badge: String,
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
    /// Channels that are there because of their names, apart from those that are favourites themselves.
    pub followed: Vec<usize>,
    /// What is to be watched next, as far as it is in the playlist.
    pub waiting: Vec<Row>,
    /// Categories in the user's order, and by category and part whether it is hidden.
    pub groups: Vec<usize>,
    pub hidden: Vec<[bool; 4]>,
    /// Series in this playlist with new episodes that nobody has seen in the list yet.
    pub news: Vec<usize>,
    /// The addresses have the provider's numbers, which tell what was added last.
    pub numbered: bool,
    pub view: View,
    pub search: String,
    pub only: Only,
    /// Which favourites are shown.
    pub part: Section,
    /// What of it is shown under Continue. `All` is without the channels.
    pub begun: Section,
    /// Under Continue, for each series: where to go on, and how far that episode was watched.
    pub going: HashMap<usize, (usize, Option<Watched>)>,
    pub rows: Vec<Row>,
    /// The programmes among the rows.
    pub aired: Vec<Found>,
    pub recorder: Recorder,
    /// Where paused television goes on this device. The app sets it.
    pub pause_place: PathBuf,
    /// The recordings among the rows, as they were when the list was made.
    pub recordings: Vec<Recording>,
    pub schedule: Schedule,
    /// What is planned, among the rows. What is being recorded is a recording already.
    pub plans: Vec<Plan>,
    /// In the history views, the playlist item behind each row, if it is still there.
    pub found: Vec<Option<usize>>,
    /// Something could not be saved. The app takes this and tells the user.
    pub not_saved: bool,
    /// What was deleted from the history since other devices were told. Only noted while `sharing`.
    pub gone: Gone,
    pub sharing: bool,
    /// Which channels the provider keeps.
    pub kept: Kept,
    /// The PIN was entered. It is forgotten when the app closes.
    pub unlocked: bool,
    /// By category and part whether it needs the PIN.
    pub locked: Vec<[bool; 4]>,
    /// By playlist and part: the category that was open last, and the key of the title chosen there.
    pub places: BTreeMap<String, (View, String)>,
    /// The code of the country that the device is set to, as far as the app knows it.
    pub country: String,
    /// The names of new events that are followed, until `take_events`.
    pub new_events: Vec<String>,
    /// The playlist whose place was taken up again.
    pub placed: String,
    /// Nothing is written into the history. Never on by itself, so that nothing is lost by mistake.
    pub private: bool,
}

/// The lock beside the name of a category.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Lock {
    /// It has none.
    #[default]
    None,
    /// It waits for the PIN.
    Closed,
    /// It has one, and the PIN was entered.
    Open,
}

/// A programme of the past, ready to be played.
#[derive(Clone, PartialEq, Debug)]
pub struct Replay {
    /// Its key in the watch history.
    pub key: String,
    pub title: String,
    pub url: String,
    /// The channel's number in the playlist.
    pub item: usize,
    /// How far into the programme the address begins, and the programme's length, in milliseconds.
    pub from: i64,
    pub length: i64,
}

impl Library {
    /// With everything that is saved, apart from the playlist.
    pub fn open() -> Self {
        Self { settings: Settings::load(), history: History::load(), downloads: Downloads::load(), picks: AllPicks::load(), gone: Gone::load(), places: crate::store::load_places(), part: Section::All, begun: Section::All, recorder: Recorder::the(), schedule: Schedule::the(), ..Default::default() }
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
        lap("remembering");
        let named = if regrouped { vec![] } else { self.named() };
        if let Some(new) = &list {
            self.follow_renamed_groups(new);
        }
        lap("categories");
        match list {
            Some(list) => {
                crate::net::call_itself_in(&self.account, &list);
                (self.playlist, self.kept) = (list, Kept::load(&self.account));
            }
            None => self.playlist.collect(),
        }
        self.sort_into_series();
        lap("series");
        if !regrouped {
            self.follow_moved(&named);
            lap("moved titles");
            self.meet_groups();
        }
        self.follow_renamed_shows();
        lap("renamed series");
        self.find_new_episodes(regrouped);
        lap("new episodes");
        self.settle_folders();
        lap("own categories");
        self.arrange();
        lap("favourites");
        if !regrouped {
            self.meet_events();
        }
        lap("events");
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

    /// What was watched while it was still being recorded gets the length that it came to have.
    fn settle_recordings(&mut self) {
        let mut changed = false;
        for e in self.history.entries.iter_mut().filter(|e| recorder::is_key(&e.key)) {
            if let Some(r) = self.recorder.get(&e.key).filter(|r| r.how != How::Running && r.length > 0 && (e.length - r.length).abs() > 2_000) {
                (e.length, e.position) = (r.length, e.position.min(r.length));
                changed = true;
            }
        }
        if changed {
            self.not_saved |= !self.history.save();
        }
    }

    /// Writes down where something is being watched.
    pub fn record(&mut self, mut entry: Watched) {
        if self.private {
            return;
        }
        // One that is still being recorded has no end yet, so nobody can have reached it.
        if recorder::is_key(&entry.key) && self.recorder.is_running(&entry.key) {
            entry.length = entry.length.max(self.recorder.length(&entry.key)) * 2;
        }
        // The provider's own name finds the title again under another number, a tidy one would not.
        if entry.live && self.settings.tidy_names {
            let known = self.history.get(&entry.key).map(|e| e.title.clone());
            entry.title = known.or_else(|| self.find(&entry.key).map(|n| self.playlist.item(n).title.to_string())).unwrap_or(entry.title);
        }
        self.history.record(entry);
        self.save_history();
        // Only what was watched to its end just now, and not at some time before.
        if self.history.entries.first().is_some_and(Watched::finished) {
            let key = self.history.entries[0].key.clone();
            self.watched_next(&key);
        }
    }

    /// Marks playlist items as watched, or forgets that they were.
    pub fn mark(&mut self, items: &[usize], watched: bool) {
        let titles: Vec<(String, String)> = items.iter().map(|n| (self.key_of(Row::Item(*n)), self.title_of(Row::Item(*n)).to_string())).collect();
        if watched {
            self.history.mark(&titles, now());
            self.save_history();
            titles.iter().for_each(|t| self.watched_next(&t.0));
        } else {
            let keys: HashSet<&str> = titles.iter().map(|t| t.0.as_str()).collect();
            self.delete_history(|e| keys.contains(e.key.as_str()));
        }
    }

    pub fn forget(&mut self, key: &str) {
        self.delete_history(|e| e.key == key);
    }

    /// Deletes from the watch history because the user wants it. Other devices will be told.
    pub fn delete_history(&mut self, which: impl Fn(&Watched) -> bool) {
        let (sharing, time) = (self.sharing, now());
        let gone = &mut self.gone.0;
        self.history.entries.retain(|e| {
            let stays = !which(e);
            if !stays && sharing {
                gone.insert(e.key.clone(), time);
            }
            stays
        });
        if sharing {
            self.gone.save();
        }
        self.save_history_after_delete();
    }

    /// Changes what the app calls itself at the provider of the playlist in use.
    pub fn call_itself(&mut self, agent: &str) {
        let agent: String = agent.trim().chars().filter(|c| *c == ' ' || c.is_ascii_graphic()).collect();
        self.account.agent = agent.clone();
        let id = self.account.id.clone();
        self.settings.accounts.iter_mut().filter(|a| a.id == id).for_each(|a| a.agent = agent.clone());
        self.settings.save();
        crate::net::call_itself_in(&self.account, &self.playlist);
    }

    // --- channels ---

    /// The name of a title on screen.
    pub fn name_of(&self, item: usize) -> String {
        let i = self.playlist.item(item);
        if self.settings.tidy_names && i.is_live() { data::tidy_name(i.title) } else { i.title.to_string() }
    }

    fn of_mine<T>(&self, look: impl FnOnce(&Picks) -> Option<T>) -> Option<T> {
        self.picks.0.get(&self.account.id).and_then(look)
    }

    /// How loud a channel is, in percent of what the app is set to.
    pub fn volume_of(&self, key: &str) -> i32 {
        self.of_mine(|p| p.volumes.get(key).copied()).unwrap_or(100)
    }
    pub fn set_volume_of(&mut self, key: &str, percent: i32) {
        let volumes = &mut self.own_picks().volumes;
        if percent == 100 { volumes.remove(key); } else { volumes.insert(key.into(), percent.clamp(10, 200)); }
        self.save_picks();
    }

    /// The TV guide as this channel uses it: by its own name there, and with its own times.
    pub fn tune<'a>(&self, guide: &'a Guide, item: usize) -> Tuned<'a> {
        let i = self.playlist.item(item);
        let none = Picks::default();
        let p = self.picks.0.get(&self.account.id).unwrap_or(&none);
        let key = if p.guides.is_empty() && p.shifts.is_empty() { String::new() } else { data::key(&self.account.id, i.url) };
        let id = p.guides.get(&key).map_or(i.guide_id, String::as_str).to_string();
        // What is closest to the channel decides.
        let minutes = p.shifts.get(&key).or_else(|| p.group_shifts.get(&self.playlist.groups[i.group].name)).copied().unwrap_or(self.settings.guide_shift);
        Tuned { guide, id, shift: minutes as i64 * 60 }
    }

    /// The name in the TV guide that the user has chosen for a channel.
    pub fn guide_choice(&self, key: &str) -> Option<&str> {
        self.picks.0.get(&self.account.id)?.guides.get(key).map(String::as_str)
    }
    pub fn choose_guide(&mut self, key: &str, id: Option<&str>) {
        let guides = &mut self.own_picks().guides;
        match id {
            Some(id) => drop(guides.insert(key.into(), id.into())),
            None => drop(guides.remove(key)),
        }
        self.save_picks();
    }

    /// Minutes that the guide is moved by for a channel (by its key) or a category (by its name), if
    /// it has an own rule.
    pub fn shift_of(&self, channel: Option<&str>, group: &str) -> Option<i32> {
        self.of_mine(|p| channel.map_or_else(|| p.group_shifts.get(group), |k| p.shifts.get(k)).copied())
    }
    pub fn set_shift(&mut self, channel: Option<&str>, group: &str, minutes: Option<i32>) {
        let p = self.own_picks();
        let (all, key) = channel.map_or((&mut p.group_shifts, group), |k| (&mut p.shifts, k));
        match minutes {
            Some(m) => drop(all.insert(key.into(), m)),
            None => drop(all.remove(key)),
        }
        self.save_picks();
    }

    /// The names in the guide that may be meant for a channel: those that look like its name first.
    pub fn guide_names(&self, guide: &Guide, item: usize, search: &str) -> Vec<String> {
        let words = data::words(search);
        let plain = |s: &str| shows::plain(&data::tidy_name(s)).to_lowercase();
        let own = plain(self.playlist.item(item).title);
        let own: Vec<&str> = own.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
        let joined = own.concat();
        let mut all: Vec<(usize, &str)> = guide.ids().into_iter().filter(|id| data::has_words(id, &words)).map(|id| {
            let bare: String = plain(id).chars().filter(|c| c.is_alphanumeric()).collect();
            let alike = own.iter().filter(|w| bare.contains(**w)).count() * 2 + usize::from(!joined.is_empty() && bare.starts_with(&joined)) * 3;
            (usize::MAX - alike, id)
        }).collect();
        all.sort();
        all.into_iter().map(|(_, id)| id.to_string()).collect()
    }

    /// Live channels that can be seen now.
    fn channels(&self) -> impl Iterator<Item = usize> {
        self.playlist.items().enumerate().filter(|(_, i)| i.is_live() && self.can_see(i.group, Section::Live)).map(|(n, _)| n)
    }

    fn can_see(&self, group: usize, part: Section) -> bool {
        !self.hides(group, part) && !self.shuts(group, part)
    }
    /// Whether a category is hidden in this part. In all at once it is if it is so wherever it has titles.
    pub fn hides(&self, group: usize, part: Section) -> bool {
        self.hidden.get(group).is_some_and(|h| h[part as usize])
    }
    /// Whether it waits for the PIN there.
    pub fn shuts(&self, group: usize, part: Section) -> bool {
        self.closed() && self.locked.get(group).is_some_and(|l| l[part as usize])
    }
    /// The PIN has to be entered for what is locked.
    fn closed(&self) -> bool {
        self.has_pin() && !self.unlocked
    }
    /// What the lock beside the name of a category shows.
    pub fn lock_of(&self, group: usize, part: Section) -> Lock {
        let locked = |p: Section| self.locked.get(group).is_some_and(|l| l[p as usize]) && self.playlist.groups[group].count(p) > 0;
        if !self.has_pin() || !Section::PARTS.into_iter().any(|p| part.has(p) && locked(p)) {
            Lock::None
        } else if self.unlocked {
            Lock::Open
        } else {
            Lock::Closed
        }
    }
    /// How many titles of a category can be seen in this part.
    pub fn count_in(&self, group: usize, part: Section) -> usize {
        Section::PARTS.into_iter().filter(|p| part.has(*p) && self.can_see(group, *p)).map(|p| self.playlist.groups[group].count(p)).sum()
    }
    /// The parts in which the category of this name has titles, as far as they are open.
    fn parts_of(&self, name: &str) -> Vec<Section> {
        let (now, group) = (self.section(), self.playlist.groups.iter().find(|g| g.name == name));
        Section::PARTS.into_iter().filter(|p| now.has(*p) && group.is_some_and(|g| g.count(*p) > 0)).collect()
    }
    /// Hides these categories in the part that is open, or shows them again. Those of the same name elsewhere stay as they are.
    pub fn hide(&mut self, names: &[String], on: bool) {
        for name in names {
            let parts = self.parts_of(name);
            let p = self.own_picks();
            put_in(&mut p.hidden, &mut p.hidden_in, name, &parts, on);
        }
        self.save_picks();
        self.arrange();
    }

    /// Looks for programmes: those to come, and those of the past that can still be watched.
    pub fn search_guide(&self, guide: &Guide, text: &str, now: i64, most: usize) -> Vec<Found> {
        // Many channels are there several times, such as in HD and in SD. The first one stands for all.
        let mut seen = HashSet::new();
        let channels: Vec<(usize, Tuned)> = self.channels().map(|n| (n, self.tune(guide, n))).filter(|(_, t)| !t.id.is_empty() && seen.insert((t.id.to_lowercase(), t.shift))).collect();
        let mut found = guide.search(&channels, text, 0);
        found.retain(|f| f.stop > now || self.can_replay(f.item, f.start, now));
        // What is on or comes first, and then the past, the latest first.
        let past = found.partition_point(|f| f.start <= now);
        let mut old = found.drain(..past).collect::<Vec<_>>();
        let mut on = old.extract_if(.., |f| f.stop > now).collect::<Vec<_>>();
        old.reverse();
        on.extend(found);
        on.extend(old);
        on.truncate(most);
        on
    }

    // --- reminders ---

    pub fn reminds(&self, key: &str, start: i64) -> bool {
        self.of_mine(|p| p.reminders.iter().any(|r| r.key == key && r.start == start).then_some(())).is_some()
    }
    /// Sets a reminder, or takes it away.
    pub fn toggle_reminder(&mut self, item: usize, title: &str, start: i64) {
        let new = Reminder { key: self.key_of(Row::Item(item)), channel: self.name_of(item), title: title.into(), start };
        let all = &mut self.own_picks().reminders;
        let before = all.len();
        all.retain(|r| r.key != new.key || r.start != new.start);
        if all.len() == before {
            all.push(new);
            all.sort_by_key(|r| r.start);
        }
        self.save_picks();
    }
    /// What the system has to tell while the app is closed, in their order.
    pub fn calls(&self, now: i64) -> Vec<crate::remind::Call> {
        if !self.settings.remind_closed() {
            return vec![];
        }
        let lead = crate::remind::lead(self.settings.remind_early);
        let secret = |key: &str| self.has_pin() && (self.settings.lock_app || match self.find(key).map(|n| self.playlist.item(n)) {
            Some(i) => self.lock_of(i.group, i.section) != Lock::None,
            None => self.has_locks(key),
        });
        let mut all: Vec<_> = self.picks.0.values().flat_map(|p| &p.reminders).filter(|r| r.start - lead > now).map(|r| {
            let (title, channel) = if secret(&r.key) { Default::default() } else { (r.title.clone(), r.channel.clone()) };
            crate::remind::Call { at: r.start - lead, start: r.start, title, channel }
        }).collect();
        all.sort_by_key(|c| c.at);
        all
    }
    /// Seconds until the next reminder, for an app that is open.
    pub fn until_reminder(&self, now: i64) -> Option<i64> {
        let lead = crate::remind::lead(self.settings.remind_early);
        self.of_mine(|p| p.reminders.iter().map(|r| r.start - lead - now).filter(|s| *s > 0).min())
    }
    /// The start of a programme that is due, but waits for the PIN.
    pub fn locked_reminder(&self, now: i64) -> Option<i64> {
        let lead = crate::remind::lead(self.settings.remind_early);
        self.of_mine(|p| p.reminders.iter().find(|r| r.start - lead <= now && r.start >= now - crate::remind::LATE && !self.is_key_open(&r.key)).map(|r| r.start))
    }
    /// A programme that begins soon, or has just begun. It is told once.
    pub fn take_reminder(&mut self, now: i64) -> Option<Reminder> {
        // One of a locked channel would tell its name and lead to it. It waits for the PIN.
        let lead = crate::remind::lead(self.settings.remind_early);
        let first = self.of_mine(|p| p.reminders.iter().take_while(|r| r.start - lead <= now).position(|r| r.start < now - crate::remind::LATE || self.is_key_open(&r.key)))?;
        let due = self.own_picks().reminders.remove(first);
        self.save_picks();
        // One from while the app was closed is of no use any more.
        if due.start < now - crate::remind::LATE { self.take_reminder(now) } else { Some(due) }
    }

    // --- programmes of the past ---

    pub fn can_replay(&self, item: usize, start: i64, now: i64) -> bool {
        let days = self.keeps(item) as i64;
        days > 0 && start <= now && start > now - days * 86_400
    }

    /// For how many days this channel's programmes can be watched again.
    pub fn keeps(&self, item: usize) -> u8 {
        let days = past::days(&self.playlist, &self.account, &self.kept, item);
        if days > 0 && !self.kept.refused.is_empty() && self.kept.is_refused(&self.key_of(Row::Item(item)), now()) { 0 } else { days }
    }

    /// Whether a programme of the past has played or was refused. A channel whose programmes are
    /// refused is no longer said to have any, for a week.
    pub fn replayed(&mut self, key: &str, played: bool) {
        let Some((channel, start, _)) = past::read_key(key) else { return };
        if self.kept.tried(&channel, start, played, now()) && !self.private && channel.starts_with(&format!("{}/", self.account.id)) {
            info::save(&self.account.kept_file(), &self.kept);
        }
    }

    /// How to play a programme that has been on, from this many milliseconds in.
    pub fn replay(&self, item: usize, title: &str, start: i64, stop: i64, at: i64) -> Option<Replay> {
        let key = past::key(&self.key_of(Row::Item(item)), start, stop)?;
        if !self.is_open(Row::Item(item)) || !self.can_replay(item, start, now()) {
            return None;
        }
        // What is still on has nothing yet after the live moment.
        let from = (start + at.max(0) / 1000).min(now() - past::EDGE).max(start);
        // The times on screen are the right ones, also where the user has moved them.
        let (url, begins) = past::link(&self.playlist, &self.account, &self.kept, item, from, stop, now())?;
        Some(Replay { key, title: title.into(), url, item, from: ((begins - start) * 1000).max(0), length: (stop - start) * 1000 })
    }

    /// The same for an entry of the history.
    pub fn replay_key(&self, key: &str, title: &str, at: i64) -> Option<Replay> {
        let (channel, start, stop) = past::read_key(key)?;
        self.replay(self.find(&channel)?, title, start, stop, at)
    }

    /// How to go to another place in a programme of the past that is at `at` now. Some providers only
    /// go to whole minutes, and a jump ahead must never lead back.
    pub fn replay_jump(&self, key: &str, at: i64, to: i64) -> Option<Replay> {
        let first = self.replay_key(key, "", to)?;
        if to > at && first.from <= at { self.replay_key(key, "", to + 60_000).or(Some(first)) } else { Some(first) }
    }

    // --- recordings ---

    /// Where recordings go. `usual` is the place if the user has chosen none.
    pub fn record_folder(&self, usual: &std::path::Path) -> std::path::PathBuf {
        if self.settings.record_folder.is_empty() { usual.into() } else { (&self.settings.record_folder).into() }
    }

    /// What there is to choose from as the end of a recording: how it is called, the time, 0 for none,
    /// and the title of the programme.
    pub fn record_ends(&self, guide: &Guide, item: usize) -> Vec<(String, i64, String)> {
        let (time, more) = (now(), self.settings.record_more as i64);
        let coming: Vec<(String, i64)> = self.tune(guide, item).upcoming(time).take(2).filter(|p| p.stop > time).map(|p| (p.title.to_string(), p.stop)).collect();
        let on = coming.first().map_or(String::new(), |p| p.0.clone());
        let late = if more > 0 { format!(" and {more} min") } else { String::new() };
        let mut all: Vec<(String, i64, String)> = coming.iter().enumerate().map(|(n, (title, stop))| {
            let name = if n == 0 { format!("Until {title} ends: {}{late}", when(*stop, "%H:%M")) } else { format!("And {title}: {}{late}", when(*stop, "%H:%M")) };
            (name, stop + more * 60, on.clone())
        }).collect();
        all.extend([(30, "For 30 minutes"), (60, "For an hour"), (120, "For 2 hours"), (180, "For 3 hours"), (300, "For 5 hours")].map(|(m, name)| (name.to_string(), time + m * 60, on.clone())));
        all.push(("Until I stop it".into(), 0, on));
        all
    }

    pub fn record_order(&self, item: usize, title: &str, until: i64, usual: &std::path::Path) -> Order {
        Order { account: self.account.id.clone(), channel: self.key_of(Row::Item(item)), name: self.name_of(item), title: title.into(), url: self.playlist.item(item).url.into(), until, folder: self.record_folder(usual), spare: usual.into(), patient: false }
    }

    /// Finds what the user's other devices have recorded to the same folder, in the network or on a drive.
    pub fn look_for_recordings(&self, soon: bool) {
        let mut folders: Vec<std::path::PathBuf> = [&self.settings.record_folder, &self.settings.share_folder].into_iter().filter(|f| !f.is_empty()).map(Into::into).collect();
        folders.dedup();
        self.recorder.look_in(folders, &self.account.id, soon);
    }

    /// What is planned, and what was missed. The first first.
    fn planned(&self) -> Vec<Plan> {
        self.schedule.list().into_iter().filter(|p| !matches!(p.state, State::Running(_))).collect()
    }
    /// How many there are of these and of the recordings.
    pub fn count_recordings(&self) -> usize {
        self.recorder.count() + self.planned().len()
    }

    /// A programme to come, or `title` is empty and it is only a time. `usual` is as for `record_folder`.
    pub fn plan(&self, item: usize, title: &str, start: i64, stop: i64, usual: &std::path::Path) -> Plan {
        let guided = !title.is_empty();
        let more = |minutes: u32| if guided { minutes as i64 * 60 } else { 0 };
        Plan {
            account: self.account.id.clone(), channel: self.key_of(Row::Item(item)), name: self.name_of(item), title: title.into(),
            url: self.playlist.item(item).url.into(), start, stop, before: more(self.settings.record_before), after: more(self.settings.record_more), guided,
            folder: self.record_folder(usual), spare: usual.into(), ..Default::default()
        }
    }

    /// Tells the plans of new addresses and times, after the playlist or the TV guide was taken.
    pub fn update_plans(&self, guide: &Guide) {
        if self.playlist.len() == 0 || !self.schedule.has_any(&self.account.id) {
            return;
        }
        let address = |key: &str| self.find(key).map(|n| self.playlist.item(n).url.to_string());
        self.schedule.follow(&self.account.id, address, |key, title, start| {
            let on = self.tune(guide, self.find(key)?);
            let near: Vec<(i64, i64)> = on.upcoming(start - 3 * 3600).take_while(|p| p.start <= start + 3 * 3600).filter(|p| p.title.eq_ignore_ascii_case(title)).map(|p| (p.start, p.stop)).collect();
            near.into_iter().min_by_key(|p| (p.0 - start).abs())
        });
    }

    /// Ends what is being recorded for good, also if it was planned to go on.
    pub fn stop_recording(&self) {
        self.schedule.give_up_running();
        self.recorder.stop();
    }

    /// Whether playing this now would take the connection away from the recording that is running, as
    /// far as is known: many providers allow one only. `key` is what is to be played.
    pub fn disturbs(&self, key: &str) -> bool {
        !recorder::is_key(key) && self.account.connections < 2 && self.recorder.needs_connection(&self.account.id) && !self.recorder.records(key)
    }

    /// Whether a recording of this channel would take the connection away from what plays.
    pub fn is_disturbed(&self, playing: &str, channel: &str) -> bool {
        self.account.connections < 2 && playing != channel && !recorder::is_key(playing) && playing.split('/').next() == Some(&self.account.id)
    }

    // --- pausing channels ---

    /// The place that was chosen for it.
    pub fn pause_folder(&self) -> PathBuf {
        if self.settings.rewind_folder.is_empty() { self.pause_place.clone() } else { (&self.settings.rewind_folder).into() }
    }
    fn pause_want(&self, key: &str, url: &str) -> Want {
        let s = &self.settings;
        Want { channel: key.into(), url: url.into(), folder: rewind::folder(&self.pause_folder(), &s.device), minutes: s.rewind_minutes }
    }
    /// Turns it on or off.
    pub fn set_rewind(&mut self, mode: Mode) {
        if self.settings.device.is_empty() {
            self.settings.device = rewind::device();
        }
        self.settings.rewind = mode;
        self.settings.save();
    }
    /// Call it once when the app has opened.
    pub fn clean_pause(&self) {
        if !self.settings.device.is_empty() {
            rewind::clean(rewind::folder(&self.pause_folder(), &self.settings.device));
        }
    }
    /// Keeps a channel from now on, because it was paused. No player may use the connection any more.
    pub fn hold(&self, key: &str, url: &str) -> Result<(), String> {
        Rewind::the().begin(self.pause_want(key, url), &self.recorder, true)
    }
    /// Whether that would work, as far as is known, or why not.
    pub fn can_hold(&self, key: &str) -> Result<(), String> {
        if self.settings.rewind == Mode::Off {
            return Err("Turn on Pause live TV in Settings first".into());
        }
        Rewind::the().check(&self.pause_want(key, ""), &self.recorder)
    }

    /// Where a channel comes from now: from what is kept of it, or the recording, if it is being recorded.
    pub fn source_of(&self, key: &str, url: &str) -> String {
        let rewind = Rewind::the();
        if (self.settings.rewind == Mode::Both && rewind.begin(self.pause_want(key, url), &self.recorder, false).is_ok() || self.settings.rewind != Mode::Off && rewind.holds(key))
            && let Some(p) = rewind.live(key)
        {
            return p.url;
        }
        self.recorder.live_address(key).unwrap_or_else(|| url.into())
    }

    // --- what to watch next ---

    fn to_watch(&self) -> &[Favourite] {
        self.picks.0.get(&self.account.id).map_or(&[], |p| &p.next)
    }
    pub fn is_next(&self, item: usize) -> bool {
        let all = self.to_watch();
        !all.is_empty() && {
            let key = self.key_of(Row::Item(item));
            all.iter().any(|f| f.key == key)
        }
    }
    /// How many of them this part has.
    pub fn next_in(&self, part: Section) -> usize {
        self.waiting.iter().filter(|r| part.has(self.section_of(**r))).count()
    }
    /// Puts a film or an episode among them, or takes it out. Returns whether it is there now.
    pub fn toggle_next(&mut self, item: usize) -> bool {
        let (row, on) = (Row::Item(item), !self.is_next(item));
        if self.playlist.item(item).is_live() {
            return false;
        }
        let (key, title) = (self.key_of(row), self.title_of(row).to_string());
        let all = &mut self.own_picks().next;
        all.retain(|f| f.key != key);
        if on {
            all.push(Favourite { key, title, added: now() });
        }
        self.waiting.retain(|r| *r != row);
        self.waiting.extend(on.then_some(row));
        self.save_picks();
        on
    }
    /// Something was watched to its end, or marked so. Its other copies are not waited for any more either.
    fn watched_next(&mut self, key: &str) {
        if self.to_watch().is_empty() {
            return;
        }
        let mut keys = HashSet::from([key.to_string()]);
        if let Some(n) = self.find(key) {
            let same = match self.playlist.show_of(n) {
                Some(s) => {
                    let all = &self.playlist.shows[s].episodes;
                    let at = all.iter().find(|e| e.item as usize == n).filter(|e| e.number > 0).map(|e| (e.season, e.number));
                    all.iter().filter(|e| Some((e.season, e.number)) == at).map(|e| e.item as usize).collect()
                }
                None => data::versions(&self.playlist, n),
            };
            keys.extend(same.into_iter().map(|n| self.key_of(Row::Item(n))));
        }
        let all = &mut self.own_picks().next;
        let before = all.len();
        all.retain(|f| !keys.contains(&f.key));
        if all.len() != before {
            let waiting = std::mem::take(&mut self.waiting);
            self.waiting = waiting.into_iter().filter(|r| !keys.contains(&self.key_of(*r))).collect();
            self.save_picks();
        }
    }
    /// The same for what another device has watched, after the title was put there. True if any went.
    pub fn tidy_next(&mut self, account: &str) -> bool {
        let Some(p) = self.picks.0.get_mut(account).filter(|p| !p.next.is_empty()) else { return false };
        let before = p.next.len();
        let history = &self.history;
        p.next.retain(|f| !history.get(&f.key).is_some_and(|e| (e.finished() || e.marked()) && e.last > f.added));
        p.next.len() != before
    }

    // --- what only the provider's own lists tell ---

    /// The provider's numbers of a series whose episodes nobody has asked for yet, to do so when it is opened.
    pub fn unknown(&self, show: usize) -> Option<Vec<(u64, i64)>> {
        self.playlist.shows.get(show).filter(|s| s.is_unknown()).map(|s| s.series.iter().copied().take(6).collect())
    }
    /// Puts episodes that have been fetched into the playlist. `take(None)` sorts them into their series.
    pub fn fill(&mut self) {
        let account = self.account.clone();
        // Those from before would be there twice.
        let known: HashSet<u64> = self.playlist.shows.iter().filter(|s| !s.series.is_empty() && !s.episodes.is_empty()).flat_map(|s| s.series.iter().map(|s| s.0)).collect();
        let all = self.playlist.stubs.clone();
        self.playlist.stubs.retain(|s| !known.contains(&s.series));
        crate::episodes::fill(&account, &mut self.playlist);
        self.playlist.stubs = all;
    }
    /// What the provider tells of the episodes whose titles leave in doubt where they belong. None if
    /// that is known already.
    pub fn put_right(&self, show: usize, info: &info::Info) -> Option<Names> {
        let show = self.playlist.shows.get(show).filter(|s| s.series.is_empty())?;
        let mut names = self.names.clone();
        for e in show.episodes.iter().filter(|e| !self.playlist.is_sure(e.item as usize)) {
            let Some(id) = info::number(&self.key_of(Row::Item(e.item as usize))) else { continue };
            if let Some(told) = info.episodes.get(&id).filter(|t| t.number > 0 && (t.season, t.number) != (e.season, e.number)) {
                names.places.insert(id, (told.season, told.number));
            }
        }
        (names != self.names).then_some(names)
    }

    /// Takes names and places of series into use. False if all of it was known.
    pub fn meet_names(&mut self, mut new: Names) -> bool {
        // A long search may have begun before a place was put right.
        let had = std::mem::take(&mut self.names);
        new.places.extend(had.places.iter().filter(|(id, _)| !new.places.contains_key(id)).map(|(id, p)| (*id, *p)).collect::<Vec<_>>());
        let changed = new != had;
        self.names = new;
        if changed {
            info::save(&self.account.names_file(), &self.names);
        }
        changed
    }

    // --- age ratings and scores ---

    /// The code of the country whose age ratings count.
    pub fn region(&self) -> &str {
        if self.settings.region.is_empty() { &self.country } else { &self.settings.region }
    }
    pub fn look(&self) -> crate::ratings::Look {
        let s = &self.settings;
        crate::ratings::Look { ages: s.ages, scores: s.scores, tmdb: s.tmdb_key.trim().into(), omdb: s.omdb_key.trim().into(), finnish: self.region() == "FI" }
    }
    /// What to ask about a film, a series or an episode, and the place of that. `info` is what the
    /// provider tells of it.
    pub fn rating_of(&self, row: Row, info: &info::Info) -> Option<(crate::ratings::Ask, Option<(u16, u16)>)> {
        let (about, place) = match row {
            Row::Item(n) => {
                let place = self.playlist.show_of(n).and_then(|_| self.playlist.place(n)).filter(|p| p.number != shows::WHOLE).map(|p| (p.season, p.number));
                (About::of(&self.playlist, n)?, place)
            }
            Row::Show(n) => (About::show(&self.playlist.shows[n].name)?, None),
            _ => return None,
        };
        let year = about.year.or_else(|| info.year.parse().ok());
        Some((crate::ratings::Ask { about: About { year, ..about }, tmdb: info.tmdb, place }, place))
    }
    /// The channel to begin with, if the user wants the one that was watched last.
    pub fn first_channel(&self) -> Option<usize> {
        if !self.settings.start_last || self.must_unlock() {
            return None;
        }
        let key = self.own_history().map(|(_, e)| e).filter(|e| e.live).max_by_key(|e| e.last)?.key.clone();
        self.find(&key).filter(|n| self.playlist.item(*n).is_live() && self.can_see(self.playlist.item(*n).group, Section::Live))
    }

    // --- own categories ---

    pub fn folders(&self) -> &[Folder] {
        self.picks.0.get(&self.account.id).map_or(&[], |p| &p.folders)
    }
    pub fn in_folder(&self, name: &str, key: &str) -> bool {
        self.folders().iter().any(|f| f.name == name && f.titles.iter().any(|t| t.key == key))
    }
    /// Those of a part of the playlist.
    pub fn folders_in(&self, section: Section) -> Vec<&Folder> {
        self.folders().iter().filter(|f| section == Section::All || f.homes.is_empty() || f.homes.contains(&section)).collect()
    }
    pub fn has_folder(&self, name: &str, section: Section) -> bool {
        self.folders_in(section).iter().any(|f| f.name == name)
    }
    /// What each of these is.
    fn kinds(&self, titles: &[Favourite]) -> Vec<Option<Section>> {
        let found: HashMap<String, Section> = self.find_all(titles).into_iter().map(|r| (self.key_of(r), self.section_of(r))).collect();
        titles.iter().map(|t| found.get(&t.key).copied().or(match t.key.split('/').nth(1) {
            Some("live") => Some(Section::Live),
            Some("movie") => Some(Section::Movies),
            Some("series" | "show") => Some(Section::Series),
            _ => None,
        })).collect()
    }
    /// The part of the playlist that a title is in, or else the one that is open.
    pub fn home_of(&self, key: &str) -> Section {
        self.kinds(&[Favourite { key: key.into(), ..Default::default() }])[0].unwrap_or(self.section())
    }
    /// Earlier versions had every category everywhere. Each belongs where its titles are.
    fn settle_folders(&mut self) {
        let kinds: Vec<Vec<Option<Section>>> = self.folders().iter().map(|f| self.kinds(&f.titles)).collect();
        let Some(picks) = self.picks.0.get_mut(&self.account.id) else { return };
        let mut changed = false;
        for (f, kinds) in picks.folders.iter_mut().zip(kinds) {
            for kind in kinds.into_iter().flatten() {
                if !f.homes.contains(&kind) {
                    f.homes.push(kind);
                    changed = true;
                }
            }
        }
        if changed {
            self.save_picks();
        }
    }
    /// Makes a category there. False if there is one of that name.
    pub fn add_folder(&mut self, name: &str, section: Section) -> bool {
        let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
        if name.is_empty() || self.has_folder(&name, section) {
            return false;
        }
        self.put_folder(name, vec![], if section == Section::All { vec![] } else { vec![section] }, None);
        self.save_picks();
        true
    }
    /// Adds these to the category of that name, or makes one, at this place in the list if one is given.
    fn put_folder(&mut self, name: String, titles: Vec<Favourite>, homes: Vec<Section>, at: Option<usize>) {
        let all = &mut self.own_picks().folders;
        match all.iter_mut().find(|f| f.name == name) {
            Some(f) => {
                let new: Vec<Section> = homes.into_iter().filter(|h| !f.homes.contains(h)).collect();
                f.homes.extend(new);
                let new: Vec<Favourite> = titles.into_iter().filter(|t| !f.titles.iter().any(|o| o.key == t.key)).collect();
                f.titles.extend(new);
            }
            None => all.insert(at.unwrap_or(all.len()).min(all.len()), Folder { name, titles, homes }),
        }
    }
    /// Takes away what a category has in the part that is open, with where it stood. What another part
    /// has under the same name stays.
    fn take_folder(&mut self, name: &str) -> Option<(usize, Vec<Favourite>, Vec<Section>)> {
        let section = self.section();
        let at = self.folders().iter().position(|f| f.name == name)?;
        let f = self.folders()[at].clone();
        let (gone, homes): (Vec<Section>, Vec<Section>) = f.homes.iter().partition(|h| section.has(**h));
        let mut kinds = self.kinds(&f.titles).into_iter();
        let (titles, rest): (Vec<Favourite>, Vec<Favourite>) = f.titles.into_iter().partition(|_| kinds.next().flatten().map_or(homes.is_empty(), |k| section.has(k)));
        let all = &mut self.own_picks().folders;
        if rest.is_empty() && homes.is_empty() {
            all.remove(at);
        } else {
            (all[at].titles, all[at].homes) = (rest, homes);
        }
        Some((at, titles, gone))
    }
    pub fn rename_folder(&mut self, name: &str, to: &str) -> bool {
        let to = to.split_whitespace().collect::<Vec<_>>().join(" ");
        if to.is_empty() || self.has_folder(&to, self.section()) {
            return false;
        }
        if let Some((at, titles, homes)) = self.take_folder(name) {
            self.put_folder(to.clone(), titles, homes, Some(at));
        }
        if self.view == View::Own(name.into()) {
            self.view = View::Own(to);
        }
        self.save_picks();
        true
    }
    pub fn remove_folder(&mut self, name: &str) {
        self.take_folder(name);
        if self.view == View::Own(name.into()) {
            self.view = View::All;
        }
        self.save_picks();
    }
    /// Copies a title into a category, or takes it out again.
    pub fn toggle_in_folder(&mut self, name: &str, key: &str, title: &str) {
        let home = self.home_of(key);
        let Some(f) = self.own_picks().folders.iter_mut().find(|f| f.name == name) else { return };
        match f.titles.iter().position(|t| t.key == key) {
            Some(n) => drop(f.titles.remove(n)),
            None => {
                f.titles.push(Favourite { key: key.into(), title: title.into(), added: 0 });
                if home != Section::All && !f.homes.contains(&home) {
                    f.homes.push(home);
                }
            }
        }
        self.save_picks();
    }

    /// The titles with these keys that are in the playlist, in the same order.
    fn find_all(&self, titles: &[Favourite]) -> Vec<Row> {
        let mut left: HashMap<&str, usize> = titles.iter().enumerate().map(|(n, f)| (f.key.as_str(), n)).collect();
        let mut found = vec![];
        let sought = data::Sought::new(left.keys().copied());
        if !left.is_empty() {
            for (n, i) in self.playlist.items().enumerate().filter(|(n, _)| sought.may_be(&self.playlist, *n)) {
                if let Some(place) = left.remove(data::key(&self.account.id, i.url).as_str()) {
                    found.push((place, Row::Item(n)));
                }
            }
            let marks = data::marks_of(left.keys().copied());
            if !marks.is_empty() {
                for n in self.marked(&marks) {
                    if let Some(place) = left.remove(self.key_of(Row::Show(n)).as_str()) {
                        found.push((place, Row::Show(n)));
                    }
                }
            }
        }
        found.sort_by_key(|f| f.0);
        found.into_iter().map(|(_, n)| n).collect()
    }

    /// A provider that gives a locked or hidden category another name, or splits it, must not open it. So what
    /// has come from it is shut too. The old name stays, because it may come back.
    fn follow_renamed_groups(&mut self, new: &Playlist) {
        const SAMPLE: usize = 200;
        let old = &self.playlist;
        let there = |list: &Playlist, name: &str| list.groups.iter().position(|g| g.name == name);
        let Some(picks) = self.picks.0.get(&self.account.id) else { return };
        let lost: Vec<(String, usize)> = picks.locked.union(&picks.hidden).filter(|n| there(new, n).is_none()).filter_map(|n| Some((n.clone(), there(old, n)?))).collect();
        if lost.is_empty() || new.len() == 0 {
            return;
        }
        let mut from: HashMap<String, usize> = HashMap::new();
        let mut taken = vec![0; lost.len()];
        for i in old.items() {
            if let Some(n) = lost.iter().position(|l| l.1 == i.group).filter(|n| taken[*n] < SAMPLE) {
                from.insert(data::key("", i.url), n);
                taken[n] += 1;
            }
        }
        let mut came: HashMap<(usize, usize), usize> = HashMap::new();
        for i in new.items() {
            if let Some(n) = from.get(&data::key("", i.url)) {
                *came.entry((*n, i.group)).or_default() += 1;
            }
        }
        // One that was there before has its own lock, or none, by the user's choice.
        let heirs: Vec<(String, String)> = came.into_iter().filter(|((n, g), count)| count * 10 >= taken[*n] && there(old, &new.groups[*g].name).is_none()).map(|((n, g), _)| (lost[n].0.clone(), new.groups[g].name.clone())).collect();
        if heirs.is_empty() {
            return;
        }
        let p = self.own_picks();
        for (old, new) in heirs {
            for (names, parts) in [(&mut p.locked, &mut p.locked_in), (&mut p.hidden, &mut p.hidden_in)] {
                if names.contains(&old) && names.insert(new.clone())
                    && let Some(where_to) = parts.get(&old).cloned()
                {
                    parts.insert(new.clone(), where_to);
                }
            }
        }
        self.save_picks();
    }

    /// Hides categories that the provider has added, if the user wants that.
    fn meet_groups(&mut self) {
        let there: Vec<(String, Vec<Section>)> = self.playlist.groups.iter().map(|g| (g.name.clone(), Section::PARTS.into_iter().filter(|p| g.count(*p) > 0).collect())).collect();
        let hide = self.settings.hide_new;
        if there.is_empty() || self.of_mine(|p| there.iter().all(|(n, parts)| p.known_groups.contains(n) && p.known_in.get(n).is_some_and(|k| parts.iter().all(|s| k.contains(s)))).then_some(())).is_some() {
            return;
        }
        let picks = self.own_picks();
        // The first time all of them are new, and none is.
        let first = picks.known_groups.is_empty();
        for (name, parts) in there {
            // Earlier versions knew the name only: then it is known wherever it is.
            let known = picks.known_groups.contains(&name) && !picks.known_in.contains_key(&name);
            let all = picks.known_in.entry(name.clone()).or_default();
            let new: Vec<Section> = parts.into_iter().filter(|p| !all.contains(p)).collect();
            all.extend(&new);
            if hide && !first && !known && !new.is_empty() {
                put_in(&mut picks.hidden, &mut picks.hidden_in, &name, &new, true);
            }
            picks.known_groups.insert(name);
        }
        self.save_picks();
    }

    // --- the PIN ---

    pub fn has_pin(&self) -> bool {
        !self.settings.pin.is_empty()
    }
    /// Sets a PIN of digits, or takes it away with nothing.
    pub fn set_pin(&mut self, pin: &str) -> bool {
        if pin.is_empty() {
            (self.settings.pin, self.settings.lock_app) = (String::new(), false);
        } else if (4..=8).contains(&pin.len()) && pin.bytes().all(|b| b.is_ascii_digit()) {
            let Some(hidden) = secret::hide_code(pin) else { return false };
            self.settings.pin = hidden;
        } else {
            return false;
        }
        self.unlocked = true;
        self.settings.save();
        self.arrange();
        true
    }
    pub fn unlock(&mut self, pin: &str) -> bool {
        if !secret::is_code(pin, &self.settings.pin) {
            return false;
        }
        self.unlocked = true;
        self.arrange();
        true
    }
    pub fn lock(&mut self) {
        self.unlocked = false;
        self.arrange();
        if matches!(&self.view, View::Group(name) if self.is_shut(name)) || matches!(self.view, View::Show(n) if self.shuts(self.playlist.shows[n].group, Section::Series)) {
            self.view = View::All;
        }
    }
    /// The whole app waits for the PIN.
    pub fn must_unlock(&self) -> bool {
        self.settings.lock_app && self.has_pin() && !self.unlocked
    }
    /// Whether this category of the part that is open waits for the PIN.
    pub fn is_shut(&self, group: &str) -> bool {
        self.playlist.groups.iter().position(|g| g.name == group).is_some_and(|g| self.shuts(g, self.section()))
    }
    /// Whether it has a lock there.
    pub fn is_locked(&self, group: &str) -> bool {
        let parts = self.parts_of(group);
        !parts.is_empty() && parts.iter().all(|s| self.of_mine(|p| is_in(&p.locked, &p.locked_in, group, *s).then_some(())).is_some())
    }
    /// Locks it in the part that is open, or takes that lock away. Those of the same name elsewhere stay as they are.
    pub fn toggle_lock(&mut self, group: &str) {
        let (parts, on) = (self.parts_of(group), !self.is_locked(group));
        let p = self.own_picks();
        put_in(&mut p.locked, &mut p.locked_in, group, &parts, on);
        self.save_picks();
        self.arrange();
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

    /// What the user has decided about a series and can take back: the series it is about, which part of
    /// it, and what to call that.
    pub fn undos(&self, n: usize) -> Vec<(String, Undo, String)> {
        let (show, key) = (&self.playlist.shows[n], self.key_of(Row::Show(n)));
        let mut all = vec![];
        for o in self.picks.0.get(&self.account.id).map_or(&[][..], |p| &p.own) {
            if o.show == key && !o.name.is_empty() {
                all.push((o.show.clone(), Undo::Name, format!("Back to the name “{}”", o.base)));
            }
            if !o.join.is_empty() && o.show != key && show.also.contains(&o.base) && self.find_show(&o.show) == Some(n) {
                all.push((o.show.clone(), Undo::Join, format!("Separate “{}”", if o.name.is_empty() { &o.base } else { &o.name })));
            }
        }
        all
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
                    picks.favourites.push(Favourite { key: key.into(), title: if was.name.is_empty() { was.base } else { was.name }, added: 0 });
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
        (0..self.playlist.groups.len()).map(|g| self.count_in(g, section)).sum()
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
        self.picks.0.get(&self.account.id).is_some_and(|p| !p.favourites.is_empty() && p.has(&self.key_of(self.whole(row))))
    }

    /// What becomes a favourite with a title: an episode stands for its series.
    pub fn whole(&self, row: Row) -> Row {
        match row {
            Row::Item(n) => self.playlist.show_of(n).map_or(row, Row::Show),
            _ => row,
        }
    }

    /// What identifies the title of a row, also after the playlist has changed.
    pub fn key_of(&self, row: Row) -> String {
        match row {
            Row::Item(n) => data::key(&self.account.id, self.playlist.item(n).url),
            Row::Show(n) => {
                data::show_key_of(&self.account.id, self.playlist.show_mark(&self.playlist.shows[n]))
            }
            Row::Past(n) => self.history.entries[n].key.clone(),
            Row::Season(_) | Row::Heading(_) => String::new(),
            Row::File(n) => self.downloads.files[n].key.clone(),
            Row::Rec(n) => self.recordings[n].key.clone(),
            Row::Plan(n) => format!("plan/{}", self.plans[n].id),
            Row::Aired(n) => self.key_of(Row::Item(self.aired[n].item)),
        }
    }

    pub fn title_of(&self, row: Row) -> &str {
        match row {
            Row::Item(n) => self.playlist.item(n).title,
            Row::Show(n) => &self.playlist.shows[n].name,
            Row::Past(n) => &self.history.entries[n].title,
            Row::Season(_) | Row::Heading(_) => "",
            Row::Rec(n) => &self.recordings[n].title,
            Row::Plan(n) => self.plans[n].title(),
            Row::Aired(n) => self.title_of(Row::Item(self.aired[n].item)),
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
            _ => true,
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
            _ => None,
        };
        match self.settings.sort {
            Sort::Playlist if down => rows.reverse(),
            Sort::Playlist => {}
            Sort::Name => order::sort(&mut rows, down, |row| match row {
                Row::Item(n) => Some(list.place_by_name(*n)),
                Row::Show(s) if list.shows[*s].name != list.shows[*s].base => Some(list.place_of_name(&list.shows[*s].name)),
                Row::Show(s) => list.shows[*s].episodes.first().map(|e| list.place_by_name(e.item as usize)),
                _ => None,
            }),
            // The provider counts its titles up. Of a series that is not opened yet it tells a time instead,
            // and does so for all of them.
            Sort::Added => order::sort(&mut rows, down, |row| match row {
                Row::Show(s) if !list.shows[*s].series.is_empty() => list.shows[*s].series.iter().map(|s| s.1 as u64).max(),
                row => best(row, &|n| order::number(list.item(n).url)),
            }),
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
        let sought = data::Sought::new([key].into_iter());
        (0..self.playlist.len()).find(|n| sought.may_be(&self.playlist, *n) && data::key(&self.account.id, self.playlist.item(*n).url) == key)
    }

    /// The shows with one of these marks.
    fn marked(&self, marks: &HashSet<u64>) -> Vec<usize> {
        self.playlist.shows.iter().enumerate().filter(|(_, s)| marks.contains(&self.playlist.show_mark(s))).map(|(n, _)| n).collect()
    }

    /// History entries of the playlist in use.
    pub fn own_history(&self) -> impl Iterator<Item = (usize, &Watched)> {
        let id = &self.account.id;
        self.history.entries.iter().enumerate().filter(move |(_, e)| e.key.split('/').next() == Some(id))
    }

    pub fn in_history(&self) -> bool {
        self.view == View::Continue
    }

    /// The playlist item behind a row. A history entry may no longer be in the playlist.
    pub fn item_at(&self, row: usize) -> Option<usize> {
        match *self.rows.get(row)? {
            Row::Item(n) => Some(n),
            Row::Aired(n) => Some(self.aired.get(n)?.item),
            Row::Show(_) | Row::Season(_) | Row::Heading(_) | Row::Rec(_) | Row::Plan(_) => None,
            Row::Past(_) | Row::File(_) => *self.found.get(row)?,
        }
    }

    /// What becomes a favourite with this row: the title itself, or the series.
    pub fn pick_at(&self, row: usize) -> Option<Row> {
        self.title_at(row).map(|r| self.whole(r))
    }

    /// The title or series of a row in the playlist, if it is there.
    pub fn title_at(&self, row: usize) -> Option<Row> {
        self.show_at(row).map(Row::Show).or(self.item_at(row).map(Row::Item))
    }

    /// The history entry of a row.
    pub fn entry_at(&self, row: usize) -> Option<&Watched> {
        if let Row::Past(n) = self.rows.get(row)? { self.history.entries.get(*n) } else { None }
    }

    /// How many titles the list has.
    pub fn count(&self) -> usize {
        self.rows.iter().filter(|r| !r.is_heading()).count()
    }

    pub fn show_at(&self, row: usize) -> Option<usize> {
        if let Row::Show(n) = self.rows.get(row)? { Some(*n) } else { None }
    }

    /// Continue goes by time, a series by episode, and favourite channels as the user has put them.
    pub fn sortable(&self) -> bool {
        match self.view {
            View::All | View::Group(_) | View::Own(_) => true,
            View::Favourites => self.part != Section::Live,
            _ => false,
        }
    }

    /// Puts favourite films and series in their order.
    fn sort_loved(&mut self) {
        let how = self.settings.loved;
        let mut rows = std::mem::take(&mut self.rows);
        let last: HashMap<&str, i64> = if how == order::Loved::Watched { self.own_history().filter(|(_, e)| !e.marked()).map(|(_, e)| (e.key.as_str(), e.last)).collect() } else { HashMap::new() };
        let watched = |n: usize| last.get(self.key_of(Row::Item(n)).as_str()).copied();
        match how {
            order::Loved::Own => {}
            order::Loved::Name => rows.sort_by_cached_key(|r| order::Order::key(&self.title_of(*r).to_lowercase())),
            order::Loved::Added | order::Loved::Watched => {
                let picks = self.picks.0.get(&self.account.id);
                let added: HashMap<&str, (i64, usize)> = picks.iter().flat_map(|p| p.favourites.iter().enumerate()).map(|(n, f)| (f.key.as_str(), (f.added, n))).collect();
                let last = |row: Row| match row {
                    Row::Item(n) => watched(n),
                    Row::Show(s) if !last.is_empty() => self.playlist.shows[s].episodes.iter().filter_map(|e| watched(e.item as usize)).max(),
                    _ => None,
                };
                // From before the time was noted, what stands last was added last.
                rows.sort_by_cached_key(|r| std::cmp::Reverse((last(*r), added.get(self.key_of(*r).as_str()).copied())));
            }
        }
        if how.news_first() && !self.known_news().is_empty() {
            let opened = self.opened_keys();
            rows.sort_by_cached_key(|r| !matches!(r, Row::Show(s) if self.progress(*s, &opened).caught_up()));
        }
        self.rows = rows;
    }

    /// The keys of series with episodes that came with a refresh, whether somebody has seen them or not.
    fn known_news(&self) -> HashSet<&str> {
        self.picks.0.get(&self.account.id).iter().flat_map(|p| p.series.iter()).filter(|(_, k)| !k.new.is_empty()).map(|(key, _)| key.as_str()).collect()
    }

    /// Keeps history and favourites with titles that the provider has given another number.
    /// Channels with something of their own, such as a volume, with their names in this playlist.
    fn named(&self) -> Vec<(String, String)> {
        let Some(p) = self.picks.0.get(&self.account.id) else { return vec![] };
        let keys: HashSet<&String> = p.volumes.keys().chain(p.guides.keys()).chain(p.shifts.keys()).chain(p.reminders.iter().map(|r| &r.key)).collect();
        if keys.is_empty() {
            return vec![];
        }
        let sought = data::Sought::new(keys.iter().map(|k| k.as_str()));
        (0..self.playlist.len()).filter(|n| sought.may_be(&self.playlist, *n)).map(|n| self.playlist.item(n)).filter(data::Item::is_live).map(|i| (data::key(&self.account.id, i.url), i.title)).filter(|(k, _)| keys.contains(k)).map(|(k, t)| (k, t.to_string())).collect()
    }

    pub fn follow_moved(&mut self, named: &[(String, String)]) {
        let account = &self.account.id;
        // A recording is no title of the playlist, even if it is called like one.
        let history = self.own_history().filter(|(_, e)| !recorder::is_key(&e.key)).map(|(_, e)| (e.key.as_str(), e.title.as_str()));
        let new = data::moved(&self.playlist, account, history);
        let taken: std::collections::HashSet<String> = self.history.entries.iter().map(|e| e.key.clone()).collect();
        let mut changed = false;
        for e in &mut self.history.entries {
            if let Some(key) = new.get(&e.key).filter(|k| !taken.contains(*k)) {
                // Otherwise the old one would come back from the other devices.
                if self.sharing {
                    self.gone.0.insert(e.key.clone(), now());
                }
                (e.key, changed) = (key.clone(), true);
            }
        }
        if changed {
            self.save_history();
            if self.sharing {
                self.gone.save();
            }
        }
        let moved: Vec<(String, String)> = new.into_iter().map(|(old, key)| (old.to_string(), key.to_string())).collect();
        let Some(picks) = self.picks.0.get_mut(&self.account.id) else { return };
        let mut changed = false;
        for (old, key) in moved {
            if let Some(t) = picks.left.remove(&old) {
                (_, changed) = (picks.left.insert(key, t), true);
            }
        }
        for f in &mut picks.folders {
            let new = data::moved(&self.playlist, &self.account.id, f.titles.iter().filter(|f| !f.key.contains("/show/")).map(|f| (f.key.as_str(), f.title.as_str())));
            for t in &mut f.titles {
                if let Some(key) = new.get(&t.key) {
                    (t.key, changed) = (key.clone(), true);
                }
            }
        }
        // What belongs to a channel is kept without its name, which the earlier playlist still knew.
        let new = data::moved(&self.playlist, &self.account.id, named.iter().map(|(k, t)| (k.as_str(), t.as_str())));
        for (old, key) in &new {
            fn follow<T>(all: &mut BTreeMap<String, T>, old: &str, key: &str) {
                if let Some(v) = all.remove(old) {
                    all.insert(key.into(), v);
                }
            }
            follow(&mut picks.volumes, old, key);
            follow(&mut picks.guides, old, key);
            follow(&mut picks.shifts, old, key);
            picks.reminders.iter_mut().filter(|r| r.key == *old).for_each(|r| r.key = key.clone());
            changed = true;
        }
        let new = data::moved(&self.playlist, &self.account.id, picks.favourites.iter().filter(|f| !f.key.contains("/show/")).map(|f| (f.key.as_str(), f.title.as_str())));
        if !new.is_empty() || changed {
            for f in &mut picks.favourites {
                if let Some(key) = new.get(&f.key) {
                    f.key = key.clone();
                }
            }
            self.save_picks();
        }
        let Some(picks) = self.picks.0.get_mut(&self.account.id).filter(|p| !p.next.is_empty()) else { return };
        let new = data::moved(&self.playlist, &self.account.id, picks.next.iter().map(|f| (f.key.as_str(), f.title.as_str())));
        if !new.is_empty() {
            picks.next.iter_mut().for_each(|f| if let Some(key) = new.get(&f.key) { f.key = key.clone() });
            self.save_picks();
        }
    }

    pub fn episode_ids(&self, show: usize) -> impl Iterator<Item = String> {
        self.playlist.shows[show].episodes.iter().map(|e| shows::id(e, self.playlist.item(e.item as usize).title))
    }

    /// Call it before a newer playlist takes the place of this one: remembers the episodes of every
    /// series that has been started or is a favourite, and forgets the others.
    pub fn remember_episodes(&mut self) {
        let opened = self.opened_keys();
        let loved: HashSet<&str> = self.picks.0.get(&self.account.id).iter().flat_map(|p| &p.favourites).map(|f| f.key.as_str()).filter(|k| k.contains("/show/")).collect();
        let mut started = BTreeSet::new();
        let sought = data::Sought::new(opened.keys().map(String::as_str));
        let is_opened = |n: usize| sought.may_be(&self.playlist, n) && opened.contains_key(&self.key_of(Row::Item(n)));
        for (n, show) in self.playlist.shows.iter().enumerate() {
            if !loved.is_empty() && loved.contains(self.key_of(Row::Show(n)).as_str()) || !opened.is_empty() && show.episodes.iter().any(|e| is_opened(e.item as usize)) {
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
        let marks = self.of_mine(|p| Some(data::marks_of(p.series.keys().map(String::as_str)))).unwrap_or_default();
        for n in self.marked(&marks) {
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
        for n in self.marked(&data::marks_of(left.iter().copied())) {
            left.remove(self.key_of(Row::Show(n)).as_str());
        }
        if left.is_empty() {
            return;
        }
        // What earlier versions made of the titles doesn't change with a newer playlist, so once is enough for that.
        // Under the names of whole series they are looked for each time.
        let looked_for = data::hash(&left.iter().fold(shows::RULES.to_string(), |all, k| all + "\n" + k));
        let titles = picks.looked_for != looked_for;
        let mut new: HashMap<String, String> = HashMap::new();
        for (n, show) in self.playlist.shows.iter().enumerate() {
            let group = &self.playlist.groups[show.group].name;
            let own = show.also.iter().chain([&show.base]).map(String::as_str);
            let names: BTreeSet<&str> = show.episodes.iter().filter(|_| titles).flat_map(|e| { let t = self.playlist.item(e.item as usize).title; [shows::name(t), t] }).chain(own).collect();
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
        } else if titles {
            self.own_picks().looked_for = looked_for;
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

    /// The series that have been started and have new episodes that nobody has seen in the list yet.
    /// First those that had been watched to the last episode.
    pub fn news(&self) -> Vec<(usize, Progress)> {
        if self.news.is_empty() {
            return vec![];
        }
        let opened = self.opened_keys();
        let mut all: Vec<_> = self.news.iter().map(|n| (*n, self.progress(*n, &opened))).filter(|(n, p)| p.new > 0 && self.started(*n, &opened)).collect();
        all.sort_by_key(|(_, p)| !p.caught_up());
        all
    }

    fn started(&self, show: usize, opened: &HashMap<String, bool>) -> bool {
        !opened.is_empty() && self.playlist.shows[show].episodes.iter().any(|e| opened.contains_key(&self.key_of(Row::Item(e.item as usize))))
    }

    /// How many favourites a part of the playlist has.
    pub fn favourites_in(&self, part: Section) -> usize {
        self.favourites.iter().filter(|r| part.has(self.section_of(**r))).count() + if part.has(Section::Live) { self.followed.len() } else { 0 }
    }

    /// Whether the favourites have a place in this part, also when nothing that is followed is on now.
    pub fn has_favourites(&self, part: Section) -> bool {
        self.favourites_in(part) > 0 || part.has(Section::Live) && !self.follows().is_empty()
    }

    // What is followed by the words in its name.

    pub fn follows(&self) -> &[Follow] {
        self.picks.0.get(&self.account.id).map_or(&[], |p| &p.follows)
    }

    /// The live channels that this would find now.
    pub fn found_by(&self, follow: &Follow) -> Vec<usize> {
        self.found_by_any(std::slice::from_ref(follow))
    }

    fn found_by_any(&self, all: &[Follow]) -> Vec<usize> {
        // A category that the user has named may be hidden, but not one that waits for the PIN.
        let by_group: Vec<Vec<&Follow>> = self.playlist.groups.iter().enumerate().map(|(n, g)| match () {
            _ if g.count(Section::Live) == 0 || self.shuts(n, Section::Live) => vec![],
            _ => all.iter().filter(|f| f.is_enough() && if f.group.is_empty() { self.can_see(n, Section::Live) } else { f.group == g.name }).collect(),
        }).collect();
        if by_group.iter().all(Vec::is_empty) {
            return vec![];
        }
        self.playlist.items().enumerate().filter(|(_, i)| i.is_live() && !by_group[i.group].is_empty()).filter(|(_, i)| {
            let title = i.title.to_lowercase();
            by_group[i.group].iter().any(|f| data::has_words(&title, &f.words))
        }).map(|(n, _)| n).collect()
    }

    /// Notices which events are new. Call it when the playlist or what is followed has changed.
    fn meet_events(&mut self) {
        let file = self.account.events_file();
        if self.follows().is_empty() || self.playlist.len() == 0 {
            return;
        }
        let before: Met = crate::info::load(&file).unwrap_or_default();
        let found: Vec<(String, Vec<Follow>)> = self.found_by_any(self.follows()).into_iter()
            .map(|n| (self.playlist.item(n).title.to_string(), self.follows_of(n).into_iter().cloned().collect())).collect();
        let mut met = before.clone();
        let new = met.meet(self.follows(), &found, crate::now());
        if met != before {
            crate::info::save(&file, &met);
        }
        if self.settings.tell_events {
            self.new_events.extend(new);
        }
    }

    /// What to tell about new events that are followed, once, or nothing.
    pub fn take_events(&mut self) -> String {
        events::news(&std::mem::take(&mut self.new_events))
    }

    /// What is followed that has found this channel.
    pub fn follows_of(&self, item: usize) -> Vec<&Follow> {
        let i = self.playlist.item(item);
        if !i.is_live() {
            return vec![];
        }
        let title = i.title.to_lowercase();
        self.follows().iter().filter(|f| (f.group.is_empty() || f.group == self.playlist.groups[i.group].name) && data::has_words(&title, &f.words)).collect()
    }

    /// The words of a channel's name to choose from, without times, dates and other numbers.
    pub fn words_of(&self, item: usize) -> Vec<String> {
        let mut had = HashSet::new();
        let title = self.playlist.item(item).title;
        title.split(|c: char| !c.is_alphanumeric()).filter(|w| w.chars().count() > 1 && w.chars().any(char::is_alphabetic) && had.insert(w.to_lowercase())).map(str::to_string).collect()
    }

    /// Follows these words. Says what is wrong if that can't be.
    pub fn follow(&mut self, follow: Follow) -> Result<(), &'static str> {
        if !follow.is_enough() {
            return Err("Use at least one word with two letters or more");
        }
        if self.follows().contains(&follow) {
            return Err("You already follow that");
        }
        let all = &mut self.own_picks().follows;
        all.push(follow);
        all.sort();
        self.save_picks();
        self.arrange();
        // What it finds at once is no news.
        self.meet_events();
        Ok(())
    }

    pub fn unfollow(&mut self, follow: &Follow) {
        self.own_picks().follows.retain(|f| f != follow);
        self.save_picks();
        self.arrange();
    }

    /// Whether a favourite series has new episodes that nobody has seen in the list yet.
    pub fn favourite_news(&self) -> bool {
        self.news.iter().any(|n| self.favourites.contains(&Row::Show(*n)))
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
        let open = |n: &usize| self.is_open(Row::Item(*n));
        if forward {
            return std::iter::successors(show.after(item), |n| show.after(*n)).find(open);
        }
        let at = show.episodes.iter().position(|e| e.item as usize == item)?;
        let place = |n: usize| (show.episodes[n].season, show.episodes[n].number);
        // The first copy of the episode before it.
        let before = (0..at).rev().find(|n| place(*n) != place(at) && open(&(show.episodes[*n].item as usize)))?;
        show.episodes.iter().position(|e| (e.season, e.number) == place(before) && open(&(e.item as usize))).map(|n| show.episodes[n].item as usize)
    }

    /// What to ask about a title. An episode is asked about as its series.
    pub fn ask_of(&self, row: Row) -> Option<Ask> {
        let list = &self.playlist;
        let own = self.account.status_link().is_some();
        let (what, about) = match row {
            Row::Item(n) if list.item(n).is_live() => return None,
            Row::Item(n) => (What::Film(info::number(&self.key_of(row)).unwrap_or(0)), About::of(list, n)),
            Row::Show(n) => {
                let last = list.shows[n].episodes.last().and_then(|e| info::number(&self.key_of(Row::Item(e.item as usize)))).unwrap_or(0);
                let what = match &list.shows[n].series[..] {
                    [] => What::Series(list.shows[n].name.clone(), last),
                    known => What::Known(known.iter().map(|s| s.0).collect(), last),
                };
                (what, About::show(&list.shows[n].name))
            }
            _ => return None,
        };
        let known = !matches!(what, What::Film(0) | What::Series(_, 0));
        let about = about.filter(|_| self.settings.find_covers);
        ((own && known) || about.is_some()).then(|| {
            let looks = about.is_some() as u8 * if self.settings.tmdb_key.is_empty() { 1 } else { 2 };
            Ask { key: self.info_key(row), what, about, looks }
        })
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
        let own = format!("{id}/");
        self.gone.0.retain(|k, _| !k.starts_with(&own));
        self.schedule.remove_account(id);
        self.picks.0.remove(id);
        self.save_picks();
        self.places.retain(|k, _| !k.starts_with(&own));
        crate::store::save_places(&self.places);
        self.settings.save_after_delete();
        true
    }

    /// The series with this key, or the one that it was joined with.
    pub fn find_show(&self, key: &str) -> Option<usize> {
        let shows = &self.playlist.shows;
        let marks = data::marks_of([key].into_iter());
        let is = |n: &usize| marks.contains(&self.playlist.show_mark(&shows[*n])) && self.key_of(Row::Show(*n)) == key;
        let was = |n: &usize| shows[*n].also.iter().any(|b| data::show_key(&self.account.id, &self.playlist.groups[shows[*n].group].name, b) == key);
        (0..shows.len()).find(is).or_else(|| (0..shows.len()).find(was))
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
            Row::Aired(_) => Section::Live,
            _ => Section::All,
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
                let mut line = Line { logo: Some(i.logo.into()), title: self.name_of(n), star: Some(self.is_favourite(row)), text: group, ..Default::default() };
                if i.is_live() {
                    line.keeps = self.keeps(n) > 0;
                    return line;
                }
                match self.history.get(&self.key_of(row)) {
                    Some(e) => (line.part, line.end, line.done) = (part(e), end(e), e.seen()),
                    None if new.contains(&n) => (line.new, line.end) = (true, "New".into()),
                    None => {}
                }
                if let (View::Next, Some(s), Some(p)) = (&self.view, self.playlist.show_of(n), self.playlist.place(n)) {
                    // Episodes of many series together: the name of the series says most.
                    let name = shows::episode_name(&line.title);
                    let place = shows::place_text(p.season, p.number);
                    line.text = text(&if name.is_empty() { place } else { format!("{place}: {name}") });
                    line.title = self.playlist.shows[s].name.clone();
                    line.sub = shows::place_code(p.season, p.number);
                }
                if self.view != View::Next && line.end.is_empty() && self.is_next(n) {
                    (line.end, line.badge) = ("Watch next".into(), "Next".into());
                }
                if let View::Show(show) = self.view {
                    let number = self.playlist.shows[show].episodes.iter().find(|e| e.item as usize == n).map_or(0, |e| e.number);
                    (line.logo, line.text, line.star) = (None, None, None);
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
                let opened = opened();
                let p = self.progress(n, opened);
                let badge = match p {
                    // "1 new episode", as at the right.
                    p if p.caught_up() => p.text().unwrap_or_default(),
                    p if p.new > 0 => format!("{} new", p.new),
                    p if p.done < p.all && self.started(n, opened) => format!("{} left", p.all - p.done),
                    _ => String::new(),
                };
                let line = Line { logo: Some(self.playlist.show_logo(n).into()), title: show.name.clone(), end: self.show_note(n, opened), star: Some(self.is_favourite(row)), new: p.caught_up(), done: p.all > 0 && p.done == p.all, badge, ..Default::default() };
                if let Some((next, at)) = self.going.get(&n).filter(|_| self.view == View::Continue) {
                    // Where it goes on.
                    let (title, place) = (self.playlist.item(*next).title, self.playlist.place(*next));
                    let name = shows::place(title).map_or(title, |_| shows::episode_name(title));
                    let (go, end, part) = at.as_ref().map_or(("Next", String::new(), None), |e| ("Continue", end(e), part(e)));
                    let says = match name {
                        "" if at.is_some() => "Continue where you stopped".to_string(),
                        "" => "Next episode".into(),
                        name => format!("{go}: {name}"),
                    };
                    let sub = place.map_or(String::new(), |p| shows::place_code(p.season, p.number));
                    return Line { sub, text: text(&says), end: if end.is_empty() { line.end } else { end }, part, ..line };
                }
                Line { text: group, ..line }
            }
            Row::Season(s) => Line { title: shows::season_name(s), ..Default::default() },
            Row::Heading(name) => Line { title: name.into(), ..Default::default() },
            Row::Aired(n) => {
                let (f, time) = (&self.aired[n], now());
                let on = f.start <= time && time < f.stop;
                let end = if on { format!("until {}", when(f.stop, "%H:%M")) } else if f.stop <= time { "Is over".into() } else { day(f.start, time) };
                let item = Row::Item(f.item);
                Line { logo: Some(self.playlist.item(f.item).logo.into()), title: self.name_of(f.item), sub: f.title.clone(), end, part: on.then(|| f.part(time)), star: Some(self.is_favourite(item)), ..Default::default() }
            }
            Row::Past(n) => {
                let e = &self.history.entries[n];
                let last = format!("Last watched {}", when(e.last, "%a %d %b %Y, %H:%M"));
                Line { logo: logo(), title: e.title.clone(), end: end(e), text: text(&last), part: part(e), done: e.seen(), ..Default::default() }
            }
            Row::Rec(n) => {
                let r = &self.recordings[n];
                let past = self.history.get(&r.key);
                let running = r.how == How::Running;
                let mut facts = vec![r.name.clone(), when(r.start, "%a %d %b, %H:%M")];
                if !running {
                    facts.push(recorder::size(r.size));
                }
                match &r.how {
                    _ if !r.there() => facts.push(if crate::place::far(&r.folder) { "Network folder not available" } else { "Not available. Check that its drive is connected" }.into()),
                    How::Broken(why) => facts.push(format!("Ended too early: {why}")),
                    _ => {}
                }
                let long = length((r.length / 1000) as u32);
                Line { logo: logo(), title: self.title_of(row).into(), text: text(&facts.join("  ·  ")), end: if running { "Recording now".into() } else { past.map(end).filter(|e| !e.is_empty()).unwrap_or(long) }, part: past.and_then(part), done: past.is_some_and(Watched::seen), new: running, ..Default::default() }
            }
            Row::Plan(n) => {
                let (p, time) = (&self.plans[n], now());
                let name = if p.trial { "Test only, nothing is recorded".into() } else { p.name.clone() };
                let (end, more) = match &p.state {
                    State::Missed(why) => ("Not recorded".into(), format!("{}  ·  {why}", when(p.start, "%a %d %b, %H:%M"))),
                    State::Told(what) => ("Done".into(), what.clone()),
                    _ if p.trial => (day(p.start, time), "Turn the device off as usual, then check here".into()),
                    _ => (day(p.start, time), format!("{} to {}", when(p.start, "%a %d %b, %H:%M"), when(p.stop, "%H:%M"))),
                };
                Line { logo: logo(), title: p.title().into(), text: text(&format!("{name}  ·  {more}")), end, ..Default::default() }
            }
            Row::File(n) => {
                let f = &self.downloads.files[n];
                let place = f.path.parent().map_or(String::new(), |p| p.display().to_string());
                Line { logo: logo(), title: self.title_of(row).into(), end: if f.done { String::new() } else { "Not complete".into() }, text: text(&place), ..Default::default() }
            }
        }
    }

    pub fn can_move_favourites(&self) -> bool {
        self.view == View::Favourites && (self.part == Section::Live || self.settings.loved == order::Loved::Own) && self.only == Only::Everything && self.search.trim().is_empty()
    }

    /// Whether this row can be moved among them. What is followed comes after all of them.
    pub fn can_move(&self, row: usize) -> bool {
        self.can_move_favourites() && row < self.rows.len().saturating_sub(self.followed_here())
    }

    fn followed_here(&self) -> usize {
        if self.view == View::Favourites && self.part.has(Section::Live) { self.followed.len() } else { 0 }
    }

    /// Adds the programmes with the words searched for to what was found in the list: for each
    /// channel the one that is on or comes next. Call it after `update_rows`. With `only` nothing
    /// else stays.
    pub fn add_programmes(&mut self, guide: &Guide, now: i64, only: bool) {
        self.aired.clear();
        let wanted = self.search.trim().chars().count() > 1 && self.only == Only::Everything && !guide.is_empty();
        let mut found = if wanted { guide.next(&self.heard_on(guide), &self.search, now) } else { vec![] };
        // What is on stays in the order of the channels, with the favourites first.
        found.sort_by_key(|f| if f.start <= now { 0 } else { f.start });
        found.truncate(MOST_AIRED);
        if only {
            self.rows.clear();
        }
        let kinds = |all: &[Row]| Section::PARTS.into_iter().filter(|p| all.iter().any(|r| self.section_of(*r) == *p)).count();
        // A search in everything says what each title is, also when no programme was found.
        if found.is_empty() && (!matches!(self.view, View::All | View::Group(_)) || kinds(&self.rows) < 2) {
            return;
        }
        let on = found.partition_point(|f| f.start <= now);
        let live = |r: &Row| matches!(r, Row::Item(n) if self.playlist.item(*n).is_live());
        let (channels, rest): (Vec<Row>, Vec<Row>) = std::mem::take(&mut self.rows).into_iter().partition(live);
        let (series, movies): (Vec<Row>, Vec<Row>) = rest.into_iter().partition(|r| self.section_of(*r) == Section::Series);
        let parts = [("Channels", channels), ("On now", (0..on).map(Row::Aired).collect()), ("Coming up", (on..found.len()).map(Row::Aired).collect()), ("Movies", movies), ("Series", series)];
        self.rows = parts.into_iter().filter(|p| !p.1.is_empty()).flat_map(|(name, rows)| std::iter::once(Row::Heading(name)).chain(rows)).collect();
        self.found = vec![None; self.rows.len()];
        self.aired = found;
    }

    /// The channels of the open list whose programmes are searched. Many channels are there several
    /// times, such as in HD and in SD: one stands for all, a favourite if there is one.
    fn heard_on<'a>(&self, guide: &'a Guide) -> Vec<(usize, Tuned<'a>)> {
        let live = |r: Row| if let Row::Item(n) = r { Some(n).filter(|n| self.playlist.item(*n).is_live() && self.is_open(r)) } else { None };
        let loved: Vec<usize> = self.favourites.iter().copied().filter_map(live).collect();
        let here = self.section().has(Section::Live);
        let all: Vec<usize> = match &self.view {
            View::All if here => self.channels().collect(),
            View::Group(name) if here => self.playlist.groups.iter().position(|g| g.name == *name).map_or(vec![], |g| (0..self.playlist.len()).filter(|n| self.playlist.item(*n).group == g).map(Row::Item).filter_map(live).collect()),
            View::Own(name) if here => self.folders().iter().find(|f| f.name == *name).map_or(vec![], |f| self.find_all(&f.titles).into_iter().filter_map(live).collect()),
            View::Favourites if self.part.has(Section::Live) => loved.iter().chain(&self.followed).copied().collect(),
            _ => return vec![],
        };
        let known: HashSet<usize> = all.iter().copied().collect();
        let mut seen = HashSet::new();
        let first = loved.into_iter().filter(|n| known.contains(n));
        first.chain(all.iter().copied()).map(|n| (n, self.tune(guide, n))).filter(|(_, t)| !t.id.is_empty() && seen.insert((t.id.to_lowercase(), t.shift))).collect()
    }

    /// Makes the list for the chosen view, section, search, order and filter.
    pub fn update_rows(&mut self) {
        self.aired.clear();
        self.settle_recordings();
        if self.view == View::Recordings {
            self.recordings = self.recorder.list();
            self.plans = self.planned();
        }
        if self.view == View::Favourites && !self.followed.is_empty() {
            let mut all = std::mem::take(&mut self.followed);
            crate::events::sort(&mut all, |n| self.playlist.item(n).title.to_string(), now());
            self.followed = all;
        }
        let words = data::words(&self.search);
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
            View::All => sorted(data::filter(&self.playlist, self.section(), |g, part| self.can_see(g, part), &self.search)),
            View::Group(name) => match self.playlist.groups.iter().position(|g| g.name == *name) {
                Some(g) => {
                    // In all parts at once only what can be seen of it, unless that would be nothing.
                    let hidden = self.hides(g, self.section());
                    sorted(data::filter(&self.playlist, self.section(), |n, part| n == g && !self.shuts(g, part) && (hidden || !self.hides(g, part)), &self.search))
                }
                _ => vec![],
            },
            View::Own(name) => self.folders().iter().find(|f| f.name == *name).map(|f| self.find_all(&f.titles)).unwrap_or_default().into_iter().filter(|r| self.section().has(self.section_of(*r)) && self.is_open(*r) && data::has_words(&self.title_of(*r).to_lowercase(), &words)).collect(),
            View::Favourites => self.favourites.iter().copied().chain(self.followed.iter().map(|n| Row::Item(*n))).filter(|r| self.part.has(self.section_of(*r)) && data::has_words(&self.title_of(*r).to_lowercase(), &words)).collect(),
            View::Show(s) => {
                let show = &self.playlist.shows[*s];
                // A series can have episodes from several categories, and one of those may be locked.
                let fits = |e: &&shows::Episode| self.is_open(Row::Item(e.item as usize)) && (words.is_empty() || data::has_words(&self.playlist.item(e.item as usize).title.to_lowercase(), &words));
                let several = show.seasons().len() > 1;
                let found: Vec<&shows::Episode> = show.episodes.iter().filter(fits).collect();
                let part = |p: &[&shows::Episode]| several.then_some(Row::Season(p[0].season)).into_iter().chain(p.iter().map(|e| Row::Item(e.item as usize))).collect::<Vec<_>>();
                found.chunk_by(|a, b| a.season == b.season).flat_map(part).collect()
            }
            View::Continue => vec![],
            View::Next => self.waiting.iter().copied().filter(|r| self.section().has(self.section_of(*r)) && data::has_words(&self.title_of(*r).to_lowercase(), &words)).collect(),
            View::Recordings => {
                let fits = |r: &Row| data::has_words(&self.title_of(*r).to_lowercase(), &words);
                let coming: Vec<Row> = (0..self.plans.len()).map(Row::Plan).filter(fits).collect();
                let done: Vec<Row> = (0..self.recordings.len()).rev().map(Row::Rec).filter(fits).collect();
                // Without plans it needs no headings.
                match (coming.is_empty(), done.is_empty()) {
                    (true, _) => done,
                    (_, true) => [vec![Row::Heading("Planned")], coming].concat(),
                    _ => [vec![Row::Heading("Planned")], coming, vec![Row::Heading("Recorded")], done].concat(),
                }
            }
            // The latest first, and only what is still there.
            View::Downloads => self.downloads.files.iter().enumerate().rev().filter(|(n, f)| f.path.exists() && data::has_words(&self.title_of(Row::File(*n)).to_lowercase(), &words)).map(|(n, _)| Row::File(n)).collect(),
        };
        if self.sortable() || self.view == View::Favourites {
            if self.only != Only::Everything {
                let watched = self.own_history().map(|(_, e)| e.key.as_str()).collect();
                let seen = self.opened_keys();
                self.rows = self.rows.iter().copied().filter(|r| self.passes(*r, &watched, &seen)).collect();
            }
            match self.view {
                View::Favourites if self.part == Section::Live => {}
                View::Favourites => self.sort_loved(),
                _ => self.sort_rows(),
            }
        }
        self.found.clear();
        if self.view == View::Continue {
            return self.find_begun(&words);
        }
        if matches!(self.view, View::Downloads | View::Recordings) {
            // One pass over the playlist, instead of a search per row.
            let mut keys: HashMap<&str, Vec<usize>> = HashMap::new();
            for (row, r) in self.rows.iter().enumerate() {
                match r {
                    Row::File(n) => keys.entry(&self.downloads.files[*n].key).or_default().push(row),
                    Row::Rec(n) => keys.entry(&self.recordings[*n].channel).or_default().push(row),
                    Row::Plan(n) => keys.entry(&self.plans[*n].channel).or_default().push(row),
                    _ => {}
                }
            }
            let mut found = vec![None; self.rows.len()];
            let sought = data::Sought::new(keys.keys().copied());
            for (n, i) in self.playlist.items().enumerate().filter(|(n, _)| sought.may_be(&self.playlist, *n)) {
                for row in keys.get(data::key(&self.account.id, i.url).as_str()).into_iter().flatten() {
                    found[*row] = Some(n);
                }
            }
            self.found = found;
            if self.closed() {
                let key = |r: &Row| match r {
                    Row::File(n) => &*self.downloads.files[*n].key,
                    Row::Rec(n) => &*self.recordings[*n].channel,
                    Row::Plan(n) => &*self.plans[*n].channel,
                    _ => "",
                };
                let open: Vec<bool> = self.rows.iter().zip(&self.found).map(|(r, f)| f.map_or_else(|| !self.has_locks(key(r)), |n| self.is_open(Row::Item(n)))).collect();
                let (mut a, mut b) = (open.iter(), open.iter());
                self.rows.retain(|_| *a.next().unwrap_or(&true));
                self.found.retain(|_| *b.next().unwrap_or(&true));
            }
        }
    }

    /// Where something that was watched belongs. `item` is what it is in the playlist, if it is there.
    /// A programme of the past goes on like a film, so it stands with those, if there are any.
    fn kind_of(&self, e: &Watched, item: Option<usize>) -> Section {
        match item {
            Some(i) => self.playlist.item(i).section,
            None if e.live => Section::Live,
            None if crate::past::read_key(&e.key).is_some() => if self.playlist.groups.iter().any(|g| g.count(Section::Movies) > 0) { Section::Movies } else { Section::Live },
            None if e.key.split('/').nth(1) == Some("series") => Section::Series,
            None => Section::Movies,
        }
    }

    /// Shows what was watched in the part of the playlist that is open, or its favourites.
    pub fn show(&mut self, view: View) {
        match view {
            View::Continue => self.begun = self.section(),
            View::Favourites => self.part = self.section(),
            _ => {}
        }
        self.view = view;
    }

    /// Remembers what is open in this part of the playlist, and the title that is chosen there.
    pub fn note_place(&mut self, view: &View, key: &str) {
        let section = self.section();
        // Private mode leaves no trace of what was opened.
        if self.private || self.playlist.len() == 0 || section == Section::All || matches!(view, View::Show(_) | View::Downloads | View::Recordings) {
            return;
        }
        let name = format!("{}/{}", self.account.id, section as usize);
        let now = (view.clone(), key.to_string());
        if self.places.get(&name) != Some(&now) {
            self.places.insert(name, now);
            crate::store::save_places(&self.places);
        }
    }

    /// Opens this part where it was left, as far as that is still there. Returns the key of the title.
    pub fn take_place(&mut self) -> String {
        let section = self.section();
        let (view, key) = self.places.get(&format!("{}/{}", self.account.id, section as usize)).cloned().unwrap_or_default();
        let there = match &view {
            // One that waits for the PIN would ask for it each time.
            View::Group(name) => self.playlist.groups.iter().position(|g| g.name == *name).is_some_and(|g| self.playlist.groups[g].count(section) > 0 && self.can_see(g, section)),
            View::Own(name) => self.has_folder(name, section),
            View::Favourites => self.has_favourites(section),
            View::Continue => section != Section::Live || self.settings.recent,
            View::Next => self.next_in(section) > 0,
            _ => true,
        };
        self.show(if there { view } else { View::All });
        key
    }

    /// What was watched, the latest first. A series is there once, whichever of its episodes was the
    /// last. Before all others come series that had been watched to the end and now go on.
    fn find_begun(&mut self, words: &[String]) {
        self.going.clear();
        let keys: HashMap<&str, usize> = self.own_history().filter(|(_, e)| !e.marked()).map(|(n, e)| (e.key.as_str(), n)).collect();
        let mut items = HashMap::new();
        // The channels of programmes of the past that may be shown while the PIN is missing.
        let closed = self.closed();
        let past: HashSet<String> = if closed { keys.keys().filter_map(|k| past::read_key(k)).map(|k| k.0).collect() } else { HashSet::new() };
        let mut open = HashSet::new();
        if !keys.is_empty() {
            let sought = data::Sought::new(keys.keys().copied().chain(past.iter().map(String::as_str)));
            for (n, i) in self.playlist.items().enumerate().filter(|(n, _)| sought.may_be(&self.playlist, *n)) {
                let key = data::key(&self.account.id, i.url);
                if let Some(e) = keys.get(key.as_str()) {
                    items.insert(*e, n);
                }
                if past.contains(&key) && self.is_open(Row::Item(n)) {
                    open.insert(key);
                }
            }
        }
        let left = |key: &str, last: i64| self.of_mine(|p| p.left.get(key).copied()).is_some_and(|t| t >= last);
        let (mut rows, mut found, mut going, mut met) = (vec![], vec![], HashMap::new(), HashSet::new());
        let mut add = |s: usize, last: i64, rows: &mut Vec<Row>, found: &mut Vec<Option<usize>>| {
            let row = Row::Show(s);
            if met.contains(&s) || !self.is_open(row) || !data::has_words(&self.title_of(row).to_lowercase(), words) || left(&self.key_of(row), last) {
                return;
            }
            met.insert(s);
            if let Some(next) = self.next_up(s).0 {
                let at = self.history.get(&self.key_of(Row::Item(next))).cloned();
                if !at.as_ref().is_some_and(Watched::seen) {
                    going.insert(s, (next, at.filter(|e| e.resume().is_some())));
                }
            }
            rows.push(row);
            found.push(None);
        };
        let known = if self.begun.has(Section::Series) { self.known_news() } else { HashSet::new() };
        if !known.is_empty() {
            let opened = self.opened_keys();
            let last = |s: usize| self.playlist.shows[s].episodes.iter().filter_map(|e| self.history.get(&self.key_of(Row::Item(e.item as usize)))).map(|e| e.last).max().unwrap_or(0);
            // Also one that was only marked by hand. Nothing else would bring it here.
            let marked = |s: usize| self.news.contains(&s) && self.started(s, &opened) && self.playlist.shows[s].episodes.iter().all(|e| self.history.get(&self.key_of(Row::Item(e.item as usize))).is_none_or(Watched::marked));
            let goes_on = |s: &usize| known.contains(self.key_of(Row::Show(*s)).as_str()) && (self.progress(*s, &opened).caught_up() || marked(*s));
            let mut news: Vec<(i64, usize)> = (0..self.playlist.shows.len()).filter(goes_on).map(|s| (last(s), s)).collect();
            news.sort_by_key(|(last, _)| std::cmp::Reverse(*last));
            // One that was taken away comes back with an episode that came after that.
            news.into_iter().for_each(|(last, s)| add(s, if self.news.contains(&s) { i64::MAX } else { last }, &mut rows, &mut found));
        }
        // Episodes that the provider has no more, by the name of their series.
        let mut gone = HashSet::new();
        // Recordings have a place of their own, which tells how far they were watched.
        for (n, e) in self.own_history().filter(|(_, e)| !e.marked() && !recorder::is_key(&e.key)) {
            let item = items.get(&n).copied();
            let show = item.and_then(|i| self.playlist.show_of(i));
            let (row, section) = match (show, item) {
                (Some(s), _) => (Row::Show(s), Section::Series),
                (_, Some(i)) if e.live => (Row::Item(i), Section::Live),
                _ if e.live => continue,
                (_, i) => (Row::Past(n), self.kind_of(e, i)),
            };
            let wanted = match self.begun {
                Section::All => !e.live,
                part => part == section,
            };
            if !wanted {
                continue;
            }
            if let Some(s) = show {
                add(s, e.last, &mut rows, &mut found);
                continue;
            }
            let shut = closed && match (item, past::read_key(&e.key)) {
                (Some(i), _) => !self.is_open(Row::Item(i)),
                (_, Some((channel, ..))) => !open.contains(&channel),
                _ => self.has_locks(&e.key),
            };
            if shut || !data::has_words(&e.title.to_lowercase(), words) || left(&self.key_of(row), e.last) {
                continue;
            }
            // Only looked into, so there is nothing to go on with.
            if !e.live && e.resume().is_none() && !e.ever_seen() {
                continue;
            }
            if item.is_none() && section == Section::Series && !gone.insert(shows::name(&e.title).to_lowercase()) {
                continue;
            }
            rows.push(row);
            found.push(item);
        }
        (self.rows, self.found, self.going) = (rows, found, going);
    }

    /// Takes a film or series away from Continue. How far it was watched stays known.
    pub fn leave(&mut self, key: &str) {
        // Its new episodes are known then, and only later ones bring it back.
        if let Some(show) = self.news.iter().copied().find(|s| self.key_of(Row::Show(*s)) == key) {
            let all: Vec<usize> = self.playlist.shows[show].episodes.iter().map(|e| e.item as usize).collect();
            self.saw(show, &all);
        }
        self.own_picks().left.insert(key.into(), now());
        self.save_picks();
    }

    /// The same for whatever a key of the history stands for: a title, a programme of the past, or a recording.
    /// What is no longer in the playlist can't be told apart, so it waits for the PIN too if that playlist has locks.
    pub fn is_key_open(&self, key: &str) -> bool {
        if !self.closed() {
            return true;
        }
        let of = past::read_key(key).map(|k| k.0).or_else(|| self.recorder.get(key).map(|r| r.channel)).unwrap_or_else(|| key.to_string());
        self.find(&of).map_or_else(|| !self.has_locks(&of), |n| self.is_open(Row::Item(n)))
    }
    /// Whether the playlist that a key belongs to has locked categories. Without one it could be any.
    fn has_locks(&self, key: &str) -> bool {
        if key.is_empty() {
            return self.picks.0.values().any(|p| !p.locked.is_empty());
        }
        self.picks.0.get(key.split('/').next().unwrap_or_default()).is_some_and(|p| !p.locked.is_empty())
    }

    /// Whether a title may be shown and played without the PIN. Everything that plays asks this.
    pub fn is_open(&self, row: Row) -> bool {
        match row {
            Row::Item(n) => !self.shuts(self.playlist.item(n).group, self.playlist.item(n).section),
            Row::Show(n) => !self.shuts(self.playlist.shows[n].group, Section::Series),
            _ => true,
        }
    }

    /// Favourite episodes from earlier versions become their series: that is what a star means.
    fn favour_whole_series(&mut self) {
        let Some(picks) = self.picks.0.get(&self.account.id) else { return };
        let episodes: Vec<Favourite> = picks.favourites.iter().filter(|f| !["/show/", "/live/", "/movie/"].iter().any(|k| f.key.contains(k))).cloned().collect();
        let mut series: HashMap<String, (String, String)> = HashMap::new();
        for row in self.find_all(&episodes) {
            let whole = self.whole(row);
            if whole != row {
                series.insert(self.key_of(row), (self.key_of(whole), self.title_of(whole).to_string()));
            }
        }
        if series.is_empty() {
            return;
        }
        let picks = self.own_picks();
        for f in &mut picks.favourites {
            if let Some((key, title)) = series.remove(&f.key) {
                (f.key, f.title) = (key, title);
            }
        }
        let mut had = HashSet::new();
        picks.favourites.retain(|f| had.insert(f.key.clone()));
        self.save_picks();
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
        self.favour_whole_series();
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
        let marks = |names, parts| all.iter().map(|g| {
            let on = Section::PARTS.map(|p| is_in(names, parts, &g.name, p));
            let mut there = Section::PARTS.into_iter().filter(|p| g.count(*p) > 0).peekable();
            [on[0], on[1], on[2], there.peek().is_some() && there.all(|p| on[p as usize])]
        }).collect();
        (self.hidden, self.locked) = (marks(&picks.hidden, &picks.hidden_in), marks(&picks.locked, &picks.locked_in));
        // Not even their number tells about those that wait for the PIN.
        let favourites: Vec<Row> = self.find_all(&picks.favourites).into_iter().filter(|r| self.is_open(*r)).collect();
        let waiting: Vec<Row> = self.find_all(&picks.next).into_iter().filter(|r| self.is_open(*r)).collect();
        let known: HashSet<Row> = favourites.iter().copied().collect();
        let followed = self.found_by_any(&picks.follows).into_iter().filter(|n| !known.contains(&Row::Item(*n))).collect();
        (self.followed, self.waiting) = (followed, waiting);
        self.numbered = self.playlist.items().take(200).any(|i| order::number(i.url).is_some());
        self.favourites = favourites;
    }
}

/// More programmes than that nobody looks through.
const MOST_AIRED: usize = 500;

/// When something comes: the time, and the day if it is not today.
pub fn day(start: i64, now: i64) -> String {
    let date = |t: i64| when(t, "%F");
    let format = if date(start) == date(now) { "%H:%M" } else if date(start) == date(now + 86_400) { "Tomorrow %H:%M" } else if start < now + 6 * 86_400 { "%a %H:%M" } else { "%a %d %b %H:%M" };
    when(start, format)
}

/// The start of the hour, where the user is: not everywhere is the difference to UTC in whole hours.
fn hour_of(time: i64) -> i64 {
    let hour = time - time.rem_euclid(60);
    hour - when(hour, "%M").parse::<i64>().unwrap_or(0) * 60
}
/// The days that a recording can be planned for, each with its first hour.
pub fn coming_days(now: i64) -> Vec<(String, i64)> {
    let first = hour_of(now);
    let mut all: Vec<(String, i64, String)> = vec![];
    // Hour by hour, because some days have 23 or 25.
    for t in (0..14 * 24).map(|h| first + h * 3600) {
        let date = when(t, "%F");
        if all.last().is_none_or(|l| l.2 != date) {
            let name = match all.len() { 0 => "Today".into(), 1 => "Tomorrow".into(), _ => when(t, "%A %d %B") };
            all.push((name, t, date));
        }
    }
    all.into_iter().map(|(name, t, _)| (name, t)).collect()
}
/// The hours of a day from this one.
pub fn hours_from(first: i64) -> Vec<(String, i64)> {
    let date = when(first, "%F");
    (0..25).map(|h| first + h * 3600).take_while(|t| when(*t, "%F") == date).map(|t| (when(t, "%H:00"), t)).collect()
}
/// Every five minutes of an hour, without those that are over.
pub fn minutes_from(hour: i64, now: i64) -> Vec<(String, i64)> {
    (0..12).map(|m| hour + m * 300).filter(|t| *t > now).map(|t| (when(t, "%H:%M"), t)).collect()
}
/// How long it can be, in minutes.
pub const LENGTHS: [i64; 11] = [15, 30, 45, 60, 90, 120, 150, 180, 240, 300, 480];

/// When the provider added a title, or nothing if it does not tell.
pub fn added(time: i64) -> String {
    if time > 0 { when(time, "%d %b %Y") } else { String::new() }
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
    if minutes > 0 { format!("{} left", length(minutes as u32 * 60)) } else { "0 min left".into() }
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

/// "1 channel", "1,284 channels"
pub fn counted(n: usize, one: &str) -> String {
    match (n, one) {
        (1, _) => format!("1 {one}"),
        (_, "series") => format!("{} series", count(n)),
        _ => format!("{} {one}s", count(n)),
    }
}
