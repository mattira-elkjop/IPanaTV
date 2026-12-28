//! Finds the intro of a series by its sound. The level meter in VLC tells how loud the episode is,
//! many times a second. A stretch that the opening minutes of two episodes share is the intro, and
//! the next episode is compared with it while it plays. Nothing extra is fetched for this.
use serde::{Deserialize, Serialize};

/// Milliseconds for each level that is kept.
pub const STEP: i64 = 50;
/// The opening part of an episode in which an intro is looked for: 12 minutes.
const MOST: usize = 12 * 60 * 20;
/// An intro is at least 15 seconds and at most 2.5 minutes. More in common is the same episode.
const SHORT: usize = 15 * 20;
const LONG: usize = 150 * 20;
/// Levels compared at a time, 8 seconds, and how much alike they must be.
const WINDOW: usize = 160;
const ALIKE: f32 = 0.8;
/// Half of the stretch whose average is taken away, because episodes are not equally loud.
const AROUND: usize = 20;
/// How far apart levels in an intro may be on average, on a logarithmic scale.
const APART: f32 = 0.25;
/// How far apart a single level may be and still speak for the intro.
const CLOSE: f32 = 0.12;
/// Kept on both sides of an intro.
const MARGIN: usize = 2 * AROUND;
/// A saved level is one character, from this one on. A space is a level that is not known.
const FIRST: u8 = b'#';
const SHADES: f32 = 91.0;
const SHADE: f32 = 0.08;

/// How loud an episode is, from its beginning. It says nothing about what is heard.
#[derive(Clone, Default, Serialize, Deserialize, PartialEq, Debug)]
#[serde(transparent)]
pub struct Levels(String);

/// The same while it is being recorded.
#[derive(Default)]
pub struct Recorder(Vec<u8>);

impl Recorder {
    /// `peak` is the highest sample at this time, 1.0 being the loudest there is.
    pub fn add(&mut self, time: i64, peak: f32) {
        let at = (time.max(0) / STEP) as usize;
        if at >= MOST {
            return;
        }
        if self.0.len() <= at {
            self.0.resize(at + 1, b' ');
        }
        let shade = (((peak.max(0.0) + 1e-3).ln() + 7.0) / SHADE).round().clamp(0.0, SHADES) as u8;
        self.0[at] = self.0[at].max(FIRST + shade);
    }
    /// Goes on with what was heard before.
    pub fn again(levels: &Levels) -> Self {
        Self(levels.0.clone().into_bytes())
    }
    pub fn levels(&self) -> Levels {
        Levels(String::from_utf8_lossy(&self.0).into_owned())
    }
    /// Seconds that have been heard.
    pub fn heard(&self) -> usize {
        self.0.iter().filter(|b| **b != b' ').count() / 20
    }
    /// The last levels up to a moment, with room for the averages.
    fn latest(&self, time: i64) -> &[u8] {
        let end = ((time.max(0) / STEP) as usize + 1).min(self.0.len());
        &self.0[end.saturating_sub(WINDOW + 2 * AROUND)..end]
    }
}

/// Logarithmic levels. NaN where nothing is known, except in gaps so small that they are only
/// due to how the sound is cut up.
fn values(bytes: &[u8]) -> Vec<f32> {
    let mut out: Vec<f32> = bytes.iter().map(|b| if *b < FIRST { f32::NAN } else { (*b - FIRST) as f32 * SHADE }).collect();
    for n in 1..out.len() {
        let known = |m: usize| bytes.get(m).is_some_and(|b| *b >= FIRST);
        if !known(n) && (known(n - 1) || n > 1 && known(n - 2)) && (known(n + 1) || known(n + 2)) {
            out[n] = out[n - 1];
        }
    }
    out
}

/// The levels without their average nearby.
fn shape(values: &[f32]) -> Vec<f32> {
    let mut sums = vec![(0f64, 0u32)];
    for v in values {
        let (sum, count) = sums[sums.len() - 1];
        sums.push(if v.is_nan() { (sum, count) } else { (sum + *v as f64, count + 1) });
    }
    let average = |n: usize| {
        let (a, b) = (sums[n.saturating_sub(AROUND)], sums[(n + AROUND + 1).min(values.len())]);
        if b.1 - a.1 > AROUND as u32 / 2 { ((b.0 - a.0) / (b.1 - a.1) as f64) as f32 } else { f32::NAN }
    };
    values.iter().enumerate().map(|(n, v)| v - average(n)).collect()
}

/// A stretch prepared for comparing: around zero, and of length one. None if it is too even, or
/// not all known.
fn prepared(part: &[f32]) -> Option<Vec<f32>> {
    let mean = part.iter().sum::<f32>() / part.len() as f32;
    let size = part.iter().map(|v| (v - mean) * (v - mean)).sum::<f32>();
    // NaN is refused as well.
    (size > 0.15 * 0.15 * part.len() as f32).then(|| part.iter().map(|v| (v - mean) / size.sqrt()).collect())
}

/// Where in `all` a prepared stretch fits best, and how well (1 is the same).
fn best(all: &[f32], part: &[f32]) -> Option<(usize, f32)> {
    let mut found: Option<(usize, f32)> = None;
    for (n, w) in all.windows(part.len()).enumerate() {
        // Eight sums side by side, which the processor does at once.
        let (mut dot, mut sum, mut square) = ([0f32; 8], [0f32; 8], [0f32; 8]);
        for (w, p) in w.chunks_exact(8).zip(part.chunks_exact(8)) {
            for i in 0..8 {
                dot[i] += w[i] * p[i];
                sum[i] += w[i];
                square[i] += w[i] * w[i];
            }
        }
        let [dot, sum, square] = [dot, sum, square].map(|s| s.iter().sum::<f32>());
        let size = square - sum * sum / part.len() as f32;
        let like = dot / size.sqrt();
        if size > 0.01 && like > found.map_or(0.0, |f| f.1) {
            found = Some((n, like));
        }
    }
    found
}

fn middle(mut values: Vec<f32>) -> f32 {
    values.retain(|v| !v.is_nan());
    values.sort_by(f32::total_cmp);
    values.get(values.len() / 2).copied().unwrap_or(0.0)
}

/// A stretch that two episodes share: where it begins in each, and how long it is.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Shared {
    pub a: usize,
    pub b: usize,
    pub length: usize,
}

/// The longest stretch that both have.
pub fn shared(a: &Levels, b: &Levels) -> Option<Shared> {
    let (a, b) = (values(a.0.as_bytes()), values(b.0.as_bytes()));
    let (shape_a, shape_b) = (shape(&a), shape(&b));
    // For each offset between the episodes, the places where they are alike.
    let mut alike: Vec<(i64, usize)> = vec![];
    for at in (0..shape_b.len().saturating_sub(WINDOW)).step_by(20) {
        if let Some(part) = prepared(&shape_b[at..at + WINDOW])
            && let Some((n, like)) = best(&shape_a, &part)
            && like > ALIKE
        {
            alike.push((n as i64 - at as i64, at));
        }
    }
    let count = |o: i64| alike.iter().filter(|x| (x.0 - o).abs() <= 1).count();
    let offset = alike.iter().map(|x| x.0).max_by_key(|o| (count(*o), alike.iter().filter(|x| x.0 == *o).count()))?;
    let places: Vec<usize> = alike.iter().filter(|x| (x.0 - offset).abs() <= 1).map(|x| x.1).collect();
    if places.len() < 3 {
        return None;
    }
    let (start, end) = extent(&a, &b, offset, &places)?;
    // Most of it must be alike in its rise and fall, and not only about as loud.
    let within = places.iter().filter(|p| (start..end).contains(p)).count() * 20;
    if within * 10 < (end - start).saturating_sub(WINDOW) * 6 {
        return None;
    }
    Some(Shared { a: (start as i64 + offset) as usize, b: start, length: end - start })
}

/// The exact limits: as long as the levels, apart from one being louder all along, stay close.
fn extent(a: &[f32], b: &[f32], offset: i64, places: &[usize]) -> Option<(usize, usize)> {
    let before = (-offset).max(0) as usize;
    let there = |n: usize| usize::try_from(n as i64 + offset).ok().and_then(|n| a.get(n)).copied().unwrap_or(f32::NAN);
    let louder = middle(places.iter().flat_map(|p| *p..*p + WINDOW).map(|n| there(n) - b[n]).collect());
    // The stretch with the highest sum, where what is close counts for it and the rest against it.
    let (mut sum, mut from, mut best) = (0f32, before, (0f32, 0, 0));
    for (n, v) in b.iter().enumerate().skip(before) {
        // The edges of a sound may fall into the next step.
        let near = [n.wrapping_sub(1), n, n + 1].into_iter().map(|m| (there(m) - v - louder).abs()).fold(f32::NAN, f32::min);
        sum += if near.is_nan() { -0.1 } else { CLOSE - near.min(0.75) };
        if sum <= 0.0 {
            (sum, from) = (0.0, n + 1);
        } else if sum > best.0 {
            best = (sum, from, n + 1);
        }
    }
    let (_, from, to) = best;
    places.iter().any(|p| (from..to).contains(p)).then_some((from, to))
}

/// The sound of an intro.
#[derive(Clone, Default, Serialize, Deserialize, PartialEq, Debug)]
#[serde(default)]
pub struct Intro {
    levels: Levels,
    /// Where it begins and ends in the levels.
    from: usize,
    to: usize,
}

/// An intro ready to be compared with what is heard.
pub struct Sample {
    values: Vec<f32>,
    shape: Vec<f32>,
    to: usize,
}

impl Intro {
    fn cut(from: &Levels, start: usize, length: usize) -> Intro {
        let first = start.saturating_sub(MARGIN);
        let last = (start + length + MARGIN).min(from.0.len());
        Intro { levels: Levels(from.0[first..last].into()), from: start - first, to: start - first + length }
    }
    pub fn sample(&self) -> Sample {
        let values = values(self.levels.0.as_bytes());
        Sample { shape: shape(&values), to: self.to.min(values.len()), values }
    }
}

impl Sample {
    /// If the intro is being heard, how many milliseconds are left of it at this moment.
    pub fn left(&self, heard: &Recorder, time: i64) -> Option<i64> {
        if time / STEP >= MOST as i64 {
            return None;
        }
        let latest = values(heard.latest(time));
        if latest.len() < WINDOW + 2 * AROUND {
            return None;
        }
        let here = AROUND..AROUND + WINDOW;
        let (at, like) = best(&self.shape, &prepared(&shape(&latest)[here.clone()])?)?;
        let (there, latest) = (&self.values[at..at + WINDOW], &latest[here]);
        let louder = middle(there.iter().zip(latest).map(|(a, b)| a - b).collect());
        let apart = there.iter().zip(latest).map(|(a, b)| (a - b - louder).abs()).sum::<f32>() / WINDOW as f32;
        let left = self.to as i64 - (at + WINDOW + AROUND) as i64;
        (like > ALIKE && apart < APART).then_some(left * STEP)
    }
}

/// What is known about the intros of a series.
#[derive(Clone, Default, Serialize, Deserialize, PartialEq, Debug)]
#[serde(default)]
pub struct Series {
    /// The newest first. It often changes with the season.
    pub intros: Vec<Intro>,
    /// Episodes, by key, in which no known intro was heard, the newest first.
    pub heard: Vec<(String, Levels)>,
    /// When it was used last.
    pub last: i64,
}

impl Series {
    const INTROS: usize = 3;
    const HEARD: usize = 3;

    pub fn add(&mut self, key: &str, levels: Levels) {
        self.heard.retain(|h| h.0 != key);
        self.heard.insert(0, (key.into(), levels));
        self.heard.truncate(Self::HEARD);
    }

    /// Looks for an intro in the newest episode. This takes a moment. True if there is one.
    pub fn learn(&mut self) -> bool {
        let Some((first, others)) = self.heard.split_first() else { return false };
        let found = others.iter().find_map(|other| {
            let s = shared(&other.1, &first.1)?;
            (SHORT..=LONG).contains(&s.length).then(|| Intro::cut(&first.1, s.b, s.length))
        });
        let Some(intro) = found else { return false };
        self.intros.insert(0, intro);
        self.intros.truncate(Self::INTROS);
        self.heard.clear();
        true
    }
}
