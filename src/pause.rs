//! Pausing and rewinding live channels: what the player does with what the core keeps of them.
use crate::look;
use crate::player_page::Playing;
use crate::settings::{note, title};
use crate::vlc::{Command, State, Status};
use crate::{App, media};
use eframe::egui::{Label, Ui};
use ipanatv_core::rewind::{self, Mode, Now, Rewind};
use ipanatv_core::{place, share};
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// So far behind it still counts as live, in milliseconds: every player is some seconds late.
const LIVE: i64 = 20_000;

impl Playing {
    /// What is kept of this channel, for the moment that is shown.
    pub(crate) fn kept_now(&self) -> Option<Now> {
        if self.live && (self.kept.is_some() || self.holding) { Rewind::the().now(&self.key, self.position) } else { None }
    }

    /// How far behind the live moment it is, in milliseconds, if that is worth telling.
    pub(crate) fn behind(&self, now: &Now) -> Option<i64> {
        Some(now.length - self.target.map_or(self.position, |t| t.0)).filter(|b| *b >= LIVE)
    }
}

/// "3 min behind live"
pub(crate) fn behind_text(ms: i64) -> String {
    if ms < 60_000 { format!("{} s behind live", ms / 1000) } else { format!("{} behind live", media::minutes(ms as f64 / 1000.0)) }
}

/// What a paused channel tells.
pub(crate) fn paused_text(now: &Now) -> String {
    if !now.lost.is_empty() {
        return format!("Paused. Nothing more can be kept: {}", now.lost);
    }
    if now.left <= rewind::WARNING {
        return format!("Paused. It plays on in {} s, because no more can be kept", now.left / 1000);
    }
    let problem = if now.problem.is_empty() { String::new() } else { format!(". {}", now.problem) };
    format!("Paused, for up to another {}{problem}", media::minutes(now.left as f64 / 1000.0))
}

impl App {
    /// Pauses a live channel or plays it on. False if it can't be kept, and then it only stops.
    pub(crate) fn pause_live(&mut self, s: &Status) -> bool {
        let Some(p) = &mut self.playing else { return false };
        let rewind = Rewind::the();
        if p.holding {
            // It goes on where it was paused.
            let at = p.position;
            (p.holding, p.paused_live) = (false, false);
            let place = rewind.jump(&p.key, at, at);
            p.wanted = place;
            self.open();
            return true;
        }
        if p.kept.is_some() && rewind.holds(&p.key) && matches!(s.state, State::Playing | State::Paused) {
            self.send(Command::Pause(s.state != State::Paused));
            return true;
        }
        if p.paused_live || s.state != State::Playing || self.lib.settings.rewind == Mode::Off {
            return false;
        }
        let key = p.key.clone();
        if let Err(why) = self.lib.can_hold(&key) {
            self.status = format!("{why}.");
            return false;
        }
        let Some(p) = &mut self.playing else { return false };
        // The provider's connection is given to what keeps it.
        (p.paused_live, p.holding, p.position, p.hold_since) = (true, true, 0, Some(Instant::now()));
        self.send(Command::Stop);
        true
    }

    /// Call it once per frame.
    pub(crate) fn follow_pause(&mut self, s: &Status) {
        let Some(p) = &mut self.playing else { return };
        if p.holding && let Some(since) = p.hold_since {
            let free = self.player.as_ref().is_none_or(|p| p.status().state == State::Idle);
            if !free && since.elapsed() < Duration::from_secs(4) {
                return self.ctx.request_repaint_after(Duration::from_millis(50));
            }
            p.hold_since = None;
            let (key, link) = (p.key.clone(), p.link());
            if let Err(why) = self.lib.hold(&key, &link) {
                self.status = format!("{why}.");
                if let Some(p) = &mut self.playing {
                    p.holding = false;
                }
            }
            return;
        }
        let paused = p.holding || s.state == State::Paused;
        let Some(now) = p.kept_now() else {
            // The channel can't be kept after all.
            if p.holding {
                p.holding = false;
                self.status = "This channel can't be paused. Play goes on live.".into();
            }
            return;
        };
        if paused && now.left <= 0 {
            self.toggle_pause(s);
        }
    }

    /// To another moment of a channel that is kept.
    pub(crate) fn seek_kept(&mut self, ms: i64) {
        let Some(p) = &mut self.playing else { return };
        let Some(now) = p.kept_now().filter(|_| p.kept.is_some() && p.good_since.is_some()) else { return };
        let ms = ms.clamp(now.oldest, now.length.max(now.oldest));
        // At the live moment already.
        if ms > p.position && now.length - p.position < LIVE {
            return;
        }
        let Some(place) = Rewind::the().jump(&p.key, p.position, ms) else { return };
        p.position = place.from;
        p.wanted = Some(place);
        self.open();
    }

    /// From what was kept to what the channel shows now.
    pub(crate) fn end_pause(&mut self) {
        let Some(p) = &mut self.playing else { return };
        if self.lib.settings.rewind != Mode::Both {
            Rewind::the().end();
        }
        (p.wanted, p.kept, p.holding, p.paused_live) = (Rewind::the().live(&p.key), None, false, false);
        self.open();
    }

    /// The settings for it.
    pub(crate) fn pause_settings(&mut self, ui: &mut Ui) {
        let look = self.look;
        title(ui, &look, "Pausing live channels");
        ui.horizontal(|ui| {
            for (mode, name) in rewind::MODES {
                if look::chip(ui, &look, name, self.settings.rewind == mode).clicked() {
                    self.lib.set_rewind(mode);
                }
            }
        });
        note(ui, match self.settings.rewind {
            Mode::Off => "Play after a pause shows what is on at that time.",
            Mode::Pause => "The channel is kept on the drive from the pause on, and plays on from there. A second or two can be missing at that place, because most providers allow one connection only.",
            Mode::Both => "The channel is kept on the drive all the time, so you can also go back in it. That writes some 2 to 4 GB an hour, which wears out a USB stick or memory card sooner. A drive in the computer does not mind.",
        });
        if self.settings.rewind == Mode::Off {
            return;
        }
        ui.horizontal(|ui| {
            look::label(ui, "For up to", Some(70.0), 28.0);
            for m in rewind::MINUTES {
                if look::chip(ui, &look, &format!("{m} min"), self.settings.rewind_minutes == m).clicked() {
                    self.settings.rewind_minutes = m;
                }
            }
        });
        let folder = self.lib.pause_folder();
        ui.add(Label::new(if self.settings.rewind_folder.is_empty() { "Kept on this computer".into() } else { format!("Kept in {}", share::name(&folder)) }).wrap());
        // Asking a drive takes a moment when it sleeps.
        let minutes = self.settings.rewind_minutes;
        if self.pause_room.as_ref().is_none_or(|(f, m, at, _)| *f != folder || *m != minutes || place::far(f) || at.elapsed() > Duration::from_secs(10)) {
            self.pause_room = Some((folder.clone(), minutes, Instant::now(), rewind::about(&folder, minutes)));
        }
        ui.weak(self.pause_room.as_ref().map_or("", |r| &r.3));
        ui.horizontal(|ui| {
            if look::small_button(ui, &look, "Choose another folder…").clicked()
                && let Some(f) = crate::mine::pick_folder(self.window, "What is paused is kept in this folder")
            {
                self.settings.rewind_folder = f.display().to_string();
            }
            let share = self.settings.share_folder.clone();
            if !share.is_empty() && self.settings.rewind_folder != share && look::small_button(ui, &look, &format!("Use {}", share::name(&PathBuf::from(&share)))).clicked() {
                self.settings.rewind_folder = share;
            }
            if !self.settings.rewind_folder.is_empty() && look::small_button(ui, &look, "Use this computer").clicked() {
                self.settings.rewind_folder.clear();
            }
        });
        note(ui, "1 GB or a tenth of the drive always stays free, whichever is more. A pause ends by itself before more would be needed, and tells you a minute before. All of it is deleted when you leave the channel.");
    }
}
