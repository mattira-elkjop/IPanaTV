//! Programmes that have been shown already, from providers that keep them. The provider is asked for
//! the time of the programme, so a jump or going on later means asking for another time.
use crate::accounts::Account;
use crate::data::{self, Playlist};
use crate::{info, net, now, when};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

/// What the provider's own list tells about the channels it keeps.
#[derive(Serialize, Deserialize, Default, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Kept {
    /// Days, by the provider's number of the channel.
    pub days: BTreeMap<u64, u8>,
    /// Days, by the channel's name in the TV guide in small letters. So long the guide goes back.
    pub guides: BTreeMap<String, u8>,
    /// Seconds that the server's clock is ahead of UTC. The addresses use its time.
    pub clock: i64,
    /// The provider has told about each of its channels, so those that are not in `days` are not kept.
    pub told: bool,
    /// Channels that it says are kept, but has sent nothing of: the programmes that were tried, by
    /// their start, and when that was last. By the key of the channel.
    pub refused: BTreeMap<String, (Vec<i64>, i64)>,
}

/// So many programmes have to be refused, for so many seconds. A single one can have other reasons.
const REFUSALS: usize = 2;
const REFUSED: i64 = 7 * 86_400;

/// The guide goes back no further than this, for the sake of memory.
const GUIDE_DAYS: u8 = 7;

impl Kept {
    pub fn load(account: &Account) -> Self {
        info::load(&account.kept_file()).unwrap_or_default()
    }

    /// Asks the provider. It takes one more request with every refresh, for Xtream logins only.
    pub fn fetch(account: &Account, list: &Playlist) -> Self {
        let mut kept = Kept { refused: Self::load(account).refused, ..Default::default() };
        kept.refused.retain(|_, r| now() - r.1 < REFUSED);
        if let Some(status) = account.status_link() {
            let answer = net::fetch_small(&status).unwrap_or_default();
            kept.clock = clock(&answer).unwrap_or(Self::load(account).clock);
            if let Ok(json) = net::fetch_bytes(&format!("{status}&action=get_live_streams")) {
                kept.read(&json);
            }
        }
        for n in 0..list.len() {
            if let Some((days, ..)) = list.past(n) {
                kept.note(list.item(n).guide_id, days);
            }
        }
        if kept != Self::load(account) {
            info::save(&account.kept_file(), &kept);
        }
        kept
    }

    /// Whether a programme of the past did play. Returns whether something has changed.
    pub fn tried(&mut self, channel: &str, start: i64, played: bool, now: i64) -> bool {
        if played {
            return self.refused.remove(channel).is_some();
        }
        let r = self.refused.entry(channel.into()).or_default();
        if now - r.1 >= REFUSED {
            r.0.clear();
        }
        r.1 = now;
        if !r.0.contains(&start) && r.0.len() < REFUSALS {
            r.0.push(start);
        }
        true
    }

    pub fn is_refused(&self, channel: &str, now: i64) -> bool {
        self.refused.get(channel).is_some_and(|r| r.0.len() >= REFUSALS && now - r.1 < REFUSED)
    }

    fn note(&mut self, guide: &str, days: u8) {
        if !guide.is_empty() {
            let known = self.guides.entry(guide.to_lowercase()).or_default();
            *known = days.min(GUIDE_DAYS).max(*known);
        }
    }

    pub fn read(&mut self, json: &[u8]) {
        #[derive(Deserialize, Default)]
        #[serde(default)]
        struct Entry {
            stream_id: Value,
            epg_channel_id: Value,
            tv_archive: Value,
            tv_archive_duration: Value,
        }
        let number = |v: &Value| v.as_u64().or(v.as_str().and_then(|s| s.trim().parse().ok())).unwrap_or(0);
        let all = serde_json::from_slice::<Vec<Entry>>(json).unwrap_or_default();
        self.told = !all.is_empty();
        for e in all {
            // Kept for 0 days is not kept. One that does not say how long has a day at least.
            let long = if e.tv_archive_duration.is_null() { 1 } else { number(&e.tv_archive_duration) };
            let (id, days) = (number(&e.stream_id), long.min(30) as u8);
            if id > 0 && days > 0 && number(&e.tv_archive) > 0 {
                self.days.insert(id, days);
                self.note(e.epg_channel_id.as_str().unwrap_or(""), days);
            }
        }
    }
}

/// How far the server's clock is ahead of UTC, from what it tells about itself.
pub fn clock(status: &[u8]) -> Option<i64> {
    let v: Value = serde_json::from_slice(status).ok()?;
    let server = v.get("server_info")?;
    let utc = server["timestamp_now"].as_i64().or(server["timestamp_now"].as_str().and_then(|s| s.parse().ok()))?;
    let own = chrono::NaiveDateTime::parse_from_str(server["time_now"].as_str()?, "%Y-%m-%d %H:%M:%S").ok()?.and_utc().timestamp();
    // All zones differ by whole quarters of an hour.
    Some((own - utc + 450).div_euclid(900) * 900).filter(|c| c.abs() <= 15 * 3600)
}

/// A programme of the past in the watch history: "account/past/1798452000-1798455600/live/77".
pub fn key(channel: &str, start: i64, stop: i64) -> Option<String> {
    let (account, rest) = channel.split_once('/')?;
    Some(format!("{account}/past/{start}-{stop}/{rest}"))
}

/// The channel, the start and the stop in such a key.
pub fn read_key(key: &str) -> Option<(String, i64, i64)> {
    let mut parts = key.splitn(4, '/');
    let (account, mark, times, rest) = (parts.next()?, parts.next()?, parts.next()?, parts.next()?);
    let (start, stop) = times.split_once('-')?;
    let (start, stop) = (start.parse().ok()?, stop.parse().ok()?);
    (mark == "past" && stop > start).then(|| (format!("{account}/{rest}"), start, stop))
}

/// Where a programme of the past is, for those who watch it.
#[derive(PartialEq, Debug)]
pub struct Aired {
    /// When this was on, and how far that is from the live moment while the programme still goes on.
    pub note: String,
    /// The last place that there is something of, in milliseconds. The programme may still be on.
    pub most: i64,
    pub channel: String,
}

/// What to tell about the place `at` of this key of the history. Nothing if it is no programme of the past.
pub fn aired(key: &str, at: i64, now: i64) -> Option<Aired> {
    let (channel, start, stop) = read_key(key)?;
    let moment = start + at.max(0) / 1000;
    let day = if when(moment, "%F") == when(now, "%F") { String::new() } else if now - moment < 6 * 86_400 { when(moment, "%A ") } else { when(moment, "%d %b ") };
    let mut note = format!("Was on {}at {}", if day.is_empty() { day } else { format!("on {day}") }, when(moment, "%H:%M"));
    if now < stop {
        note += &format!(", {} behind live", crate::library::length((now - moment).max(60) as u32));
    }
    Some(Aired { note, most: ((stop.min(now - EDGE) - start) * 1000).max(0), channel })
}

/// What was shown less than so many seconds ago may not be kept yet.
pub const EDGE: i64 = 30;

/// Kinds whose addresses come from the channel's own.
const OWN: [&str; 7] = ["shift", "timeshift", "flussonic", "flussonic-hls", "flussonic-ts", "fs", "append"];

/// For how many days the provider keeps what this channel shows. 0 if it does not, or if there is no
/// way to ask for it.
pub fn days(list: &Playlist, account: &Account, kept: &Kept, n: usize) -> u8 {
    let listed = list.past(n);
    if let Some((days, kind, form)) = listed {
        let kind = kind.to_lowercase();
        if !form.is_empty() && kind != "xc" || OWN.contains(&kind.as_str()) {
            return days;
        }
    }
    if listed.is_none() && kept.days.is_empty() || !list.item(n).is_live() {
        return 0;
    }
    // The rest is asked for by the provider's number, and its own list knows better than the playlist,
    // which often marks every channel.
    let Some(id) = info::number(&data::key(&account.id, list.item(n).url)) else { return 0 };
    let known = kept.days.get(&id).copied();
    match listed {
        Some((days, ..)) if !kept.told && account.status_link().is_some() => known.unwrap_or(days),
        _ => known.unwrap_or(0),
    }
}

/// The address for watching a channel from `from` to `stop`, and the time at which that really begins.
pub fn link(list: &Playlist, account: &Account, kept: &Kept, n: usize, from: i64, stop: i64, now: i64) -> Option<(String, i64)> {
    let url = list.item(n).url;
    let (_, kind, form) = list.past(n).unwrap_or_default();
    let kind = kind.to_lowercase();
    if !form.is_empty() && kind != "xc" {
        let whole = if kind == "append" || !data::is_web_link(form) { format!("{url}{form}") } else { form.to_string() };
        return Some((fill(&whole, from, stop, now), from)).filter(|l| !account.leaks(&l.0));
    }
    match kind.as_str() {
        "shift" | "timeshift" => Some((format!("{url}{}utc={from}&lutc={now}", if url.contains('?') { '&' } else { '?' }), from)),
        "flussonic" | "flussonic-hls" | "flussonic-ts" | "fs" => {
            let (path, query) = url.split_once('?').map_or((url, String::new()), |(p, q)| (p, format!("?{q}")));
            let (base, file) = path.rsplit_once('/')?;
            let file = if file.ends_with(".m3u8") { format!("archive-{from}-{}.m3u8", stop - from) } else { format!("timeshift_abs-{from}.ts") };
            Some((format!("{base}/{file}{query}"), from))
        }
        _ => {
            let id = info::number(&data::key(&account.id, url))?;
            let status = account.status_link()?;
            let (server, query) = status.split_once("/player_api.php?username=")?;
            let (user, password) = query.split_once("&password=")?;
            // Whole minutes, by the server's clock.
            let from = from - from.rem_euclid(60);
            let at = chrono::DateTime::from_timestamp(from + kept.clock, 0)?.format("%Y-%m-%d:%H-%M");
            let minutes = (stop - from + 59) / 60;
            Some((format!("{server}/timeshift/{user}/{password}/{minutes}/{at}/{id}.ts"), from))
        }
    }
}

/// Fills in the times where a playlist's address has a place for them.
fn fill(form: &str, from: i64, stop: i64, now: i64) -> String {
    let date = |f: &str| chrono::DateTime::from_timestamp(from, 0).map_or(String::new(), |t| t.format(f).to_string());
    let mut out = String::new();
    let mut rest = form;
    while let Some(at) = rest.find('{') {
        let Some(end) = rest[at..].find('}').map(|e| at + e) else { break };
        let (name, by) = rest[at + 1..end].split_once(':').map_or((&rest[at + 1..end], 1), |(n, by)| (n, by.parse().unwrap_or(1).max(1)));
        let value = match name {
            "utc" | "start" => from.to_string(),
            "utcend" | "end" => stop.to_string(),
            "lutc" | "now" | "timestamp" => now.to_string(),
            "duration" => ((stop - from) / by).to_string(),
            "offset" => ((now - from) / by).to_string(),
            "Y" => date("%Y"),
            "m" => date("%m"),
            "d" => date("%d"),
            "H" => date("%H"),
            "M" => date("%M"),
            "S" => date("%S"),
            _ => rest[at..=end].to_string(),
        };
        out.push_str(rest[..at].strip_suffix('$').unwrap_or(&rest[..at]));
        out.push_str(&value);
        rest = &rest[end + 1..];
    }
    out + rest
}
