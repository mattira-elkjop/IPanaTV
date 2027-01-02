//! What IPanaTV is on every system: playlists, the TV guide, series, the watch history, downloads and
//! what is saved. It knows nothing of a window, a remote control or a video engine.
pub mod accounts;
#[cfg(not(target_family = "wasm"))]
pub mod adb;
pub mod aside;
#[cfg_attr(target_family = "wasm", path = "ask_web.rs")]
mod ask;
pub mod data;
pub mod drive;
pub mod episodes;
pub mod events;
pub mod finder;
pub mod guide;
pub mod info;
#[cfg(not(target_family = "wasm"))]
pub mod installer;
pub mod intro;
pub mod kavi;
pub mod laps;
pub mod library;
pub mod media;
pub mod names;
#[cfg(not(target_family = "wasm"))]
pub mod near;
pub mod net;
pub mod order;
pub mod past;
pub mod phone;
pub mod place;
pub mod portal;
pub mod rates;
pub mod ratings;
pub mod recorder;
pub mod remind;
pub mod rewind;
pub mod schedule;
#[cfg(not(target_family = "wasm"))]
pub mod samsung;
pub mod secret;
#[cfg_attr(target_family = "wasm", path = "share_none.rs")]
pub mod share;
pub mod shows;
pub mod skip;
pub mod store;
pub mod stream;
pub mod sync;
pub mod takeover;
#[cfg(test)]
mod tests;
pub mod themes;
pub mod tv;
pub mod wiki;

use chrono::{DateTime, FixedOffset, NaiveDateTime, TimeZone};

pub fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

/// That moment on the clocks here.
#[cfg(not(target_family = "wasm"))]
pub(crate) fn local(unix: i64) -> Option<DateTime<FixedOffset>> {
    chrono::Local.timestamp_opt(unix, 0).single().map(|t| t.fixed_offset())
}

/// The moment when the clocks here show this. The first one, if there are two.
#[cfg(not(target_family = "wasm"))]
pub(crate) fn from_local(t: &NaiveDateTime) -> Option<i64> {
    chrono::Local.from_local_datetime(t).earliest().map(|t| t.timestamp())
}

/// A web engine knows the time zone, but nothing else around the core does.
#[cfg(target_family = "wasm")]
pub(crate) fn local(unix: i64) -> Option<DateTime<FixedOffset>> {
    #[link(wasm_import_module = "ipanatv")]
    unsafe extern "C" {
        /// The seconds that the clocks here are ahead of UTC at that moment.
        fn ahead(unix: f64) -> i32;
    }
    FixedOffset::east_opt(unsafe { ahead(unix as f64) })?.timestamp_opt(unix, 0).single()
}

#[cfg(target_family = "wasm")]
pub(crate) fn from_local(t: &NaiveDateTime) -> Option<i64> {
    let there = t.and_utc().timestamp();
    // The clocks may be put forward or back around then, so both sides are tried.
    let shows = |unix: i64| local(unix).is_some_and(|l| l.naive_local() == *t);
    [-86_400, 86_400].iter().filter_map(|d| Some(there - local(there + d)?.offset().local_minus_utc() as i64)).filter(|u| shows(*u)).min()
}

pub fn when(unix: i64, format: &str) -> String {
    local(unix).map_or(String::new(), |t| t.format(format).to_string())
}

/// What to say about the end of a subscription, and whether it needs attention.
pub fn subscription(end: i64, now: i64) -> (String, bool) {
    const DAY: i64 = 86_400;
    match end {
        0 => ("Subscription has no end date".into(), false),
        e if e <= now => (format!("Subscription ended {}", when(e, "%Y-%m-%d")), true),
        e if e < now + 14 * DAY => (format!("Subscription ends {} ({} days left)", when(e, "%Y-%m-%d"), (e - now) / DAY), true),
        e => (format!("Subscription until {}", when(e, "%Y-%m-%d")), false),
    }
}
