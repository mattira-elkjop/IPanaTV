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

/// Work that asks servers. Where there are no threads, everything else would stand still until they answer.
/// So there `ask_web` gives up at once when an answer is not there yet, and the work is done again from its
/// beginning when it is, with all earlier answers at hand. What it asks must be the same each time, and as
/// long as `unanswered` says so it must change nothing.
#[cfg(not(target_family = "wasm"))]
pub fn asking(mut work: impl FnMut() + Send + 'static) {
    std::thread::spawn(move || work());
}
#[cfg(not(target_family = "wasm"))]
pub fn unanswered() -> bool {
    false
}
/// Leaves a server alone for a moment.
#[cfg(not(target_family = "wasm"))]
pub fn pause(time: std::time::Duration) {
    std::thread::sleep(time);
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
pub fn work_off<J: Clone + Send + 'static>(wanted: Wanted<J>, first: impl FnOnce() + Send + 'static, mut work: impl FnMut(J) -> bool + Send + 'static) {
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
pub fn work_through<J: Clone + Send + 'static>(todo: mpsc::Receiver<J>, mut work: impl FnMut(J) -> bool + Send + 'static) {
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

    /// The questions of one piece of work and their answers, for doing it again.
    #[derive(Default)]
    pub struct Talk {
        had: Vec<(String, Answer)>,
        /// The next one to look at.
        at: usize,
        /// The number of the question that is on its way, and the question.
        waits: Option<(i32, String)>,
        pause: u32,
    }
    pub type Answer = Result<crate::ask::Response, String>;
    const WAITS: &str = "not answered yet";
    thread_local! {
        static TALK: RefCell<Option<Talk>> = Default::default();
        static NUMBER: std::cell::Cell<i32> = Default::default();
        static TALKS: RefCell<std::collections::HashMap<String, Talk>> = Default::default();
    }

    impl Talk {
        /// Does the work, as far as there are answers. Nothing if one is missing.
        fn run<T>(&mut self, work: impl FnOnce() -> T) -> Option<T> {
            if self.waits.as_ref().is_some_and(|w| !crate::ask::is_there(w.0)) {
                return None;
            }
            self.at = 0;
            TALK.set(Some(std::mem::take(self)));
            let done = work();
            *self = TALK.take().unwrap_or_default();
            (!self.stuck()).then_some(done)
        }
        fn stuck(&self) -> bool {
            self.at > self.had.len()
        }
    }

    pub fn unanswered() -> bool {
        TALK.with_borrow(|t| t.as_ref().is_some_and(Talk::stuck))
    }

    pub fn pause(time: std::time::Duration) {
        let talks = TALK.with_borrow_mut(|t| t.as_mut().map(|t| t.pause = time.as_millis() as u32).is_some());
        if !talks {
            std::thread::sleep(time);
        }
    }

    /// The answer to a question of such work. None if this is none, so that it has to be waited for.
    /// `look` has it, or sees to it that it comes: with the number, and after how many milliseconds.
    pub fn answered(question: &str, changes: bool, look: impl FnOnce(i32, u32) -> Option<Answer>) -> Option<Answer> {
        TALK.with_borrow_mut(|talk| {
            let t = talk.as_mut()?;
            if t.stuck() {
                return Some(Err(WAITS.into()));
            }
            // Some may not be asked again, such as for a session that is known now.
            if let Some(n) = t.had[t.at..].iter().position(|(q, _)| q == question) {
                t.at += n + 1;
                return Some(t.had[t.at - 1].1.clone());
            }
            if changes && t.at < t.had.len() {
                return Some(Err("something else has changed meanwhile".into()));
            }
            let number = t.waits.take().filter(|w| w.1 == question).map(|w| w.0).unwrap_or_else(|| {
                NUMBER.set(NUMBER.get() % 1_000_000_000 + 1);
                NUMBER.get()
            });
            match look(number, std::mem::take(&mut t.pause)) {
                Some(answer) => {
                    t.had.push((question.into(), answer.clone()));
                    t.at = t.had.len();
                    Some(answer)
                }
                None => {
                    t.waits = Some((number, question.into()));
                    t.at = t.had.len() + 1;
                    Some(Err(WAITS.into()))
                }
            }
        })
    }

    pub fn asking(mut work: impl FnMut() + 'static) {
        let mut talk = Some(Talk::default());
        WORKERS.with_borrow_mut(|w| {
            w.push(Box::new(move || {
                let done = talk.as_mut()?.run(&mut work).is_some();
                if done {
                    talk = None;
                }
                Some(done)
            }))
        });
    }

    /// The same for something that the app itself asks. It asks the same again later if there is nothing yet.
    pub fn attempt<T>(name: &str, work: impl FnOnce() -> T) -> Option<T> {
        let mut talk = TALKS.with_borrow_mut(|t| t.remove(name)).unwrap_or_default();
        let done = talk.run(work);
        if done.is_none() {
            TALKS.with_borrow_mut(|t| t.insert(name.into(), talk));
        }
        done
    }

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

    pub fn work_off<J: Clone + 'static>(wanted: Wanted<J>, first: impl FnOnce() + 'static, mut work: impl FnMut(J) -> bool + 'static) {
        aside(first);
        let mut open: Option<(J, Talk)> = None;
        let next = move || {
            if open.is_none() {
                open = wanted.0.lock().unwrap().pop().map(|j| (j, Talk::default()));
            }
            match &mut open {
                Some((j, talk)) => {
                    let Some(goes_on) = talk.run(|| work(j.clone())) else { return Some(false) };
                    open = None;
                    goes_on.then_some(true)
                }
                // Only this worker still knows of it.
                None if Arc::strong_count(&wanted) == 1 => None,
                None => Some(false),
            }
        };
        WORKERS.with_borrow_mut(|w| w.push(Box::new(next)));
    }

    pub fn work_through<J: Clone + 'static>(todo: mpsc::Receiver<J>, mut work: impl FnMut(J) -> bool + 'static) {
        let mut open: Option<(J, Talk)> = None;
        let next = move || {
            if open.is_none() {
                match todo.try_recv() {
                    Ok(j) => open = Some((j, Talk::default())),
                    Err(mpsc::TryRecvError::Empty) => return Some(false),
                    Err(mpsc::TryRecvError::Disconnected) => return None,
                }
            }
            let (j, talk) = open.as_mut()?;
            let Some(goes_on) = talk.run(|| work(j.clone())) else { return Some(false) };
            open = None;
            goes_on.then_some(true)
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
pub use line::{answered, aside, asking, attempt, go_on, later, pause, unanswered, work_off, work_through};
