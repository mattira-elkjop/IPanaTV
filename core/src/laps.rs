//! How long each step of opening the playlist takes. About tells it on the devices where that is slow, because
//! only the device itself knows.
use std::cell::RefCell;
use std::time::Instant;

thread_local!(static LAPS: RefCell<(Option<Instant>, Vec<(&'static str, u32)>)> = const { RefCell::new((None, vec![])) });

pub fn begin() {
    LAPS.with_borrow_mut(|l| *l = (Some(Instant::now()), vec![]));
}

/// What was done since the one before is called so. Nothing unless `begin` was called.
pub fn lap(name: &'static str) {
    LAPS.with_borrow_mut(|(from, all)| {
        if let Some(t) = from {
            all.push((name, t.elapsed().as_millis() as u32));
            *t = Instant::now();
        }
    });
}

/// Ends it: the steps, those that took the longest first, in milliseconds.
pub fn end() -> Vec<(&'static str, u32)> {
    let (_, mut all) = LAPS.take();
    all.sort_by_key(|l| std::cmp::Reverse(l.1));
    all
}
