//! Whether a film can be watched at the speed the provider sends it: its length, read from the
//! start of the file, and how long a download must run before watching without stops.
use std::time::{Duration, Instant};

/// How much of a file is needed at most to find its length.
pub const START: usize = 4 << 20;

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Length {
    #[default]
    Unknown,
    /// In milliseconds.
    Ms(i64),
    /// The file's index is at its end, so it only plays once it is complete.
    AtEnd,
}

/// Finds the length in the first bytes of an MKV or MP4 file.
pub fn length(start: &[u8]) -> Length {
    if start.starts_with(&[0x1a, 0x45, 0xdf, 0xa3]) {
        matroska(start).map_or(Length::Unknown, Length::Ms)
    } else if start.get(4..8) == Some(b"ftyp") {
        mp4(start)
    } else {
        Length::Unknown
    }
}

fn number(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0, |n, b| n << 8 | *b as u64)
}

/// The id or size at the start of `d`, and how many bytes it takes. An id keeps its length marker.
fn vint(d: &[u8], id: bool) -> Option<(u64, usize)> {
    let len = d.first()?.leading_zeros() as usize + 1;
    if len > 8 {
        return None;
    }
    let n = number(d.get(..len)?);
    Some((if id { n } else { n & ((1 << (7 * len)) - 1) }, len))
}

fn matroska(d: &[u8]) -> Option<i64> {
    let (mut at, mut scale, mut ticks) = (0, 1_000_000, None);
    let mut info_end = usize::MAX;
    while at < info_end.min(d.len()) {
        let (id, a) = vint(&d[at..], true)?;
        let (size, b) = vint(&d[at + a..], false)?;
        at += a + b;
        let end = at.saturating_add(usize::try_from(size).ok()?);
        match id {
            0x18538067 => continue, // Segment: look inside
            0x1549a966 => {
                info_end = end; // Info: look inside
                continue;
            }
            0x1f43b675 => return None, // the film itself begins
            0x2ad7b1 => scale = number(d.get(at..end)?),
            0x4489 => ticks = match d.get(at..end)? {
                v @ [_, _, _, _] => Some(f32::from_be_bytes(v.try_into().unwrap()) as f64),
                v => Some(f64::from_be_bytes(v.try_into().ok()?)),
            },
            _ => {}
        }
        at = end;
    }
    ticks.map(|t| (t * scale as f64 / 1e6) as i64).filter(|ms| *ms > 0)
}

fn mp4(d: &[u8]) -> Length {
    let mut at = 0;
    while let Some(head) = d.get(at..at + 8) {
        let size = match number(&head[..4]) {
            1 => d.get(at + 8..at + 16).map_or(0, number),
            n => n,
        };
        match &head[4..] {
            b"mdat" => return Length::AtEnd,
            b"moov" => {
                // Its first part is normally "mvhd", which holds the length.
                let Some(p) = d[at..].windows(4).take(4096).position(|w| w == b"mvhd") else { return Length::Unknown };
                let v = &d[at + p + 4..];
                let (scale, ticks) = if v.first() == Some(&1) { (v.get(20..24), v.get(24..32)) } else { (v.get(12..16), v.get(16..20)) };
                let (Some(scale), Some(ticks)) = (scale.map(number), ticks.map(number)) else { return Length::Unknown };
                return if scale > 0 && ticks > 0 { Length::Ms((ticks as f64 * 1000.0 / scale as f64) as i64) } else { Length::Unknown };
            }
            _ if size < 8 => break,
            _ => at = at.saturating_add(usize::try_from(size).unwrap_or(usize::MAX)).min(usize::MAX - 16),
        }
    }
    Length::Unknown
}

/// Bytes per second a film needs on average.
pub fn needed(size: u64, length: i64) -> f64 {
    if length > 0 { size as f64 * 1000.0 / length as f64 } else { 0.0 }
}

/// Seconds until a film that is being downloaded can be watched from `from` (in milliseconds) to
/// its end without catching up with the download. Zero means now; None means it can't be told yet.
pub fn wait(have: u64, size: u64, rate: f64, length: i64, from: i64) -> Option<f64> {
    /// Room for a connection that gets somewhat slower.
    const MARGIN: f64 = 0.85;
    /// Milliseconds that must be there in any case.
    const AHEAD: i64 = 60_000;
    if size > 0 && have >= size {
        return Some(0.0);
    }
    if size == 0 || length <= 0 || rate <= 0.0 {
        return None;
    }
    let (rate, left) = (rate * MARGIN, (size - have) as f64);
    let at_end = left / rate - (length - from).max(0) as f64 / 1000.0;
    let at_start = ((from + AHEAD).min(length) as f64 / 1000.0 * needed(size, length) - have as f64).min(left) / rate;
    Some(at_end.max(at_start).max(0.0))
}

/// Megabytes per second, as shown to the user.
pub fn speed(rate: f64) -> String {
    format!("{:.1} MB/s", rate / 1e6)
}

pub fn minutes(seconds: f64) -> String {
    let m = (seconds / 60.0).ceil() as i64;
    match m {
        ..=1 => "a minute".into(),
        2..=90 => format!("{m} minutes"),
        _ => format!("{} h {} min", m / 60, m % 60),
    }
}

/// What a speed check means for a film.
pub fn verdict(rate: f64, size: u64, length: i64) -> String {
    let need = needed(size, length);
    if size == 0 || need == 0.0 {
        return format!("Your provider sends {}. This file doesn't tell how much it needs.", speed(rate));
    }
    let facts = format!("Your provider sends {}, and this film needs {} on average.", speed(rate), speed(need));
    let advice = if rate >= need * 1.3 {
        "It should play well.".to_string()
    } else if rate >= need {
        "That is just enough. A larger buffer helps, or download it first.".into()
    } else {
        let wait = wait(0, size, rate, length, 0).map(minutes).unwrap_or_default();
        format!("It will stop to buffer. Choose a lighter version, or download it: it can be watched after about {wait}.")
    };
    format!("{facts} {advice}")
}

/// Notices when a stream stops to wait for more video. A wait after a jump, a pause or the start is
/// normal and says nothing about the stream, so it is shown but not counted.
pub struct Flow {
    /// The last new position, and when it came.
    moved: (i64, Instant),
    /// How long it has played since the last jump, pause or start.
    played: Duration,
    pub waiting: bool,
    stops: Vec<Instant>,
}

impl Flow {
    /// So long it has to play before a wait counts.
    const SETTLED: Duration = Duration::from_secs(10);
    /// Two stops an hour apart are nothing to warn about.
    const REMEMBERED: Duration = Duration::from_secs(600);

    pub fn new(now: Instant) -> Self {
        Self { moved: (0, now), played: Duration::ZERO, waiting: false, stops: vec![] }
    }
    /// The next wait is no fault of the stream.
    pub fn interrupted(&mut self, now: Instant) {
        (self.moved.1, self.played, self.waiting) = (now, Duration::ZERO, false);
    }
    /// Call this often while it plays, with the position in milliseconds.
    pub fn playing(&mut self, now: Instant, position: i64) {
        let gap = now - self.moved.1;
        if position != self.moved.0 {
            if !self.waiting {
                self.played += gap;
            }
            (self.moved, self.waiting) = ((position, now), false);
        } else if !self.waiting && gap > Duration::from_secs(2) {
            self.waiting = true;
            if self.played >= Self::SETTLED {
                self.stops.push(now);
            }
        }
    }
    /// How often it has stopped lately.
    pub fn stops(&self, now: Instant) -> usize {
        self.stops.iter().filter(|t| now - **t < Self::REMEMBERED).count()
    }
}
