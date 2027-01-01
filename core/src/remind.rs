//! Reminders while the app is closed: what the system needs to wake it or to tell about a programme. It is
//! kept apart from the lists, because then neither the playlist nor the screen is there. Each device has its
//! own, and nothing of it goes through a server.
use crate::{library::Library, store};
use std::sync::Mutex;

/// How many minutes before the start a reminder can come.
pub const EARLY: [u32; 6] = [0, 5, 10, 15, 30, 60];
/// One that is later than this after the start, in seconds, is of no use any more.
pub const LATE: i64 = 900;

/// One that is to come.
#[derive(serde::Serialize, serde::Deserialize, Default, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Call {
    /// When to tell, in seconds.
    pub at: i64,
    pub start: i64,
    /// Both are empty if the channel is locked: everybody sees what the system tells.
    pub title: String,
    pub channel: String,
}

/// What was kept last. Another thread may look while the app is open.
static KEPT: Mutex<Option<Vec<Call>>> = Mutex::new(None);

fn kept() -> std::sync::MutexGuard<'static, Option<Vec<Call>>> {
    let mut kept = KEPT.lock().unwrap_or_else(|e| e.into_inner());
    kept.get_or_insert_with(store::load_calls);
    kept
}

/// "10 minutes before", or nothing for the start.
pub fn early_name(minutes: u32) -> String {
    match minutes {
        0 => "At the start".into(),
        60 => "1 hour before".into(),
        m => format!("{m} minutes before"),
    }
}

/// How long before the start it is told, in seconds. "At the start" is a minute early, so that nothing is missed.
pub fn lead(minutes: u32) -> i64 {
    minutes.max(1) as i64 * 60
}

/// Keeps what the lists want to be told from now on. Call it after every change.
pub fn keep(lib: &Library, time: i64) {
    let calls = lib.calls(time);
    let mut kept = kept();
    let old = kept.get_or_insert_default();
    // One that is due now stays until it was told.
    let due = old.iter().filter(|c| c.at <= time && c.start > time - LATE && lib.settings.remind_closed()).cloned();
    let all: Vec<Call> = due.chain(calls).collect();
    if *old != all {
        store::save_calls(&all);
        *old = all;
    }
}

/// When the system has to call next, or None.
pub fn next() -> Option<i64> {
    kept().as_ref()?.iter().map(|c| c.at).min()
}

/// Every time at which it has to, with the end of its use.
pub fn times() -> Vec<(i64, i64)> {
    kept().iter().flatten().map(|c| (c.at, c.start + LATE)).collect()
}

/// What has to be told now. It is told once.
pub fn due(time: i64) -> Vec<Call> {
    let mut kept = kept();
    let all = kept.get_or_insert_default();
    let (now, later): (Vec<Call>, Vec<Call>) = all.drain(..).partition(|c| c.at <= time);
    if !now.is_empty() {
        store::save_calls(&later);
    }
    *all = later;
    now.into_iter().filter(|c| c.start > time - LATE).collect()
}

impl Call {
    /// The title and the line below it.
    pub fn text(&self) -> (String, String) {
        let starts = format!("Starts {}", crate::when(self.start, "%H:%M"));
        if self.title.is_empty() { ("A programme on a locked channel".into(), starts) } else { (self.title.clone(), format!("{starts} on {}", self.channel)) }
    }
}
