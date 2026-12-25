//! Named pieces of work: [`Measure`] and the [`Scope`] that times one of them.

use std::marker::PhantomData;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::record::{self, Work};
use crate::{Histogram, Item, lock, now};

/// Whether scopes measure at all.
static ON: AtomicBool = AtomicBool::new(false);
/// Every measure used so far, for the captures.
static MEASURES: Mutex<Vec<&'static Measure>> = Mutex::new(Vec::new());

/// Turns the scopes on or off, at any moment. Off, a scope costs one atomic load.
pub fn set_on(on: bool) {
    ON.store(on, Ordering::Relaxed);
}

/// Whether the scopes measure.
#[must_use]
pub fn is_on() -> bool {
    ON.load(Ordering::Relaxed)
}

/// A number that changes, at this moment: a queue's length. Only written in a capture.
pub fn count(name: &'static str, value: f64) {
    if is_on() {
        record::count(name, value);
    }
}

/// A named piece of work, a `static` of the module that does it:
///
/// ```
/// use game_profiler::Measure;
/// static SORT: Measure = Measure::new("list.sort");
/// fn sort(list: &mut [u32]) {
///     let _scope = SORT.scope();
///     list.sort_unstable();
/// }
/// # game_profiler::set_on(true);
/// # sort(&mut [2, 1]);
/// # assert_eq!(SORT.snapshot().count(), 1);
/// ```
#[derive(Debug)]
pub struct Measure {
    work: Work,
    durations: Histogram,
    known: AtomicBool,
}

impl Measure {
    /// Work named `name`, by convention `area.what`.
    #[must_use]
    pub const fn new(name: &'static str) -> Self {
        Self::of(name, None, false)
    }

    /// Work that spans threads (a part of a frame), drawn on a track named `track` with what
    /// shares it: each inside another or after it.
    #[must_use]
    pub const fn on_track(track: &'static str, name: &'static str) -> Self {
        Self::of(name, Some(track), false)
    }

    /// One turn of a loop (a frame, a tick) on the track `track`. A capture's report tells what
    /// the slowest ones were made of.
    #[must_use]
    pub const fn turn_of(track: &'static str, name: &'static str) -> Self {
        Self::of(name, Some(track), true)
    }

    const fn of(name: &'static str, track: Option<&'static str>, is_turn: bool) -> Self {
        Self {
            work: Work {
                name,
                track,
                is_turn,
            },
            durations: Histogram::new(),
            known: AtomicBool::new(false),
        }
    }

    pub(crate) fn work(&'static self) -> &'static Work {
        &self.work
    }

    #[must_use]
    pub fn name(&self) -> &'static str {
        self.work.name
    }

    #[must_use]
    pub fn track(&self) -> Option<&'static str> {
        self.work.track
    }

    /// Whether it is one turn of a loop.
    #[must_use]
    pub fn is_turn(&self) -> bool {
        self.work.is_turn
    }

    /// Times from here to the drop of the answer: `let _scope = ...` (never `let _ = ...`, which
    /// drops it at once).
    #[must_use = "the scope ends when this is dropped"]
    pub fn scope(&'static self) -> Scope {
        self.open(None)
    }

    /// [`Self::scope`] about `item`.
    #[must_use = "the scope ends when this is dropped"]
    pub fn scope_of(&'static self, item: Item) -> Scope {
        self.open(Some(item))
    }

    fn open(&'static self, item: Option<Item>) -> Scope {
        Scope {
            open: is_on().then(|| Open {
                measure: self,
                item,
                started: now(),
            }),
            one_thread: PhantomData,
        }
    }

    /// Records work done from `started` to `ended` ([`now`]), for what no scope can hold: a frame
    /// begins in one system and ends in another.
    pub fn record(&'static self, started: u64, ended: u64) {
        if is_on() {
            self.add(started, ended, None);
        }
    }

    fn add(&'static self, started: u64, ended: u64, item: Option<Item>) {
        if !self.known.swap(true, Ordering::Relaxed) {
            lock(&MEASURES).push(self);
        }
        let duration = ended.saturating_sub(started);
        self.durations.record(duration);
        record::span(&self.work, started, duration, item);
    }

    /// Every duration measured so far.
    #[must_use]
    pub fn snapshot(&self) -> crate::HistogramSnapshot {
        self.durations.snapshot()
    }

    /// Every measure used so far.
    pub(crate) fn all() -> Vec<&'static Self> {
        lock(&MEASURES).clone()
    }
}

/// Work being timed, until dropped. It stays on its thread (the raw pointer of `PhantomData` makes
/// it not `Send`), so the compiler refuses one held across an `await` of a task: its thread would
/// be charged for the wait.
#[derive(Debug)]
pub struct Scope {
    open: Option<Open>,
    one_thread: PhantomData<*const ()>,
}

#[derive(Debug)]
struct Open {
    measure: &'static Measure,
    item: Option<Item>,
    started: u64,
}

impl Drop for Scope {
    fn drop(&mut self) {
        if let Some(open) = self.open.take() {
            open.measure.add(open.started, now(), open.item);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scope_counts_only_while_the_profiler_is_on() {
        static WORK: Measure = Measure::new("test.measure.work");
        set_on(false);
        drop(WORK.scope());
        WORK.record(1, 5);
        assert_eq!(WORK.snapshot().count(), 0);
        set_on(true);
        drop(WORK.scope());
        drop(WORK.scope_of([1, 2, 3]));
        WORK.record(1_000, 3_000);
        assert_eq!(WORK.snapshot().count(), 3);
        let known = |of: &&Measure| of.name() == WORK.name();
        assert_eq!(Measure::all().into_iter().filter(|m| known(m)).count(), 1);
    }
}
