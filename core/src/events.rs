//! When an event is, read from the name of its channel. Every provider writes that in its own way, such as
//! "20:45 One v Two", "14/08 20.45", "Aug 14 8:45 PM ET" or "(2026-08-14 20:45:00)".
use chrono::{Datelike, Duration, FixedOffset, Local, NaiveDate, NaiveTime, TimeZone, Weekday};
use crate::store::Follow;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const MONTHS: [&str; 12] = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];
/// An event that began this long ago is over, in seconds.
const OVER: i64 = 4 * 3600;

/// Hours from UTC in winter, and who changes to summer time.
#[derive(Clone, Copy, PartialEq)]
enum Summer {
    No,
    Europe,
    America,
}

fn zone(word: &str) -> Option<(i32, Summer)> {
    Some(match word {
        "UTC" | "GMT" => (0, Summer::No),
        "UK" | "BST" => (0, Summer::Europe),
        "CET" | "CEST" => (1, Summer::Europe),
        "EET" | "EEST" => (2, Summer::Europe),
        // Many write EST all year round, and mean what the clocks there show.
        "ET" | "EST" | "EDT" => (-5, Summer::America),
        "CT" | "CDT" => (-6, Summer::America),
        "PT" | "PST" | "PDT" => (-8, Summer::America),
        _ => return None,
    })
}

fn is_summer(day: NaiveDate, who: Summer) -> bool {
    let last = |month, end| NaiveDate::from_ymd_opt(day.year(), month, end).map(|d| d - Duration::days(d.weekday().num_days_from_sunday() as i64));
    let nth = |month, n| NaiveDate::from_weekday_of_month_opt(day.year(), month, Weekday::Sun, n);
    let (from, to) = match who {
        Summer::No => return false,
        Summer::Europe => (last(3, 31), last(10, 31)),
        Summer::America => (nth(3, 2), nth(11, 1)),
    };
    from.is_some_and(|f| day >= f) && to.is_some_and(|t| day < t)
}

fn number(s: &str, most: usize) -> Option<u32> {
    (!s.is_empty() && s.len() <= most && s.bytes().all(|b| b.is_ascii_digit())).then(|| s.parse().ok()).flatten()
}

fn month(word: &str) -> Option<u32> {
    let word = word.to_lowercase();
    // "Mar" and "March", but not "Marseille".
    const REST: [&str; 12] = ["uary", "ruary", "ch", "il", "", "e", "y", "ust", "tember", "ober", "ember", "ember"];
    MONTHS.iter().zip(REST).position(|(m, rest)| word.strip_prefix(m).is_some_and(|r| r.is_empty() || r == rest || *m == "sep" && r == "t")).map(|m| m as u32 + 1)
}

/// "20:45", "20:45:00", "8:45pm" or "8pm". With `dots` also "20.45", which could be a day as well.
fn clock(word: &str, half: Option<bool>, dots: bool) -> Option<NaiveTime> {
    let low = word.to_lowercase();
    let (digits, own) = match (low.strip_suffix("pm"), low.strip_suffix("am")) {
        (Some(d), _) => (d, Some(true)),
        (_, Some(d)) => (d, Some(false)),
        _ => (low.as_str(), None),
    };
    let half = own.or(half);
    let mut parts = digits.split(if dots { '.' } else { ':' });
    let hour = number(parts.next()?, 2)?;
    let minute = match parts.next() {
        Some(m) if m.len() == 2 => number(m, 2)?,
        None if half.is_some() => 0,
        _ => return None,
    };
    if dots && parts.next().is_some() {
        return None;
    }
    let hour = match half {
        Some(late) if (1..=12).contains(&hour) => hour % 12 + if late { 12 } else { 0 },
        Some(_) => return None,
        None => hour,
    };
    NaiveTime::from_hms_opt(hour, minute, 0)
}

/// The day of these numbers that is the nearest to today, whatever comes first in them.
fn day(numbers: &[u32], today: NaiveDate) -> Option<NaiveDate> {
    let with = |year: Option<u32>, month: u32, day: u32| -> Vec<NaiveDate> {
        let years = match year {
            Some(y) => vec![if y < 100 { 2000 + y as i32 } else { y as i32 }],
            None => vec![today.year() - 1, today.year(), today.year() + 1],
        };
        years.into_iter().filter_map(|y| NaiveDate::from_ymd_opt(y, month, day)).collect()
    };
    let all = match *numbers {
        [y, m, d] if y > 1000 => with(Some(y), m, d),
        [a, b, y] => [with(Some(y), b, a), with(Some(y), a, b)].concat(),
        [a, b] => [with(None, b, a), with(None, a, b)].concat(),
        _ => vec![],
    };
    all.into_iter().min_by_key(|d| (*d - today).num_days().abs())
}

/// The moment that a name tells, if it tells the time of day.
pub fn moment(name: &str, now: i64) -> Option<i64> {
    // Most names of channels have nothing of the kind.
    if !name.bytes().any(|b| b.is_ascii_digit()) {
        return None;
    }
    let today = Local.timestamp_opt(now, 0).single()?.date_naive();
    let mut words: Vec<String> = vec![];
    for w in name.split(|c: char| c.is_whitespace() || "|()[],@;–—_".contains(c)) {
        // "2026-08-14T20:45", "20:45-22:45" and "start:20:45".
        let w = w.trim_matches(|c: char| !c.is_alphanumeric());
        let begins = w.trim_start_matches(|c: char| c.is_alphabetic());
        let w = begins.strip_prefix(':').unwrap_or(w);
        match w.split_once('T').filter(|(a, b)| a.ends_with(|c: char| c.is_ascii_digit()) && b.starts_with(|c: char| c.is_ascii_digit())) {
            Some((a, b)) => words.extend([a.to_string(), b.trim_end_matches('Z').to_string()]),
            None if w.contains(':') => words.extend(w.split('-').map(str::to_string)),
            None => words.push(w.to_string()),
        }
    }
    words.retain(|w| !w.is_empty());
    let half = |n: usize| match words.get(n).map(|w| w.to_lowercase()).as_deref() {
        Some("pm" | "p.m") => Some(true),
        Some("am" | "a.m") => Some(false),
        _ => None,
    };
    let (mut date, mut time) = (None, None);
    for (n, w) in words.iter().enumerate() {
        if !w.starts_with(|c: char| c.is_ascii_digit()) {
            continue;
        }
        if time.is_none() && let Some(t) = clock(w, half(n + 1), false) {
            time = Some((t, n));
            continue;
        }
        if date.is_some() {
            continue;
        }
        let bare = w.trim_end_matches(|c: char| c.is_alphabetic());
        // "14 Aug", "Aug 14th" and "14 August 2026".
        let after = words.get(n + 1).and_then(|w| month(w)).or_else(|| month(words.get(n.checked_sub(1)?)?));
        if let (Some(m), Some(d)) = (after, number(bare, 2)) {
            let year = words.get(n + 2).and_then(|y| number(y, 4)).filter(|y| (2000..2100).contains(y));
            date = day(&[vec![d, m], year.into_iter().collect()].concat(), today).filter(|f| f.day() == d);
            continue;
        }
        let parts: Vec<Option<u32>> = w.split(['/', '.', '-']).map(|p| number(p, 4)).collect();
        if let Some(numbers) = parts.into_iter().collect::<Option<Vec<u32>>>().filter(|p| p.len() == 3 || p.len() == 2 && !w.contains('-')) {
            date = day(&numbers, today);
        }
    }
    // "20.45" only where nothing else is the time, and "20.10" is a day unless there is one already.
    let (time, at) = time.or_else(|| words.iter().enumerate().find_map(|(n, w)| {
        let minutes = w.split('.').nth(1).and_then(|m| number(m, 2))?;
        clock(w, half(n + 1), true).filter(|_| minutes == 0 || minutes > 12).map(|t| (t, n))
    }))?;
    let of = words.iter().skip(at + 1).take(2).find_map(|w| zone(w));
    // The clock there can show another day than the one here.
    let shift = |day: NaiveDate| of.map(|(h, who)| FixedOffset::east_opt((h + is_summer(day, who) as i32) * 3600)).flatten();
    let whole = |day: NaiveDate| -> Option<i64> {
        let t = day.and_time(time);
        match shift(day) {
            Some(o) => o.from_local_datetime(&t).single().map(|t| t.timestamp()),
            None => Local.from_local_datetime(&t).earliest().map(|t| t.timestamp()),
        }
    };
    if let Some(day) = date {
        return whole(day);
    }
    // Without a day it is the next one, or began a few hours ago.
    (-1..=2).filter_map(|n| whole(today + Duration::days(n))).find(|t| *t > now - OVER)
}

/// Puts first what is on or comes next, then what tells no time, and last what is over.
pub fn sort<T: Copy>(all: &mut [T], name: impl Fn(T) -> String, now: i64) {
    all.sort_by_cached_key(|one| match moment(&name(*one), now) {
        Some(t) if t > now - OVER => (0, t),
        None => (1, 0),
        Some(t) => (2, -t),
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(day: &str, time: &str) -> i64 {
        let t = chrono::NaiveDateTime::parse_from_str(&format!("{day} {time}"), "%Y-%m-%d %H:%M").unwrap();
        Local.from_local_datetime(&t).earliest().unwrap().timestamp()
    }

    #[test]
    fn times_in_names() {
        let now = at("2026-08-14", "18:00");
        let read = |name: &str| moment(name, now);
        for name in ["20:45 Reds v Blues", "Events 3 | 20:45 | Reds - Blues", "Reds - Blues 20:45-22:45", "Reds v Blues 8:45 PM", "Reds v Blues 8:45pm", "Reds v Blues (14.08 20:45)", "14/08 20:45 Reds v Blues", "08/14 20:45 Reds", "Fri 14 Aug 20:45: Reds", "Reds @ Aug 14 8:45 PM", "August 14th, 2026 20:45", "EVENT 12: Reds (2026-08-14 20:45:00)", "Reds start:2026-08-14 20:45:00 stop:2026-08-14 23:00:00", "2026-08-14T20:45Z Reds", "14.8. klo 20.45 Reds", "Reds 20.45", "Reds HD 14-08-2026 20:45 1080p 50fps", "14.08.26 20:45"] {
            assert_eq!(read(name), Some(at("2026-08-14", "20:45")), "{name}");
        }
        // Without a day it is the next one, unless it has begun not long ago.
        assert_eq!(read("Reds 00:30"), Some(at("2026-08-15", "00:30")));
        assert_eq!(read("Reds 15:00"), Some(at("2026-08-14", "15:00")));
        assert_eq!(read("Reds 13:00"), Some(at("2026-08-15", "13:00")));
        assert_eq!(read("8pm Reds"), Some(at("2026-08-14", "20:00")));
        assert_eq!(read("12:30 AM Reds"), Some(at("2026-08-15", "00:30")));
        assert_eq!(read("Reds 13/08 20:45"), Some(at("2026-08-13", "20:45")));
        assert_eq!(moment("Reds 02/01 20:45", at("2026-12-30", "12:00")), Some(at("2027-01-02", "20:45")));
        // Numbers that are no times.
        for name in ["Sport 1", "Film 24/7", "Reds 2-1 Blues", "Channel 5.1", "Sport 4K 50fps", "Formula 1", "Reds 14.08", "Radio 99.5", "Series 12 of 24", "25:61", "", "Cinema 20.10"] {
            assert_eq!(read(name), None, "{name}");
        }
        // Clocks of other countries: 8:45 PM in New York is 00:45 UTC in summer, and 01:45 in winter.
        let utc = |s: &str| chrono::NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M").unwrap().and_utc().timestamp();
        assert_eq!(read("Reds Aug 14 8:45 PM ET"), Some(utc("2026-08-15 00:45")));
        assert_eq!(read("Reds 14/08 20:45 CET"), Some(utc("2026-08-14 18:45")));
        assert_eq!(read("Reds 14/08 20:45 UK"), Some(utc("2026-08-14 19:45")));
        assert_eq!(read("Reds 14/08 20:45 (UTC)"), Some(utc("2026-08-14 20:45")));
        assert_eq!(moment("Reds 14/01 8:45 PM EST", at("2027-01-10", "12:00")), Some(utc("2027-01-15 01:45")));
        assert_eq!(moment("Reds 14/01 20:45 CET", at("2027-01-10", "12:00")), Some(utc("2027-01-14 19:45")));

        let mut all = ["Reds 24/7", "Reds 13/08 20:45", "Reds 21:00", "Reds studio", "Reds 12/08 20:45", "Reds 15/08 12:00", "Reds 17:00"];
        sort(&mut all, |n| n.to_string(), now);
        assert_eq!(all, ["Reds 17:00", "Reds 21:00", "Reds 15/08 12:00", "Reds 24/7", "Reds studio", "Reds 13/08 20:45", "Reds 12/08 20:45"]);
    }
}

/// Names are kept for so long after the provider has taken them away, in case they come back.
const GONE: i64 = 14 * 86_400;

/// The events that were found by what the user follows, to tell when one is new.
#[derive(Serialize, Deserialize, Default, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Met {
    pub follows: Vec<Follow>,
    /// By name, since the provider often gives the same channel to one event after the other, and when it
    /// was last there.
    pub names: BTreeMap<String, i64>,
}

impl Met {
    /// Takes in what is there now: each name, and which of `follows` have found it. Returns those that are
    /// new, but not what something finds that is itself new here.
    pub fn meet(&mut self, follows: &[Follow], found: &[(String, Vec<Follow>)], now: i64) -> Vec<String> {
        let mut new = vec![];
        for (name, by) in found {
            let known = self.names.contains_key(name);
            if !known && by.iter().any(|f| self.follows.contains(f)) && moment(name, now).is_none_or(|t| t > now - OVER) {
                new.push(name.clone());
            }
            // Not each time, so that the file need not be written each time.
            if self.names.get(name).is_none_or(|t| now - t > 86_400) {
                self.names.insert(name.clone(), now);
            }
        }
        self.names.retain(|_, t| now - *t < GONE);
        self.follows = follows.to_vec();
        new
    }
}

/// What to tell about them, in a line.
pub fn news(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => format!("New in what you follow: {one}"),
        [one, two] => format!("2 new in what you follow: {one}, and {two}"),
        [one, two, rest @ ..] => format!("{} new in what you follow: {one}, {two}, and {} more", names.len(), rest.len()),
    }
}
