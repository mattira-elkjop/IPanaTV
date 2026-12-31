//! Work beside the lists. Windows and Android have threads for it. A TV that runs the core as WebAssembly
//! has none, so there it waits in a line, and `go_on` does one piece whenever the app has a moment.
use std::sync::{Arc, Condvar, Mutex, mpsc};

/// What is wanted, the last one first: that is what the user looks at now.
pub type Wanted<J> = Arc<(Mutex<Vec<J>>, Condvar)>;

/// One piece of work.
#[cfg(not(target_family = "wasm"))]
pub fn aside(work: impl FnOnce() + Send + 'static) {
    std::thread::spawn(work);
}

/// Work that several do at the same time, and that ends when nothing is left. Waits for it.
pub fn together(many: usize, work: impl Fn() + Sync) {
    if cfg!(target_family = "wasm") {
        return work();
    }
    std::thread::scope(|s| (0..many).for_each(|_| drop(s.spawn(&work))));
}

/// Does what is wanted, one after another, until `work` says that nobody waits for it any more.
#[cfg(not(target_family = "wasm"))]
pub fn work_off<J: Send + 'static>(wanted: Wanted<J>, first: impl FnOnce() + Send + 'static, mut work: impl FnMut(J) -> bool + Send + 'static) {
    std::thread::spawn(move || {
        first();
        loop {
            let job = {
                let mut todo = wanted.0.lock().unwrap();
                loop {
                    match todo.pop() {
                        Some(j) => break j,
                        None => todo = wanted.1.wait(todo).unwrap(),
                    }
                }
            };
            if !work(job) {
                return;
            }
        }
    });
}

/// The same for what comes in its order.
#[cfg(not(target_family = "wasm"))]
pub fn work_through<J: Send + 'static>(todo: mpsc::Receiver<J>, mut work: impl FnMut(J) -> bool + Send + 'static) {
    std::thread::spawn(move || {
        while let Ok(job) = todo.recv() {
            if !work(job) {
                return;
            }
        }
    });
}

#[cfg(target_family = "wasm")]
mod line {
    use super::*;
    use std::{cell::RefCell, collections::VecDeque};

    /// Whether it had something to do, or None when it is not needed any more.
    type Worker = Box<dyn FnMut() -> Option<bool>>;
    thread_local! {
        static LINE: RefCell<VecDeque<Box<dyn FnOnce()>>> = Default::default();
        /// What asks again and again, and must not keep the others from their turn.
        static LATER: RefCell<VecDeque<Box<dyn FnOnce()>>> = Default::default();
        static WORKERS: RefCell<Vec<Worker>> = Default::default();
    }

    pub fn aside(work: impl FnOnce() + 'static) {
        LINE.with_borrow_mut(|l| l.push_back(Box::new(work)));
    }

    /// Comes when nothing else waits, and does not count as work.
    pub fn later(work: impl FnOnce() + 'static) {
        LATER.with_borrow_mut(|l| l.push_back(Box::new(work)));
    }

    pub fn work_off<J: 'static>(wanted: Wanted<J>, first: impl FnOnce() + 'static, mut work: impl FnMut(J) -> bool + 'static) {
        aside(first);
        let next = move || {
            let job = wanted.0.lock().unwrap().pop();
            match job {
                Some(j) => work(j).then_some(true),
                // Only this worker still knows of it.
                None if Arc::strong_count(&wanted) == 1 => None,
                None => Some(false),
            }
        };
        WORKERS.with_borrow_mut(|w| w.push(Box::new(next)));
    }

    pub fn work_through<J: 'static>(todo: mpsc::Receiver<J>, mut work: impl FnMut(J) -> bool + 'static) {
        let next = move || match todo.try_recv() {
            Ok(j) => work(j).then_some(true),
            Err(mpsc::TryRecvError::Empty) => Some(false),
            Err(mpsc::TryRecvError::Disconnected) => None,
        };
        WORKERS.with_borrow_mut(|w| w.push(Box::new(next)));
    }

    /// Does one piece of what waits. False if there was nothing.
    pub fn go_on() -> bool {
        if let Some(work) = LINE.with_borrow_mut(VecDeque::pop_front) {
            work();
            return true;
        }
        // They are taken out, because the work may add others.
        let mut all = WORKERS.take();
        let mut did = false;
        let mut n = 0;
        while n < all.len() && !did {
            match all[n]() {
                Some(d) => (did, n) = (d, n + 1),
                None => drop(all.remove(n)),
            }
        }
        // Whoever has worked goes to the end, so that each gets its turn.
        if did {
            let one = all.remove(n - 1);
            all.push(one);
        }
        WORKERS.with_borrow_mut(|w| {
            all.append(w);
            *w = all;
        });
        if !did && let Some(work) = LATER.with_borrow_mut(VecDeque::pop_front) {
            work();
        }
        did
    }
}

#[cfg(target_family = "wasm")]
pub use line::{aside, go_on, later, work_off, work_through};
