//! The button that skips an intro. It is offered where a chapter of the file says so, or where the
//! sound is that of an intro which the series has had before (`intro.rs`). Never by itself.
use crate::accounts::Account;
use crate::intro::{Recorder, STEP, Sample, Series};
use crate::vlc::{State, Status};
use crate::{App, Row, info, now};
use std::collections::BTreeMap;
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// An intro that is over this soon needs no button.
const SOON: i64 = 3_000;
/// So long the button stays over the picture before it hides with the other controls.
const SHOWN: Duration = Duration::from_secs(10);
/// So many series are remembered, the last ones watched.
const KEEP: usize = 80;
/// Seconds of an episode that are worth remembering.
const WORTH: usize = 60;

/// The episode that is playing.
struct Episode {
    key: String,
    /// Key of its series.
    series: String,
    heard: Recorder,
    samples: Vec<Sample>,
    /// Its intro is one that is known already.
    known: bool,
    checked: Instant,
}

/// An intro that is playing: from where the button is there, and where it leads.
#[derive(Clone, Copy)]
struct Offer {
    from: i64,
    to: i64,
    since: Instant,
}

#[derive(Default)]
pub struct Skip {
    account: String,
    series: BTreeMap<String, Series>,
    episode: Option<Episode>,
    /// Series in which an intro has just been found, with what is known about them now.
    learned: Option<mpsc::Receiver<(String, Series)>>,
    offer: Option<Offer>,
}

/// Whether a chapter is the intro, by its name.
pub fn is_intro(name: &str, start: i64, end: i64) -> bool {
    let name = crate::shows::plain(name);
    let name = name.trim_end_matches(|c: char| c.is_ascii_digit()).trim_end();
    let names = ["intro", "op", "opening", "opening credits", "opening titles", "opening theme", "opening song", "main title", "main titles", "main theme", "title sequence", "titles", "theme song", "intro start", "vorspann", "intro credits", "vinjett", "tunnari", "alkutunnari", "alkutekstit", "generique"];
    names.contains(&name) && (8_000..=240_000).contains(&(end - start))
}

impl Skip {
    fn load(&mut self, account: &Account) {
        if self.account != account.id {
            (self.account, self.series) = (account.id.clone(), info::load(&account.intros_file()).unwrap_or_default());
        }
    }
    fn save(&mut self, account: &Account) {
        while self.series.len() > KEEP {
            let Some(oldest) = self.series.iter().min_by_key(|s| s.1.last).map(|s| s.0.clone()) else { break };
            self.series.remove(&oldest);
        }
        info::save(&account.intros_file(), &self.series);
    }
}

impl App {
    /// An episode has been opened: compares it with the earlier ones of its series from now on.
    pub(crate) fn listen_to(&mut self, key: &str) {
        self.skip.offer = None;
        if !self.settings.skip_intro || !self.plays_from(&self.account.id) {
            return;
        }
        let Some(show) = self.find(key).and_then(|n| self.playlist.show_of(n)) else { return };
        let series = self.key_of(Row::Show(show));
        self.skip.load(&self.lib.account);
        let mut known = self.skip.series.get(&series).cloned().unwrap_or_default();
        // It goes on where the same episode was left.
        let heard = known.heard.iter().find(|h| h.0 == key).map(|h| Recorder::again(&h.1)).unwrap_or_default();
        self.skip.episode = Some(Episode { key: key.into(), series: series.clone(), heard, samples: known.intros.iter().map(|i| i.sample()).collect(), known: false, checked: Instant::now() });
        if known.heard.len() < 2 {
            return;
        }
        let (send, learned) = mpsc::channel();
        self.skip.learned = Some(learned);
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            if known.learn() {
                let _ = send.send((series, known));
                ctx.request_repaint();
            }
        });
    }

    /// Keeps what was heard of the episode, for comparing the next one with it.
    pub(crate) fn listened(&mut self) {
        self.take_learned();
        self.skip.offer = None;
        let Some(e) = self.skip.episode.take() else { return };
        if self.skip.account != self.account.id || !self.settings.skip_intro {
            return;
        }
        let series = self.skip.series.entry(e.series).or_default();
        series.last = now();
        if !e.known && e.heard.heard() >= WORTH {
            series.add(&e.key, e.heard.levels());
        }
        self.skip.save(&self.lib.account);
    }

    fn take_learned(&mut self) {
        let Some((key, series)) = self.skip.learned.as_ref().and_then(|l| l.try_recv().ok()) else { return };
        self.skip.learned = None;
        if let Some(e) = self.skip.episode.as_mut().filter(|e| e.series == key) {
            e.samples = series.intros.iter().map(|i| i.sample()).collect();
        }
        if self.skip.account == self.account.id {
            self.skip.series.insert(key, Series { last: now(), ..series });
            self.skip.save(&self.lib.account);
        }
    }

    /// What was watched must not live on here when it is deleted from the history.
    pub(crate) fn forget_heard(&mut self) {
        self.skip.load(&self.lib.account);
        let own = format!("{}/", self.account.id);
        let watched: std::collections::HashSet<&str> = self.lib.history.entries.iter().map(|e| e.key.as_str()).collect();
        let before = self.skip.series.len();
        self.skip.series.values_mut().for_each(|s| s.heard.retain(|h| watched.contains(h.0.as_str())));
        if !watched.iter().any(|k| k.starts_with(&own)) {
            self.skip.series.clear();
        }
        self.skip.series.retain(|_, s| !s.heard.is_empty() || !s.intros.is_empty());
        if before > 0 {
            self.skip.save(&self.lib.account);
        }
    }

    /// Looks whether an intro is playing. Call once per frame.
    pub(crate) fn look_for_intro(&mut self, s: &Status) {
        self.take_learned();
        let Some((id, position, busy)) = self.playing.as_ref().filter(|p| p.id == s.id && !p.live).map(|p| (p.id, p.position, p.target.is_some())) else { return };
        if !self.settings.skip_intro {
            self.skip.offer = None;
            return;
        }
        if let (Some(e), Some(player)) = (&mut self.skip.episode, &self.player) {
            let mut told = 0;
            for (time, peak) in player.levels(id) {
                e.heard.add(time, peak);
                told = time;
            }
            if told > 0 && !busy && e.checked.elapsed() >= Duration::from_millis(500) {
                e.checked = Instant::now();
                if let Some(left) = e.samples.iter().find_map(|i| i.left(&e.heard, told)) {
                    e.known = true;
                    let to = told / STEP * STEP + left;
                    // Each look may place the end a little differently. The first one stays.
                    if self.skip.offer.is_none_or(|o| (o.to - to).abs() > 2_000) && to - position > SOON {
                        self.skip.offer = Some(Offer { from: position, to, since: Instant::now() });
                    }
                }
            }
        }
        if let Some((_, from, to)) = s.chapters.iter().find(|(name, from, to)| is_intro(name, *from, *to) && (*from..*to - SOON).contains(&position))
            && self.skip.offer.is_none_or(|o| o.to != *to)
        {
            self.skip.offer = Some(Offer { from: *from, to: *to, since: Instant::now() });
        }
        if self.skip.offer.is_some_and(|o| !(o.from - 1_000..o.to - SOON).contains(&position)) || matches!(s.state, State::Ended | State::Failed) {
            self.skip.offer = None;
        }
    }

    /// Whether there is an intro to skip now.
    pub(crate) fn can_skip(&self) -> bool {
        self.skip.offer.is_some()
    }

    /// Whether the button is new enough to be over the picture by itself.
    pub(crate) fn skip_is_new(&self) -> bool {
        self.skip.offer.is_some_and(|o| o.since.elapsed() < SHOWN)
    }

    pub(crate) fn skip_intro(&mut self) {
        if let Some(o) = self.skip.offer.take() {
            self.seek(o.to);
        }
    }
}
