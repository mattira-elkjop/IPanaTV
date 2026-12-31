//! What is planned to be recorded, and starting that by itself. It decides alone, with nothing of the
//! screens or the playlist: the device may have woken up only for this. What wakes it is up to each
//! system, which asks `wake_at`. Every decision is in `step`, which knows no clock, so that tests can
//! let days go by.
use crate::recorder::{self, Awake, Fate, Order, Recorder};
use crate::{now, store, when};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, atomic::{AtomicBool, Ordering}};
use std::time::{Duration, Instant};

/// The device is woken so long before the start, because its Wi-Fi needs a while. The user is told then.
pub const LEAD: i64 = 120;
/// With the setting for it, the device does not sleep from so long before.
pub const STAY: i64 = 24 * 3600;
/// Before another try, when it could not begin or has broken off.
const AGAIN: i64 = 20;
/// Less than this is not worth another try.
const LEAST: i64 = 60;
/// What was missed is told so long.
const KEPT: i64 = 14 * 86_400;
/// How long the player has to let go of the connection.
const WAY: Duration = Duration::from_secs(6);
/// The trial begins after this. A device needs some minutes to fall asleep.
pub const TRIAL: i64 = 10 * 60;

#[derive(Serialize, Deserialize, Clone, Default, PartialEq, Debug)]
pub enum State {
    #[default]
    Waiting,
    /// It is being recorded, under this key.
    Running(String),
    /// It never came to be, and why.
    Missed(String),
    /// What the trial has shown.
    Told(String),
}

#[derive(Serialize, Deserialize, Clone, Default, PartialEq, Debug)]
#[serde(default)]
pub struct Plan {
    pub id: i64,
    pub account: String,
    /// The key of the channel, and its name.
    pub channel: String,
    pub name: String,
    /// The programme, or nothing.
    pub title: String,
    pub url: String,
    /// The programme's own times, and how many seconds are recorded before and after it.
    pub start: i64,
    pub stop: i64,
    pub before: i64,
    pub after: i64,
    /// It is in the TV guide, and moves with it.
    pub guided: bool,
    /// Where it goes, and where else if that can't be reached.
    pub folder: PathBuf,
    pub spare: PathBuf,
    pub state: State,
    /// The user wants to try whether two streams at once work.
    pub both: bool,
    /// Nothing is recorded: it only shows whether the device wakes up.
    pub trial: bool,
    /// What kept it from beginning, the last time.
    pub why: String,
    /// Not before this.
    pub again: i64,
    /// The end that the recording was given.
    pub ends: i64,
    /// Seconds that the device had been asleep when the trial was made.
    pub slept: i64,
    /// The user knows that it was missed.
    pub told: bool,
}

impl Plan {
    pub fn from(&self) -> i64 {
        self.start - self.before
    }
    pub fn until(&self) -> i64 {
        self.stop + self.after
    }
    pub fn is_waiting(&self) -> bool {
        self.state == State::Waiting
    }
    pub fn is_open(&self) -> bool {
        matches!(self.state, State::Waiting | State::Running(_))
    }
    /// What it is called.
    pub fn title(&self) -> &str {
        if self.title.trim().is_empty() { &self.name } else { &self.title }
    }
}

/// What `step` wants done.
#[derive(Clone, PartialEq, Debug)]
pub(crate) enum Do {
    Start(i64),
    /// Gives the running recording this end.
    End(i64),
    Trial(i64),
}

/// When this one has to end. One that comes right after it takes the minutes after the programme, but
/// never a part of the programme itself.
pub(crate) fn end_of(plans: &[Plan], p: &Plan) -> i64 {
    let next = plans.iter().filter(|o| o.id != p.id && o.is_waiting() && !o.trial && (o.start, o.id) > (p.start, p.id)).map(Plan::from).min();
    next.map_or(p.until(), |n| p.until().min(p.stop.max(n)))
}

/// These are not wanted from this time on. One that is being recorded already ends then.
pub(crate) fn give_way(plans: &mut Vec<Plan>, others: &[i64], from: i64) {
    plans.retain(|p| !(others.contains(&p.id) && p.is_waiting()));
    for p in plans.iter_mut().filter(|p| others.contains(&p.id) && p.is_open() && p.until() > from) {
        // The TV guide does not make it longer again.
        (p.stop, p.after, p.guided) = (from, 0, false);
    }
}

/// Goes on to this moment: what has ended, what was missed and what is due. `running` is the key and the
/// name of what is being recorded.
pub(crate) fn step(plans: &mut Vec<Plan>, time: i64, running: Option<(String, String)>, fate: impl Fn(&str) -> Fate) -> Option<Do> {
    let mut over = vec![];
    for p in plans.iter_mut() {
        let State::Running(key) = &p.state else { continue };
        let left = p.until() - time >= LEAST;
        match fate(key) {
            Fate::Running => {}
            // Whatever comes of it now is told by the recording itself.
            Fate::Whole | Fate::Gone => over.push(p.id),
            Fate::Broken(_) if !left => over.push(p.id),
            Fate::Broken(why) | Fate::Nothing(why) if left => (p.state, p.why, p.again) = (State::Waiting, why, time + AGAIN),
            Fate::Broken(why) | Fate::Nothing(why) => p.state = State::Missed(why),
        }
    }
    plans.retain(|p| !over.contains(&p.id) && (p.is_open() || p.until() > time - KEPT));
    for p in plans.iter_mut().filter(|p| p.is_waiting() && p.until() <= time) {
        let why = match &p.why[..] {
            "" => "the device was off or asleep, or the app was forced to close".to_string(),
            why => why.to_string(),
        };
        if p.trial {
            p.state = State::Told("The device didn't wake up. Turn on “Stay awake for recordings”, or leave the device on".into());
        } else {
            p.state = State::Missed(why);
        }
    }
    // The one that began first goes on, and the next has to wait.
    let ends = plans.iter().find(|p| matches!(p.state, State::Running(_))).map(|p| (p.id, p.ends, end_of(plans, p)));
    if let Some((id, _, end)) = ends.filter(|e| e.1 != e.2) {
        plans.iter_mut().filter(|p| p.id == id).for_each(|p| p.ends = end);
        return Some(Do::End(end));
    }
    if let Some(p) = plans.iter().find(|p| p.trial && p.is_waiting() && p.from() <= time) {
        return Some(Do::Trial(p.id));
    }
    let due = plans.iter_mut().filter(|p| !p.trial && p.is_waiting() && p.from() <= time && p.again <= time);
    if let Some((_, name)) = running {
        due.for_each(|p| p.why = format!("{name} was being recorded at that time"));
        return None;
    }
    due.min_by_key(|p| (p.start, p.id)).map(|p| Do::Start(p.id))
}

/// What a player has to know, each time that it asks.
#[derive(Clone, PartialEq, Debug)]
pub enum Word {
    Nothing,
    /// This begins soon, and ends what plays if the last is true.
    Soon(Box<Plan>, bool),
    /// Let go of the connection now, and then call `made_way`. The channel that plays goes on from the
    /// recording if this is true, and has to end if not.
    MakeWay(i64, bool),
}

/// What is known of the player.
#[derive(Default)]
struct Front {
    /// The key of what plays, or nothing.
    playing: String,
    /// The provider allows one stream only, as far as is known.
    alone: bool,
    seen: Option<Instant>,
    asked: Option<(i64, Instant)>,
    free: Option<i64>,
    /// What the user was asked about already.
    known: HashSet<i64>,
}

impl Front {
    /// Whether this ends what plays, or takes its connection for a moment.
    fn is_in_the_way(&self, p: &Plan) -> bool {
        self.seen.is_some_and(|s| s.elapsed() < Duration::from_secs(8)) && !self.playing.is_empty() && !recorder::is_key(&self.playing)
            && self.alone && !p.both && self.playing.split('/').next() == Some(&p.account)
    }
}

#[derive(Default)]
struct Inner {
    recorder: Recorder,
    plans: Mutex<Vec<Plan>>,
    front: Mutex<Front>,
    told: Mutex<Vec<String>>,
    changed: AtomicBool,
    /// Do not sleep for a day before.
    stays: AtomicBool,
    /// The app is closing.
    paused: AtomicBool,
    alive: Mutex<bool>,
    turn: Mutex<()>,
    poke: Condvar,
    /// Calls the screen, which may be hidden.
    wake: Mutex<Option<Box<dyn Fn() + Send>>>,
}

/// All that is planned. Copies share everything.
#[derive(Clone, Default)]
pub struct Schedule(Arc<Inner>);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Seconds that this device has been asleep since it was started.
fn asleep() -> i64 {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::{SystemInformation::GetTickCount64, WindowsProgramming::QueryUnbiasedInterruptTime};
        let mut awake = 0u64;
        if QueryUnbiasedInterruptTime(&mut awake) == 0 {
            return 0;
        }
        (GetTickCount64() / 1000) as i64 - (awake / 10_000_000) as i64
    }
    #[cfg(any(target_os = "linux", target_os = "android"))]
    {
        let read = |clock| {
            let mut t: libc::timespec = unsafe { std::mem::zeroed() };
            unsafe { libc::clock_gettime(clock, &mut t) };
            t.tv_sec as i64
        };
        read(libc::CLOCK_BOOTTIME) - read(libc::CLOCK_MONOTONIC)
    }
    #[cfg(not(any(windows, target_os = "linux", target_os = "android")))]
    0
}

/// "today 21:00", or with the day.
pub fn moment(t: i64, time: i64) -> String {
    match when(t, "%F") {
        d if d == when(time, "%F") => format!("today {}", when(t, "%H:%M")),
        d if d == when(time + 86_400, "%F") => format!("tomorrow {}", when(t, "%H:%M")),
        _ => when(t, "%a %d %b, %H:%M"),
    }
}

impl Schedule {
    /// The one of this program. It works by itself from then on.
    pub fn the() -> Self {
        static ONE: std::sync::OnceLock<Schedule> = std::sync::OnceLock::new();
        ONE.get_or_init(|| {
            let all = Self::with(Recorder::the());
            all.0.stays.store(store::Settings::load().record_awake, Ordering::Relaxed);
            all.ensure();
            all
        }).clone()
    }

    /// What is saved, without doing anything by itself.
    pub(crate) fn with(recorder: Recorder) -> Self {
        let mut plans = store::load_plans();
        // The app or the device died while it recorded: it goes on, as a second part, if there is time.
        // Otherwise what was recorded until then is there, so nothing was missed.
        let time = now();
        plans.retain(|p| !matches!(p.state, State::Running(_)) || p.until() - time >= LEAST);
        for p in plans.iter_mut().filter(|p| matches!(p.state, State::Running(_))) {
            (p.state, p.why, p.again) = (State::Waiting, "the app or the device was closed".into(), 0);
        }
        Self(Arc::new(Inner { recorder, plans: Mutex::new(plans), ..Default::default() }))
    }

    pub fn recorder(&self) -> &Recorder {
        &self.0.recorder
    }

    /// Makes sure that somebody looks after them, as long as there are any.
    fn ensure(&self) {
        let mut alive = lock(&self.0.alive);
        if *alive || !lock(&self.0.plans).iter().any(Plan::is_open) {
            self.0.poke.notify_all();
            return;
        }
        // Where there are no threads nothing is recorded either.
        if cfg!(target_family = "wasm") {
            return;
        }
        *alive = true;
        let all = self.clone();
        std::thread::spawn(move || {
            let mut awake = None;
            loop {
                // A mistake here must not cost the recordings that come later.
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| all.tick(now())));
                let time = now();
                let near = all.is_near(time);
                match (near || all.keeps_awake(time), awake.is_some()) {
                    (true, false) => awake = Some(Awake::new()),
                    (false, true) => awake = None,
                    _ => {}
                }
                if near && let Some(wake) = &*lock(&all.0.wake) {
                    wake();
                }
                let alive = lock(&all.0.alive);
                let mut alive = all.0.poke.wait_timeout(alive, Duration::from_secs(if near { 1 } else { 20 })).unwrap_or_else(|e| e.into_inner()).0;
                if !lock(&all.0.plans).iter().any(Plan::is_open) {
                    *alive = false;
                    return;
                }
            }
        });
    }

    /// Something of these begins soon or is due, or is being recorded.
    fn is_near(&self, time: i64) -> bool {
        lock(&self.0.plans).iter().any(|p| matches!(p.state, State::Running(_)) || p.is_waiting() && p.from() - time <= LEAD + 30)
    }

    /// The user wants the device to stay awake for the next one.
    fn keeps_awake(&self, time: i64) -> bool {
        self.0.stays.load(Ordering::Relaxed) && lock(&self.0.plans).iter().any(|p| p.is_waiting() && !p.trial && p.from() - time <= STAY)
    }

    pub(crate) fn tick(&self, time: i64) {
        // Two at once would begin the same recording twice.
        let _turn = lock(&self.0.turn);
        if self.0.paused.load(Ordering::Relaxed) {
            return;
        }
        let running = self.0.recorder.running().map(|r| (r.0.key, r.0.name));
        let (does, changed) = {
            let mut plans = lock(&self.0.plans);
            let before = plans.clone();
            let does = step(&mut plans, time, running, |k| self.0.recorder.fate(k));
            (does, *plans != before)
        };
        if changed {
            self.save(false);
        }
        match does {
            Some(Do::End(end)) => self.0.recorder.set_end(end),
            Some(Do::Trial(id)) => self.finish_trial(id, time),
            Some(Do::Start(id)) if self.has_way(id) => self.begin(id, time),
            _ => {}
        }
    }

    /// Many providers allow one connection only, so what plays lets go of its own first. If the player
    /// does not answer, the recording comes first: it was promised.
    fn has_way(&self, id: i64) -> bool {
        let Some(plan) = self.get(id) else { return false };
        let mut front = lock(&self.0.front);
        if front.free == Some(id) || !front.is_in_the_way(&plan) && front.asked.is_none_or(|a| a.0 != id) {
            return true;
        }
        match front.asked {
            Some((n, since)) if n == id => since.elapsed() > WAY,
            _ => {
                (front.asked, front.free) = (Some((id, Instant::now())), None);
                false
            }
        }
    }

    fn begin(&self, id: i64, time: i64) {
        let Some(plan) = self.get(id) else { return };
        let end = end_of(&lock(&self.0.plans), &plan);
        let order = |folder: &Path| Order { account: plan.account.clone(), channel: plan.channel.clone(), name: plan.name.clone(), title: plan.title.clone(), url: plan.url.clone(), until: end, folder: folder.into(), spare: plan.spare.clone(), patient: true };
        let wake = || { let all = Arc::downgrade(&self.0); move || if let Some(a) = all.upgrade() { a.poke.notify_all(); if let Some(w) = &*lock(&a.wake) { w() } } };
        let mut done = self.0.recorder.start(order(&plan.folder), wake());
        let mut note = format!("Recording {}", plan.title());
        if let Err(why) = &done
            // Drives are slow to wake up, too, so not at once.
            && !plan.why.is_empty() && !plan.spare.as_os_str().is_empty() && plan.spare != plan.folder
            && let Ok(key) = self.0.recorder.start(order(&plan.spare), wake())
        {
            note = format!("{why}. {} is saved in the usual folder instead", plan.title());
            done = Ok(key);
        }
        if done.is_ok() && plan.both {
            self.0.recorder.allow_both();
        }
        self.change(id, |p| match &done {
            Ok(key) => (p.state, p.ends, p.why) = (State::Running(key.clone()), end, String::new()),
            Err(why) => (p.why, p.again) = (why.clone(), time + AGAIN),
        });
        {
            let mut front = lock(&self.0.front);
            (front.asked, front.free) = (None, None);
        }
        // The same trouble again is no news.
        if done.is_ok() || done.as_ref().is_err_and(|w| *w != plan.why) {
            lock(&self.0.told).push(done.map_or_else(|why| format!("{} can't be recorded yet: {why}", plan.title()), |_| note));
        }
    }

    fn finish_trial(&self, id: i64, time: i64) {
        let Some(plan) = self.get(id) else { return };
        let (late, slept) = (time - plan.from(), asleep() - plan.slept);
        // The device is not of much use without its network, which can need a while.
        let since = Instant::now();
        let mut reached = crate::net::reaches(&plan.url);
        let due = |time: i64| lock(&self.0.plans).iter().any(|p| !p.trial && p.is_waiting() && p.from() <= time);
        while !reached && since.elapsed() < Duration::from_secs(LEAD as u64 - 20) && !self.0.paused.load(Ordering::Relaxed) && !due(now()) {
            std::thread::sleep(Duration::from_secs(3));
            reached = crate::net::reaches(&plan.url);
        }
        self.change(id, |p| p.state = State::Told(trial_result(slept, late, reached.then(|| since.elapsed().as_secs() as i64))));
        lock(&self.0.told).push("The wake-up test is done. See Recordings".into());
    }

    // --- what the screens ask and tell ---

    /// The first first.
    pub fn list(&self) -> Vec<Plan> {
        let mut all = lock(&self.0.plans).clone();
        all.sort_by_key(|p| (p.from(), p.id));
        all
    }
    pub fn count(&self) -> usize {
        lock(&self.0.plans).len()
    }
    pub fn get(&self, id: i64) -> Option<Plan> {
        lock(&self.0.plans).iter().find(|p| p.id == id).cloned()
    }
    /// Whether this recording comes from a plan.
    pub fn is_planned(&self, key: &str) -> bool {
        lock(&self.0.plans).iter().any(|p| matches!(&p.state, State::Running(k) if k == key))
    }
    /// The plan for a programme of a channel, if there is one.
    pub fn of(&self, channel: &str, start: i64) -> Option<i64> {
        lock(&self.0.plans).iter().find(|p| p.is_open() && !p.trial && p.channel == channel && p.start == start).map(|p| p.id)
    }
    /// What is planned for the same time. Only the minutes before and after may overlap.
    pub fn clashes(&self, start: i64, stop: i64) -> Vec<Plan> {
        lock(&self.0.plans).iter().filter(|p| p.is_open() && !p.trial && p.start < stop && start < p.stop).cloned().collect()
    }

    /// Adds it, and returns its number.
    pub fn add(&self, mut plan: Plan) -> i64 {
        let id = {
            let mut plans = lock(&self.0.plans);
            plan.id = plans.iter().map(|p| p.id + 1).max().unwrap_or(1).max(now());
            plans.retain(|p| !plan.trial || !p.trial);
            // One that was removed a moment ago can have had the same number. Nobody was asked about this one.
            lock(&self.0.front).known.remove(&plan.id);
            plans.push(plan.clone());
            plan.id
        };
        self.save(false);
        self.ensure();
        id
    }

    /// Whether the device wakes up by itself. `url` only names the provider, whose server is then
    /// looked for. No stream is opened.
    pub fn try_waking(&self, url: &str) -> i64 {
        let t = now() + TRIAL;
        self.add(Plan { title: "Wake-up test".into(), url: url.into(), start: t, stop: t + 900, trial: true, slept: asleep(), ..Default::default() })
    }

    /// Takes it off the list. One that is being recorded goes on.
    pub fn remove(&self, id: i64) {
        lock(&self.0.plans).retain(|p| p.id != id);
        self.save(true);
        self.0.poke.notify_all();
    }

    /// Something else is wanted in place of these from this time on.
    pub fn give_way(&self, others: &[i64], from: i64) {
        give_way(&mut lock(&self.0.plans), others, from);
        self.save(true);
        self.0.poke.notify_all();
    }

    /// All of an account that is removed.
    pub fn remove_account(&self, account: &str) {
        lock(&self.0.plans).retain(|p| p.account != account);
        self.save(true);
    }

    /// The user gives the running recording another end. 0 for none.
    pub fn set_end(&self, until: i64) {
        if let Some(key) = self.0.recorder.running().map(|r| r.0.key) {
            let mut plans = lock(&self.0.plans);
            if until == 0 {
                // From now on it is a recording like any other.
                plans.retain(|p| p.state != State::Running(key.clone()));
            }
            for p in plans.iter_mut().filter(|p| p.state == State::Running(key.clone())) {
                (p.stop, p.after, p.ends) = (until, 0, until);
            }
        }
        self.0.recorder.set_end(until);
        self.save(false);
    }

    /// What was chosen in the settings also counts for what is planned already.
    pub fn configure(&self, folder: &Path, spare: &Path, stays: bool) {
        self.0.stays.store(stays, Ordering::Relaxed);
        let mut changed = false;
        for p in lock(&self.0.plans).iter_mut().filter(|p| p.is_waiting() && (p.folder != folder || p.spare != spare)) {
            (p.folder, p.spare, changed) = (folder.into(), spare.into(), true);
        }
        if changed {
            self.save(false);
        }
        self.0.poke.notify_all();
    }

    /// A newer playlist may have new addresses, and a newer TV guide other times. `address` finds the
    /// address of a channel, and `times` those of a programme by the channel, its title and its start.
    pub fn follow(&self, account: &str, address: impl Fn(&str) -> Option<String>, times: impl Fn(&str, &str, i64) -> Option<(i64, i64)>) {
        let (mut changed, time) = (false, now());
        for p in lock(&self.0.plans).iter_mut().filter(|p| p.is_waiting() && !p.trial && p.account == account) {
            if let Some(url) = address(&p.channel).filter(|u| *u != p.url) {
                (p.url, changed) = (url, true);
            }
            if p.guided && p.from() > time
                && let Some((start, stop)) = times(&p.channel, &p.title, p.start).filter(|t| *t != (p.start, p.stop) && t.1 > time && t.1 > t.0)
            {
                if start != p.start {
                    lock(&self.0.told).push(format!("{} has a new time in the TV guide. Recording {}", p.title(), moment(start, time)));
                }
                (p.start, p.stop, changed) = (start, stop, true);
            }
        }
        if changed {
            self.save(false);
            self.0.poke.notify_all();
        }
    }

    /// Whether there are open plans of this account at all: looking them up in a playlist takes a while.
    pub fn has_any(&self, account: &str) -> bool {
        lock(&self.0.plans).iter().any(|p| p.is_waiting() && p.account == account)
    }

    /// Say this often while the app is open, and at least each few seconds near a start: what plays, and
    /// whether its provider allows no second stream.
    pub fn ask(&self, playing: &str, alone: bool) -> Word {
        let time = now();
        let next = lock(&self.0.plans).iter().filter(|p| p.is_waiting() && !p.trial && p.from() - time <= LEAD && p.until() > time).min_by_key(|p| p.from()).cloned();
        let mut front = lock(&self.0.front);
        (front.playing, front.alone, front.seen) = (playing.into(), alone, Some(Instant::now()));
        let Some(plan) = next else { return Word::Nothing };
        if front.asked.is_some_and(|a| a.0 == plan.id) && front.free != Some(plan.id) {
            return Word::MakeWay(plan.id, playing == plan.channel);
        }
        if plan.from() > time && front.known.insert(plan.id) {
            let ends = front.is_in_the_way(&plan) && playing != plan.channel;
            return Word::Soon(Box::new(plan), ends);
        }
        Word::Nothing
    }

    /// The connection is free now.
    pub fn made_way(&self, id: i64) {
        lock(&self.0.front).free = Some(id);
        self.0.poke.notify_all();
    }

    /// Lets this one record beside what plays, although the provider may not like it.
    pub fn allow_both(&self, id: i64) {
        self.change(id, |p| p.both = true);
    }

    /// Seconds until the player should ask again.
    pub fn patience(&self) -> i64 {
        let time = now();
        let next = lock(&self.0.plans).iter().filter(|p| p.is_waiting()).map(|p| p.from() - LEAD - time).min();
        next.map_or(3600, |n| n.clamp(1, 3600))
    }

    /// When the device has to be awake again, as a time, or None. Set it anew after every change, and now
    /// and then while something is recorded: then it is a second chance if the app is closed by force.
    pub fn wake_at(&self, time: i64) -> Option<i64> {
        lock(&self.0.plans).iter().filter(|p| p.is_open() && p.until() > time + LEAST).filter_map(|p| match p.state {
            State::Waiting if p.from() - LEAD > time => Some(p.from() - LEAD),
            State::Waiting if p.from() > time => Some(p.from()),
            _ => Some(time + 300).filter(|t| *t + LEAST < p.until()),
        }).min()
    }

    /// Every time that the device has to be woken, and until when that is of use.
    pub fn wakes(&self, time: i64) -> Vec<(i64, i64)> {
        self.list().iter().filter(|p| p.is_waiting() && p.from() > time).map(|p| (p.from() - LEAD, p.until())).collect()
    }

    /// Why the app has to stay awake although nothing is being recorded, or None.
    pub fn duty(&self, time: i64) -> Option<String> {
        let near = |p: &&Plan| p.is_waiting() && p.from() - time <= LEAD + 60 && p.until() > time;
        let stays = self.0.stays.load(Ordering::Relaxed);
        let plans = lock(&self.0.plans);
        let next = plans.iter().filter(|p| near(p) || stays && p.is_waiting() && !p.trial && p.from() - time <= STAY).min_by_key(|p| p.from())?;
        Some(if next.trial { "Wake-up test: the device is awake".into() } else { format!("{}, {}", next.title(), moment(next.start, time)) })
    }

    /// What there is to tell since the last call.
    pub fn take_news(&self) -> Option<String> {
        let mut told = std::mem::take(&mut *lock(&self.0.told));
        let before = told.len();
        // It may have been missed while nobody saw the app.
        for p in lock(&self.0.plans).iter_mut().filter(|p| !p.told) {
            if let State::Missed(why) = &p.state {
                told.push(format!("{} was not recorded: {why}", p.title()));
                p.told = true;
            }
        }
        if told.len() > before {
            self.save(false);
        }
        if told.is_empty() { None } else { Some(told.join(". ")) }
    }

    /// Whether the list has changed since the last call.
    pub fn take_changed(&self) -> bool {
        self.0.changed.swap(false, Ordering::Relaxed)
    }

    /// Calls this when the screen should ask again, also while it is hidden.
    pub fn call(&self, wake: impl Fn() + Send + 'static) {
        *lock(&self.0.wake) = Some(Box::new(wake));
    }

    /// The app closes. What is being recorded goes on when it is opened again in time.
    pub fn pause(&self) {
        self.0.paused.store(true, Ordering::Relaxed);
    }

    /// The user has ended what is being recorded, so it does not begin again.
    pub fn give_up_running(&self) {
        lock(&self.0.plans).retain(|p| !matches!(p.state, State::Running(_)));
        self.save(true);
    }

    pub(crate) fn change(&self, id: i64, change: impl FnOnce(&mut Plan)) {
        if let Some(p) = lock(&self.0.plans).iter_mut().find(|p| p.id == id) {
            change(p);
        }
        self.save(false);
    }

    fn save(&self, deleted: bool) {
        self.0.changed.store(true, Ordering::Relaxed);
        store::save_plans(&lock(&self.0.plans), deleted);
    }

    /// Whether there is room for it, with what is planned before it: a warning, or None.
    pub fn room_for(&self, plan: &Plan) -> Option<String> {
        let need = |p: &Plan| self.0.recorder.usual_rate(&p.channel) * (p.until() - p.from()).max(0) as u64;
        let free = recorder::free(&plan.folder)?.saturating_sub(recorder::LEAVE);
        let before: u64 = lock(&self.0.plans).iter().filter(|p| p.is_open() && !p.trial && p.id != plan.id && p.folder == plan.folder && p.from() < plan.from()).map(need).sum();
        let all = need(plan) + before;
        (all > free).then(|| format!("Needs about {}{}, but only {} is free. Free up space or choose another folder in Settings", recorder::size(need(plan)), if before > 0 { "plus earlier planned recordings" } else { "" }, recorder::size(free)))
    }
}

pub(crate) fn trial_result(slept: i64, late: i64, network: Option<i64>) -> String {
    let woke = match () {
        _ if late > 90 => return format!("It woke up {} minutes too late. Turn on “Stay awake for recordings”", (late + 30) / 60),
        // It may have been restarted meanwhile, and then it counts from nothing.
        _ if slept < 0 => "The device restarted, and the app started in time",
        _ if slept < 30 => "The app started in time, but the device never slept. Test again and turn it off as usual",
        _ => "It works: the device was asleep and woke up in time",
    };
    match network {
        None => format!("{woke}. But there was no connection to your provider. Check that the network stays on during sleep"),
        Some(s) if s > 45 => format!("{woke}. The network took {s} seconds"),
        Some(_) => woke.into(),
    }
}
