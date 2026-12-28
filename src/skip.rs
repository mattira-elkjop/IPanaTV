//! The button that skips an intro, on this app's player. What it offers comes from the core.
use crate::vlc::{State, Status};
use crate::{App, Row};
pub use ipanatv_core::skip::*;

impl App {
    /// An episode has been opened: compares it with the earlier ones of its series from now on.
    pub(crate) fn listen_to(&mut self, key: &str) {
        self.skip.nothing();
        if !self.settings.skip_intro || !self.plays_from(&self.account.id) {
            return;
        }
        let Some(show) = self.find(key).and_then(|n| self.playlist.show_of(n)) else { return };
        let (series, ctx) = (self.key_of(Row::Show(show)), self.ctx.clone());
        self.skip.listen(&self.lib.account, key, series, move || ctx.request_repaint());
    }

    /// Keeps what was heard of the episode, for comparing the next one with it.
    pub(crate) fn listened(&mut self) {
        self.skip.listened(&self.lib.account, self.lib.settings.skip_intro);
    }

    /// What was watched must not live on here when it is deleted from the history.
    pub(crate) fn forget_heard(&mut self) {
        self.skip.forget(&self.lib.account, &self.lib.history.entries);
    }

    /// Looks whether an intro is playing. Call once per frame.
    pub(crate) fn look_for_intro(&mut self, s: &Status) {
        let Some((id, position, busy)) = self.playing.as_ref().filter(|p| p.id == s.id && !p.live).map(|p| (p.id, p.position, p.target.is_some())) else { return };
        if !self.settings.skip_intro || matches!(s.state, State::Ended | State::Failed) {
            return self.skip.nothing();
        }
        let levels = self.player.as_ref().map(|p| p.levels(id)).unwrap_or_default();
        self.skip.look(position, busy, levels, &s.chapters);
    }

    /// Whether there is an intro to skip now.
    pub(crate) fn can_skip(&self) -> bool {
        self.skip.to().is_some()
    }

    /// Whether the button is new enough to be over the picture by itself.
    pub(crate) fn skip_is_new(&self) -> bool {
        self.skip.is_new()
    }

    /// What the button says. After the credits comes the next episode, if there is one.
    pub(crate) fn skip_name(&mut self) -> String {
        let part = self.skip.part().unwrap_or_default();
        format!("{} (I)", if part == Part::Credits && self.next_episode().is_some() { "Next episode" } else { part.name() })
    }

    pub(crate) fn skip_intro(&mut self) {
        let credits = self.skip.part() == Some(Part::Credits);
        let Some(to) = self.skip.take() else { return };
        if credits && self.next_episode().is_some() {
            // Whoever leaves in the credits has seen it.
            if let Some(p) = &mut self.playing {
                p.position = p.length;
            }
            self.play_next_episode();
        } else {
            self.seek(to);
        }
    }
}
