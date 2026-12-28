//! Programmes that have been shown already, from providers that keep them. The provider is asked for
//! the time of the programme, so a jump or going on later means asking for another time.
use crate::accounts::Account;
use crate::data::{self, Playlist};
use crate::{info, net};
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
}

/// The guide goes back no further than this, for the sake of memory.
const GUIDE_DAYS: u8 = 7;

impl Kept {
    pub fn load(account: &Account) -> Self {
        info::load(&account.kept_file()).unwrap_or_default()
    }

    /// Asks the provider. It takes one more request with every refresh, for Xtream logins only.
    pub fn fetch(account: &Account, list: &Playlist) -> Self {
        let mut kept = Kept::default();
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
        for e in serde_json::from_slice::<Vec<Entry>>(json).unwrap_or_default() {
            let (id, days) = (number(&e.stream_id), number(&e.tv_archive_duration).clamp(1, 30) as u8);
            if id > 0 && number(&e.tv_archive) > 0 {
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

/// For how many days the provider keeps what this channel shows. 0 if it does not.
pub fn days(list: &Playlist, account: &Account, kept: &Kept, n: usize) -> u8 {
    if let Some((days, ..)) = list.past(n) {
        return days;
    }
    if kept.days.is_empty() || !list.item(n).is_live() {
        return 0;
    }
    info::number(&data::key(&account.id, list.item(n).url)).and_then(|id| kept.days.get(&id)).copied().unwrap_or(0)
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
