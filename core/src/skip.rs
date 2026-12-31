//! Offers to skip an intro: where a chapter of the file says so, or where the sound is that of an
//! intro which the series has had before (`intro.rs`). Recaps and end credits have no sound in common,
//! so those are only known from chapters. The apps only draw the button.
use crate::accounts::Account;
use crate::intro::{Recorder, STEP, Sample, Series};
use crate::store::Watched;
use crate::{info, now};
use std::collections::{BTreeMap, HashSet};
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
    checked: Option<Instant>,
}

/// What can be skipped.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Part {
    #[default]
    Intro,
    /// "Previously on".
    Recap,
    Credits,
}

impl Part {
    /// What the button says.
    pub fn name(self) -> &'static str {
        ["Skip intro", "Skip recap", "Skip credits"][self as usize]
    }
}

/// An intro that is playing: from where the button is there, and where it leads.
#[derive(Clone, Copy)]
struct Offer {
    part: Part,
    from: i64,
    to: i64,
    since: Instant,
}

/// Name, start and end of a chapter, in milliseconds.
pub type Chapter = (String, i64, i64);

#[derive(Default)]
pub struct Skip {
    account: Account,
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

/// What a chapter is, by its name and its place in the file.
pub fn part_of(name: &str, start: i64, end: i64, last: i64) -> Option<Part> {
    if is_intro(name, start, end) {
        return Some(Part::Intro);
    }
    let name = crate::shows::plain(name);
    let name = name.trim_end_matches(|c: char| c.is_ascii_digit()).trim_end();
    let recap = ["recap", "previously", "previously on", "last time", "last time on", "story so far", "the story so far", "ruckblick", "was bisher geschah", "tidigare", "aiemmin", "aiemmin tapahtunut"];
    let credits = ["credits", "end credits", "closing credits", "ending credits", "end titles", "closing titles", "credits start", "ending", "ed", "outro", "abspann", "eftertexter", "lopputekstit", "rulletekster", "generique de fin"];
    // "Credits" at the beginning are the opening ones.
    let long = end - start;
    if recap.contains(&name) && (5_000..=300_000).contains(&long) && start < last / 2 {
        Some(Part::Recap)
    } else if credits.contains(&name) && (8_000..=1_200_000).contains(&long) && start > last / 2 {
        Some(Part::Credits)
    } else {
        None
    }
}

impl Skip {
    fn load(&mut self, account: &Account) {
        if self.account.id != account.id {
            (self.account, self.series) = (account.clone(), info::load(&account.intros_file()).unwrap_or_default());
        }
    }

    fn save(&mut self) {
        while self.series.len() > KEEP {
            let Some(oldest) = self.series.iter().min_by_key(|s| s.1.last).map(|s| s.0.clone()) else { break };
            self.series.remove(&oldest);
        }
        info::save(&self.account.intros_file(), &self.series);
    }

    /// An episode has been opened: compares it with the earlier ones of its series from now on.
    /// `wake` is called when something was learned from those.
    pub fn listen(&mut self, account: &Account, key: &str, series: String, wake: impl Fn() + Send + 'static) {
        self.load(account);
        let mut known = self.series.get(&series).cloned().unwrap_or_default();
        // It goes on where the same episode was left.
        let heard = known.heard.iter().find(|h| h.0 == key).map(|h| Recorder::again(&h.1)).unwrap_or_default();
        self.episode = Some(Episode { key: key.into(), series: series.clone(), heard, samples: known.intros.iter().map(|i| i.sample()).collect(), known: false, checked: None });
        if known.heard.len() < 2 {
            return;
        }
        let (send, learned) = mpsc::channel();
        self.learned = Some(learned);
        crate::aside::aside(move || {
            if known.learn() {
                let _ = send.send((series, known));
                wake();
            }
        });
    }

    /// The title has ended or was closed. With `keep`, what was heard of it stays for comparing the
    /// next episode with it.
    pub fn listened(&mut self, account: &Account, keep: bool) {
        self.take_learned();
        self.offer = None;
        let Some(e) = self.episode.take() else { return };
        if self.account.id != account.id || !keep {
            return;
        }
        let series = self.series.entry(e.series).or_default();
        series.last = now();
        if !e.known && e.heard.heard() >= WORTH {
            series.add(&e.key, e.heard.levels());
        }
        self.save();
    }

    fn take_learned(&mut self) {
        let Some((key, series)) = self.learned.as_ref().and_then(|l| l.try_recv().ok()) else { return };
        self.learned = None;
        // It may be about an episode of a playlist that is not in use any more.
        if !key.starts_with(&format!("{}/", self.account.id)) {
            return;
        }
        if let Some(e) = self.episode.as_mut().filter(|e| e.series == key) {
            e.samples = series.intros.iter().map(|i| i.sample()).collect();
        }
        self.series.insert(key, Series { last: now(), ..series });
        self.save();
    }

    /// What was watched must not live on here when it is deleted from the history.
    pub fn forget(&mut self, account: &Account, history: &[Watched]) {
        self.load(account);
        let own = format!("{}/", account.id);
        let watched: HashSet<&str> = history.iter().map(|e| e.key.as_str()).collect();
        let before = self.series.len();
        self.series.values_mut().for_each(|s| s.heard.retain(|h| watched.contains(h.0.as_str())));
        if !watched.iter().any(|k| k.starts_with(&own)) {
            self.series.clear();
        }
        self.series.retain(|_, s| !s.heard.is_empty() || !s.intros.is_empty());
        if before > 0 {
            self.save();
        }
    }

    /// Looks whether an intro is playing at this position. `levels` is how loud it has been since
    /// the last call, by time. While a jump goes on (`busy`) the sound is not compared.
    pub fn look(&mut self, position: i64, busy: bool, levels: impl IntoIterator<Item = (i64, f32)>, chapters: &[Chapter]) {
        self.take_learned();
        if let Some(e) = &mut self.episode {
            let mut told = 0;
            for (time, peak) in levels {
                e.heard.add(time, peak);
                told = time;
            }
            if told > 0 && !busy && e.checked.is_none_or(|t| t.elapsed() >= Duration::from_millis(500)) {
                e.checked = Some(Instant::now());
                if let Some(left) = e.samples.iter().find_map(|i| i.left(&e.heard, told)) {
                    e.known = true;
                    let to = told / STEP * STEP + left;
                    // Each look may place the end a little differently. The first one stays.
                    if self.offer.is_none_or(|o| (o.to - to).abs() > 2_000) && to - position > SOON {
                        self.offer = Some(Offer { part: Part::Intro, from: position, to, since: Instant::now() });
                    }
                }
            }
        }
        let last = chapters.iter().map(|c| c.2).max().unwrap_or(0);
        if let Some((part, from, to)) = chapters.iter().find_map(|(name, from, to)| Some((part_of(name, *from, *to, last)?, from, to)).filter(|_| (*from..*to - SOON).contains(&position)))
            && self.offer.is_none_or(|o| o.to != *to)
        {
            self.offer = Some(Offer { part, from: *from, to: *to, since: Instant::now() });
        }
        if self.offer.is_some_and(|o| !(o.from - 1_000..o.to - SOON).contains(&position)) {
            self.offer = None;
        }
    }

    /// Nothing is offered any more, such as after the end or when it is turned off.
    pub fn nothing(&mut self) {
        self.offer = None;
    }

    /// Where a skip leads now, if there is an intro.
    pub fn to(&self) -> Option<i64> {
        self.offer.map(|o| o.to)
    }

    /// What is playing that can be skipped.
    pub fn part(&self) -> Option<Part> {
        self.offer.map(|o| o.part)
    }

    /// Whether the button is new enough to be over the picture by itself.
    pub fn is_new(&self) -> bool {
        self.offer.is_some_and(|o| o.since.elapsed() < SHOWN)
    }

    pub fn take(&mut self) -> Option<i64> {
        self.offer.take().map(|o| o.to)
    }
}
