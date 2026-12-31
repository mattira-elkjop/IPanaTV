//! What IPanaTV is on every system: playlists, the TV guide, series, the watch history, downloads and
//! what is saved. It knows nothing of a window, a remote control or a video engine.
pub mod accounts;
pub mod data;
pub mod drive;
pub mod episodes;
pub mod events;
pub mod finder;
pub mod guide;
pub mod info;
pub mod intro;
pub mod library;
pub mod media;
pub mod names;
pub mod net;
pub mod order;
pub mod past;
pub mod phone;
pub mod place;
pub mod portal;
pub mod rates;
pub mod ratings;
pub mod recorder;
pub mod rewind;
pub mod schedule;
pub mod secret;
pub mod share;
pub mod shows;
pub mod skip;
pub mod store;
pub mod stream;
pub mod sync;
#[cfg(test)]
mod tests;
pub mod themes;
pub mod tv;
pub mod wiki;

use chrono::{Local, TimeZone};

pub fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

pub fn when(unix: i64, format: &str) -> String {
    Local.timestamp_opt(unix, 0).single().map_or(String::new(), |t| t.format(format).to_string())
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
