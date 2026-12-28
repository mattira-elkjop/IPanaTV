//! What happens around playback: marking titles as watched, the next episode by itself, the sleep
//! timer, and going back to the last channel.
use crate::look::{self, Look};
use crate::player_page::Playing;
use crate::vlc::{State, Status};
use crate::shows::{self, Progress};
use crate::store::Known;
use crate::{Act, App, Row, View, data, now};
use eframe::egui::{self, Ui};
use std::collections::{BTreeSet, HashMap};
use std::time::{Duration, Instant};

/// Seconds before the next episode starts, for a chance to stop it.
const PAUSE: u64 = 8;
/// So many episodes start by themselves before the app asks if anyone is still there. Otherwise a
/// night's sleep would mark a whole season as watched.
const ALONE: u32 = 3;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Sleep {
    At(Instant),
    /// When the film or episode that is playing ends.
    End,
}

#[derive(Default)]
pub struct Extras {
    /// Series in this playlist with new episodes that nobody has seen in the list yet.
    pub news: Vec<usize>,
    /// Episodes that are on screen in the open series.
    pub on_screen: Vec<usize>,
    /// Since when the new ones among them have been there.
    looked: HashMap<String, Instant>,
    /// When somebody last used the mouse or the keyboard.
    active: Option<Instant>,
    pub sleep: Option<Sleep>,
    next_at: Option<Instant>,
    alone: u32,
    /// The channel that is playing, or played last, and the one before it.
    channels: [String; 2],
}

const ORANGE: egui::Color32 = egui::Color32::from_rgb(214, 96, 0);
/// An episode must be on screen this long before it counts as seen in the list.
const LOOK: Duration = Duration::from_secs(1);
/// Without the mouse or keyboard for this long, there may be nobody looking.
const PRESENT: Duration = Duration::from_secs(10);

/// Follow-up when a film or episode has ended.
#[derive(PartialEq, Debug)]
pub enum After {
    Nothing,
    Stop,
    Ask,
    Wait,
}

pub fn after(sleep: Option<Sleep>, wanted: bool, has_next: bool, alone: u32) -> After {
    match (sleep, wanted && has_next) {
        (Some(Sleep::End), _) => After::Stop,
        (_, false) => After::Nothing,
        _ if alone >= ALONE => After::Ask,
        _ => After::Wait,
    }
}

impl Extras {
    /// A channel starts. Returns nothing, only remembers it.
    pub fn channel(&mut self, key: &str) {
        if self.channels[0] != key {
            self.channels = [key.to_string(), std::mem::take(&mut self.channels[0])];
        }
    }
    pub fn last_channel(&self) -> Option<&str> {
        Some(self.channels[1].as_str()).filter(|k| !k.is_empty())
    }
}

fn has_ended(p: &Playing, s: &Status) -> bool {
    s.id == p.id && s.state == State::Ended && !p.live && p.length > 0 && p.position >= p.length / 100 * 95
}

impl App {
    /// Call once per frame while something is open in the player.
    pub(crate) fn after_the_end(&mut self, s: &Status) {
        if self.ctx.input(|i| i.pointer.delta() != egui::Vec2::ZERO || i.pointer.any_down() || i.events.iter().any(|e| matches!(e, egui::Event::Key { .. }))) {
            self.extras.alone = 0;
        }
        if let Some(Sleep::At(t)) = self.extras.sleep
            && Instant::now() >= t
        {
            self.extras.sleep = None;
            self.close_player();
            self.status = "Stopped by the sleep timer. Your place is kept.".into();
            return;
        }
        if !self.playing.as_ref().is_some_and(|p| has_ended(p, s)) {
            self.extras.next_at = None;
            return;
        }
        let has_next = self.next_episode().is_some();
        match after(self.extras.sleep, self.settings.next_episode, has_next, self.extras.alone) {
            After::Nothing => {}
            After::Stop => {
                self.extras.sleep = None;
                self.close_player();
                self.status = "Stopped by the sleep timer at the end.".into();
            }
            After::Ask => {
                self.extras.next_at = None;
                if let Some(p) = &mut self.playing {
                    p.message = Some("Still watching? Move the mouse to go on with the next episode.".into());
                }
            }
            After::Wait => {
                let at = *self.extras.next_at.get_or_insert_with(|| Instant::now() + Duration::from_secs(PAUSE));
                let left = at.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    self.extras.next_at = None;
                    self.extras.alone += 1;
                    self.play_next_episode();
                } else if let Some(p) = &mut self.playing {
                    p.message = Some(format!("The next episode starts in {} s.", left.as_secs() + 1));
                }
            }
        }
    }

    /// "Stops in 40 s", shortly before the sleep timer ends playback.
    pub(crate) fn sleep_notice(&self) -> Option<String> {
        let Some(Sleep::At(t)) = self.extras.sleep else { return None };
        let left = t.saturating_duration_since(Instant::now()).as_secs();
        (left < 60).then(|| format!("The sleep timer stops this in {} s", left + 1))
    }

    /// The rows with the sleep timer and the next episode, below the subtitles and sound.
    pub(crate) fn extra_rows(&mut self, ui: &mut Ui, look: &Look, live: bool) {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
            look::label(ui, "Sleep timer", Some(80.0), 30.0);
            let sleep = &mut self.extras.sleep;
            if look::chip(ui, look, "Off", sleep.is_none()).clicked() {
                *sleep = None;
            }
            for minutes in [15, 30, 60, 90] {
                if look::small_button(ui, look, &format!("{minutes} min")).clicked() {
                    *sleep = Some(Sleep::At(Instant::now() + Duration::from_secs(minutes * 60)));
                }
            }
            if !live && look::chip(ui, look, "When this ends", *sleep == Some(Sleep::End)).clicked() {
                *sleep = Some(Sleep::End);
            }
            if let Some(Sleep::At(t)) = *sleep {
                look::label(ui, &format!("Stops in {}", data::clock(t.saturating_duration_since(Instant::now()).as_millis() as i64)), None, 30.0);
            }
        });
        if self.next_episode().is_some() && ui.checkbox(&mut self.settings.next_episode, "Play the next episode by itself").changed() {
            self.settings.save();
        }
    }

    /// Switches between the two channels watched last.
    pub(crate) fn play_last_channel(&mut self) {
        let Some(n) = self.extras.last_channel().and_then(|k| self.find(k)) else {
            self.status = "There is no earlier channel to go back to.".into();
            return;
        };
        if let Some(row) = self.rows.iter().position(|r| *r == Row::Item(n)) {
            (self.selected, self.scroll_to) = (Some(row), Some(row));
        }
        self.play_item(n, crate::player_page::Start::Resume);
    }

    /// Marks playlist items as watched, or forgets that they were.
    pub(crate) fn mark(&mut self, items: Vec<usize>, watched: bool) {
        let titles: Vec<(String, String)> = items.into_iter().map(|n| (self.key_of(Row::Item(n)), self.title_of(Row::Item(n)).to_string())).collect();
        self.keep_selection(|app| if watched { app.history.mark(&titles, now()) } else { app.history.unmark(&titles) });
        if watched {
            self.save_history();
        } else {
            self.save_history_after_delete();
        }
    }

    fn episode_ids(&self, show: usize) -> impl Iterator<Item = String> {
        self.playlist.shows[show].episodes.iter().map(|e| shows::id(e, self.playlist.item(e.item as usize).title))
    }

    /// Call it before a newer playlist takes the place of this one: remembers the episodes of every
    /// series that has been started, and forgets series that are no longer in the history.
    pub(crate) fn remember_episodes(&mut self) {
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
    pub(crate) fn find_new_episodes(&mut self, regrouped: bool) {
        self.extras.news.clear();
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
                self.extras.news.push(n);
            }
        }
        if changed {
            self.save_picks();
        }
    }

    /// Favourite and started shows that were saved under another key: by an earlier version, or before
    /// shows were joined.
    pub(crate) fn follow_renamed_shows(&mut self) {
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

    /// Takes the mark from new episodes that somebody has had before their eyes: on screen for a
    /// moment, with someone at the computer. Several people may share the app, so nothing less counts.
    pub(crate) fn look_at_episodes(&mut self, ctx: &egui::Context, covered: bool) {
        let on_screen = std::mem::take(&mut self.extras.on_screen);
        if ctx.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::PointerMoved(_) | egui::Event::PointerButton { .. } | egui::Event::MouseWheel { .. } | egui::Event::Key { .. } | egui::Event::Text(_)))) {
            self.extras.active = Some(Instant::now());
        }
        let View::Show(show) = self.view else { return self.extras.looked.clear() };
        if covered || !self.extras.news.contains(&show) || self.extras.active.is_none_or(|t| t.elapsed() > PRESENT) {
            return self.extras.looked.clear();
        }
        let key = self.key_of(Row::Show(show));
        let ids: BTreeSet<String> = self.playlist.shows[show].episodes.iter().filter(|e| on_screen.contains(&(e.item as usize))).map(|e| shows::id(e, self.playlist.item(e.item as usize).title)).collect();
        let Some(known) = self.picks.0.get_mut(&self.account.id).and_then(|p| p.series.get_mut(&key)) else { return };
        let looked = &mut self.extras.looked;
        looked.retain(|id, _| ids.contains(id));
        for id in ids.into_iter().filter(|id| known.unseen.contains(id)) {
            looked.entry(id).or_insert_with(Instant::now);
        }
        let before = known.unseen.len();
        known.unseen.retain(|id| looked.get(id).is_none_or(|t| t.elapsed() < LOOK));
        let (left, changed) = (known.unseen.len(), known.unseen.len() != before);
        looked.retain(|id, _| known.unseen.contains(id));
        if !looked.is_empty() {
            ctx.request_repaint_after(LOOK / 4);
        }
        if changed {
            if left == 0 {
                self.extras.news.retain(|n| *n != show);
            }
            self.save_picks();
        }
    }

    fn known(&self, show: usize) -> Option<&Known> {
        self.picks.0.get(&self.account.id).filter(|p| !p.series.is_empty())?.series.get(&self.key_of(Row::Show(show)))
    }

    /// Episodes of the open series that came with a refresh and have not been played.
    pub(crate) fn new_items(&self) -> Vec<usize> {
        let View::Show(show) = self.view else { return vec![] };
        let Some(known) = self.known(show).filter(|k| !k.new.is_empty()) else { return vec![] };
        let new = |n: usize, e: &shows::Episode| known.new.contains(&shows::id(e, self.playlist.item(n).title)) && self.history.get(&self.key_of(Row::Item(n))).is_none();
        self.playlist.shows[show].episodes.iter().filter(|e| new(e.item as usize, e)).map(|e| e.item as usize).collect()
    }

    /// Seasons with an episode that nobody has seen in the list yet.
    pub(crate) fn seasons_with_news(&self, show: usize) -> Vec<u16> {
        let Some(known) = self.known(show).filter(|k| !k.unseen.is_empty()) else { return vec![] };
        self.playlist.shows[show].episodes.iter().filter(|e| known.unseen.contains(&shows::id(e, self.playlist.item(e.item as usize).title))).map(|e| e.season).collect()
    }

    /// Keys of everything in this playlist that has been opened, and whether it was watched to its
    /// end at some time. Collect them once for a whole list.
    pub(crate) fn opened_keys(&self) -> HashMap<String, bool> {
        self.own_history().filter(|(_, e)| !e.live).map(|(_, e)| (e.key.clone(), e.ever_seen())).collect()
    }

    /// How far each season of a series has been watched.
    pub(crate) fn progress_by_season(&self, show: usize) -> Vec<(u16, Progress)> {
        let opened = self.opened_keys();
        shows::progress_by_season(&self.playlist.shows[show], |n| opened.get(&self.key_of(Row::Item(n))).copied(), |_| false)
    }

    pub(crate) fn progress(&self, show: usize, opened: &HashMap<String, bool>) -> Progress {
        if opened.is_empty() {
            return Progress::default();
        }
        let known = self.known(show).filter(|k| !k.new.is_empty());
        let new = |e: &shows::Episode| known.is_some_and(|k| k.new.contains(&shows::id(e, self.playlist.item(e.item as usize).title)));
        shows::progress(&self.playlist.shows[show], |n| opened.get(&self.key_of(Row::Item(n))).copied(), new)
    }

    /// What the lists say about a series: how far it has been watched, or else its size.
    pub(crate) fn show_note(&self, show: usize, opened: &HashMap<String, bool>) -> String {
        self.progress(show, opened).text().unwrap_or_else(|| self.playlist.shows[show].size())
    }

    /// The series with new episodes that nobody has seen in the list yet. First those that had been
    /// watched to the last episode.
    pub(crate) fn news(&self) -> Vec<(usize, Progress)> {
        if self.extras.news.is_empty() {
            return vec![];
        }
        let opened = self.opened_keys();
        let mut all: Vec<_> = self.extras.news.iter().map(|n| (*n, self.progress(*n, &opened))).filter(|(_, p)| p.new > 0).collect();
        all.sort_by_key(|(_, p)| !p.caught_up());
        all
    }

    /// Small marks on the button of the watch history: a full one for series that had been watched
    /// completely and go on, and a hollow one for series that are only started.
    pub(crate) fn news_badge(&self, ui: &Ui, button: &egui::Response, news: &[(usize, Progress)]) {
        let mut right = button.rect.right() - 6.0;
        for caught_up in [false, true] {
            let count = news.iter().filter(|(_, p)| p.caught_up() == caught_up).count();
            if count == 0 {
                continue;
            }
            right = badge(ui.painter(), egui::pos2(right, button.rect.center().y), &count.to_string(), caught_up) - 4.0;
        }
    }

    /// The same series by name, above the watch history.
    pub(crate) fn news_bar(&self, ui: &mut Ui, acts: &mut Vec<Act>) {
        let news = self.news();
        if news.is_empty() {
            return;
        }
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
            look::label(ui, "New episodes", None, 28.0);
            for (n, p) in news {
                let tip = if p.caught_up() { "You had watched every episode of this series, and now it goes on" } else { "You have started this series" };
                let name = format!("      {}: {} new", self.playlist.shows[n].name, p.new);
                let button = look::small_button(ui, &self.look, &name).on_hover_text(tip);
                let at = button.rect.left_center() + egui::vec2(24.0, 0.0);
                badge(ui.painter(), at, "", p.caught_up());
                if button.clicked() {
                    acts.push(Act::Open(n));
                }
            }
        });
    }

    /// The part of the right-click menu about what has been watched.
    pub(crate) fn watched_menu(&self, ui: &mut Ui, row: Row, item: Option<usize>, acts: &mut Vec<Act>) {
        let seen = |n: usize| self.history.get(&self.key_of(Row::Item(n))).is_some_and(|e| e.seen());
        let mut choice = |ui: &mut Ui, name: String, items: Vec<usize>, watched: bool| {
            if ui.button(name).clicked() {
                acts.push(Act::Mark(items, watched));
            }
        };
        let (show, item) = match row {
            Row::Show(n) => (Some(n), None),
            _ => (item.and_then(|n| self.playlist.show_of(n)), item),
        };
        if let Some(n) = item.filter(|n| !self.playlist.item(*n).is_live()) {
            let done = seen(n);
            choice(ui, if done { "Mark as not watched" } else { "Mark as watched" }.into(), vec![n], !done);
        }
        let Some(show) = show.map(|n| &self.playlist.shows[n]) else { return };
        let some = |fits: &dyn Fn(&crate::shows::Episode) -> bool| -> Vec<usize> { show.episodes.iter().filter(|e| fits(e)).map(|e| e.item as usize).collect() };
        let now = item.and_then(|n| show.episodes.iter().find(|e| e.item as usize == n));
        // In a menu of its own, because a slip here would change many titles at once.
        ui.menu_button("Whole series and seasons", |ui| {
            if let Some(now) = now {
                choice(ui, "This and all before it: watched".into(), some(&|e| (e.season, e.number) <= (now.season, now.number)), true);
                choice(ui, format!("Season {}: watched", now.season), some(&|e| e.season == now.season), true);
                choice(ui, format!("Season {}: not watched", now.season), some(&|e| e.season == now.season), false);
            }
            choice(ui, "Whole series: watched".into(), some(&|_| true), true);
            choice(ui, "Whole series: not watched".into(), some(&|_| true), false);
        });
    }
}

/// A small dot in the corner of something with news.
pub fn dot(ui: &Ui, rect: egui::Rect) {
    ui.painter().circle_filled(rect.right_top() + egui::vec2(-5.0, 5.0), 3.5, ORANGE);
}

/// A round mark that ends at `right`. Returns where it begins.
fn badge(painter: &egui::Painter, right: egui::Pos2, text: &str, full: bool) -> f32 {
    let color = if full { egui::Color32::WHITE } else { ORANGE };
    let text = painter.layout_no_wrap(text.into(), egui::FontId::proportional(11.0), color);
    let height = if text.text().is_empty() { 10.0 } else { 16.0 };
    let size = egui::vec2((text.size().x + 9.0).max(height), height);
    let rect = egui::Rect::from_min_size(right - egui::vec2(size.x, size.y / 2.0), size);
    if full {
        painter.rect_filled(rect, height / 2.0, ORANGE);
    } else {
        painter.rect_stroke(rect, height / 2.0, egui::Stroke::new(1.5, ORANGE), egui::StrokeKind::Inside);
    }
    painter.galley(rect.center() - text.size() / 2.0, text, color);
    rect.left()
}
