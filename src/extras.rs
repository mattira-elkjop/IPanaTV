//! What happens around playback: marking titles as watched, the next episode by itself, the sleep
//! timer, and going back to the last channel.
use crate::player_page::Playing;
use crate::vlc::{State, Status};
use crate::{Act, App, Row, data, now};
use eframe::egui::{self, Ui};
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
    pub sleep: Option<Sleep>,
    next_at: Option<Instant>,
    alone: u32,
    /// The channel that is playing, or played last, and the one before it.
    channels: [String; 2],
}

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
    pub(crate) fn extra_rows(&mut self, ui: &mut Ui, live: bool) {
        ui.horizontal_wrapped(|ui| {
            ui.weak("Sleep timer");
            let sleep = &mut self.extras.sleep;
            if ui.selectable_label(sleep.is_none(), "Off").clicked() {
                *sleep = None;
            }
            for minutes in [15, 30, 60, 90] {
                if ui.button(format!("{minutes} min")).clicked() {
                    *sleep = Some(Sleep::At(Instant::now() + Duration::from_secs(minutes * 60)));
                }
            }
            if !live && ui.selectable_label(*sleep == Some(Sleep::End), "When this ends").clicked() {
                *sleep = Some(Sleep::End);
            }
            if let Some(Sleep::At(t)) = *sleep {
                ui.weak(format!("Stops in {}", data::clock(t.saturating_duration_since(Instant::now()).as_millis() as i64)));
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
        if watched { self.save_history() } else { self.save_history_after_delete() }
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
