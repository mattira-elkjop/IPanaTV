//! How often a second the screen shows a new picture, matched to the video: a film with 24 pictures a second
//! stutters a little on a screen with 60, and so does a European channel with 50.
use std::cmp::Reverse;

/// How far a rate may be off. The usual pairs, such as 59.94 and 60, are a thousandth apart.
const NEAR: f32 = 0.002;

/// How far this rate of the screen is from showing each picture equally long.
fn off(video: f32, screen: f32) -> f32 {
    let times = (screen / video).round();
    if times < 1.0 { 1.0 } else { (screen / (video * times) - 1.0).abs() }
}

/// Which of the screen's rates to change to for video with so many pictures a second. None if the one it
/// has now is as good, or if none fits: changing it makes the screen black for a moment.
pub fn best(video: f32, now: f32, rates: &[f32]) -> Option<usize> {
    if !(10.0..=130.0).contains(&video) || off(video, now) < NEAR {
        return None;
    }
    // The higher ones suit menus better, and channels that send half pictures.
    let all = rates.iter().enumerate().filter(|(_, r)| off(video, **r) < NEAR);
    all.min_by_key(|(_, r)| (off(video, **r) > 0.0003, Reverse((**r * 100.0) as i32))).map(|(n, _)| n)
}

/// How many pictures a second there are, from the moments of some of them in microseconds. 0 if that is not
/// clear.
pub fn measured(times: &[i64]) -> f32 {
    const USUAL: [f32; 9] = [23.976, 24.0, 25.0, 29.97, 30.0, 50.0, 59.94, 60.0, 119.88];
    let mut times = times.to_vec();
    times.sort_unstable();
    times.dedup();
    if times.len() < 20 {
        return 0.0;
    }
    let mut steps: Vec<i64> = times.windows(2).map(|t| t[1] - t[0]).collect();
    let whole = (times[times.len() - 1] - times[0]) as f64 / steps.len() as f64;
    steps.sort_unstable();
    let middle = steps[steps.len() / 2];
    // With gaps, or two kinds of pictures, it says nothing.
    if steps[0] * 10 < middle * 8 || steps[steps.len() - 1] * 10 > middle * 12 {
        return 0.0;
    }
    let found = (1e6 / whole) as f32;
    USUAL.into_iter().min_by(|a, b| (a - found).abs().total_cmp(&(b - found).abs())).filter(|r| (r / found - 1.0).abs() < 0.01).unwrap_or(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_screen_follows_the_picture() {
        const TV: [f32; 6] = [23.976, 24.0, 50.0, 59.94, 60.0, 25.0];
        let to = |video, now| best(video, now, &TV).map(|n| TV[n]);
        assert_eq!([to(23.976, 60.0), to(24.0, 60.0), to(25.0, 60.0), to(50.0, 60.0), to(29.97, 50.0), to(30.0, 50.0)], [Some(23.976), Some(24.0), Some(50.0), Some(50.0), Some(59.94), Some(60.0)]);
        // What fits already stays, also a thousandth beside.
        assert_eq!([to(25.0, 50.0), to(30.0, 60.0), to(29.97, 60.0), to(60.0, 59.94), to(24.0, 23.976)], [None; 5]);
        // Nothing that fits, and nothing that is known.
        assert_eq!((best(25.0, 60.0, &[59.94, 60.0]), to(0.0, 60.0), to(1000.0, 60.0), to(f32::NAN, 60.0)), (None, None, None, None));
        // A fast screen of a computer.
        assert_eq!(best(24.0, 60.0, &[60.0, 120.0, 144.0]), Some(2));
        assert_eq!(best(25.0, 144.0, &[60.0, 100.0, 144.0]), Some(1));
    }

    #[test]
    fn pictures_are_counted() {
        for rate in [23.976f64, 24.0, 25.0, 29.97, 50.0, 59.94] {
            // In the steps of a transport stream, and not in their order.
            let mut times: Vec<i64> = (0..48).map(|n| ((n as f64 * 90_000.0 / rate).round() * 1000.0 / 90.0) as i64).collect();
            times.swap(4, 6);
            assert_eq!(measured(&times), rate as f32);
        }
        assert_eq!(measured(&(0..10).map(|n| n * 40_000).collect::<Vec<_>>()), 0.0);
        // A gap.
        assert_eq!(measured(&(0..40).map(|n| n * 40_000 + if n > 20 { 200_000 } else { 0 }).collect::<Vec<_>>()), 0.0);
        assert_eq!(measured(&(0..40).map(|n| n * 25_000).collect::<Vec<_>>()), 0.0);
    }
}
