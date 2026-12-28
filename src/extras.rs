//! What happens around playback: marking titles as watched, the next episode by itself, the sleep
//! timer, and going back to the last channel.
use crate::look::{self, Look};
use crate::player_page::Playing;
use crate::vlc::{State, Status};
use crate::shows::{self, Progress};
use crate::{Act, App, Row, View, data};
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
        self.keep_selection(|app| app.lib.mark(&items, watched));
        if !watched {
            self.forget_heard();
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
        if covered || !self.lib.news.contains(&show) || self.extras.active.is_none_or(|t| t.elapsed() > PRESENT) {
            return self.extras.looked.clear();
        }
        let key = self.key_of(Row::Show(show));
        let ids: BTreeSet<String> = self.playlist.shows[show].episodes.iter().filter(|e| on_screen.contains(&(e.item as usize))).map(|e| shows::id(e, self.playlist.item(e.item as usize).title)).collect();
        let Some(known) = self.lib.picks.0.get_mut(&self.lib.account.id).and_then(|p| p.series.get_mut(&key)) else { return };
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
                self.lib.news.retain(|n| *n != show);
            }
            self.save_picks();
        }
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
