//! How often the second video engine was needed on a device that has two, to tell whether it is worth
//! its size. Kept on the device only, without the names of what was played.
use crate::{info, store};
use serde::{Deserialize, Serialize};
use std::sync::Mutex;

/// So many are told one by one. The numbers count them all.
const KEPT: usize = 20;

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
pub enum End {
    /// It was left before anything could be seen.
    Unknown,
    Played,
    Failed,
}

#[derive(Serialize, Deserialize)]
struct Once {
    at: i64,
    live: bool,
    why: String,
    /// What was played, as the player describes it.
    what: String,
    end: End,
}

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct Tally {
    since: i64,
    plays: u32,
    /// It took over by itself, and then played or not.
    alone: u32,
    played: u32,
    failed: u32,
    /// The user asked for it.
    chosen: u32,
    last: Vec<Once>,
}

static ONE: Mutex<()> = Mutex::new(());

fn file() -> std::path::PathBuf {
    store::folder().join("takeovers")
}

fn change(what: impl FnOnce(&mut Tally)) {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let mut all: Tally = info::load(&file()).unwrap_or_default();
    if all.since == 0 {
        all.since = crate::now();
    }
    what(&mut all);
    info::save(&file(), &all);
}

/// Something begins to play.
pub fn begins() {
    change(|t| t.plays += 1);
}

/// The second engine was chosen by the user.
pub fn chosen() {
    change(|t| t.chosen += 1);
}

/// The second engine takes over by itself.
pub fn takes_over(live: bool, why: &str) {
    change(|t| {
        t.alone += 1;
        t.last.insert(0, Once { at: crate::now(), live, why: why.into(), what: String::new(), end: End::Unknown });
        t.last.truncate(KEPT);
    });
}

/// How that went on. One that failed may still play when it is tried again.
pub fn ended(end: End, what: &str) {
    change(|t| {
        let Some(last) = t.last.first_mut() else { return };
        if last.end == End::Played || last.end == end {
            return;
        }
        if last.end == End::Failed {
            t.failed -= 1;
        }
        match end {
            End::Played => t.played += 1,
            End::Failed => t.failed += 1,
            End::Unknown => {}
        }
        last.end = end;
        last.what = what.into();
    });
}

/// First a few words for the settings, then each line of the log.
pub fn told() -> Vec<String> {
    let t: Tally = info::load(&file()).unwrap_or_default();
    if t.plays == 0 {
        return vec!["nothing played yet".into()];
    }
    let times = |n: u32| if n == 1 { "once".to_string() } else { format!("{n} times") };
    let mut all = vec![
        if t.played == 0 { format!("not needed in {} plays", t.plays) } else { format!("needed {} in {} plays", times(t.played), t.plays) },
        format!("Since {}: {} plays", crate::when(t.since, "%-d.%-m.%Y"), t.plays),
        format!("Took over by itself: {}", if t.alone == 0 { "never".into() } else { times(t.alone) }),
    ];
    if t.alone > 0 {
        all.push(format!("It could play {}, and not {}", t.played, t.failed));
    }
    if t.chosen > 0 {
        all.push(format!("Chosen by you: {}", times(t.chosen)));
    }
    for o in &t.last {
        all.push(format!("{}  {}: {}", crate::when(o.at, "%-d.%-m. %H:%M"), if o.live { "Live" } else { "Film or episode" }, o.why));
        all.push(match o.end {
            End::Played => format!("      VLC played it{}{}", if o.what.is_empty() { "" } else { ": " }, o.what),
            End::Failed => "      VLC could not play it either".into(),
            End::Unknown => "      Left before VLC had begun".into(),
        });
    }
    all
}
