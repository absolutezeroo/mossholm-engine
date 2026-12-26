//! Named pieces of work: [`Measure`] and the [`Scope`] that times one of them.

use std::collections::BTreeMap;
use std::marker::PhantomData;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::record::{self, Kind, Work};
use crate::{Histogram, Item, lock, now};

/// Whether scopes measure at all.
static ON: AtomicBool = AtomicBool::new(false);
/// Every measure used so far, for the captures.
static MEASURES: Mutex<Vec<&'static Measure>> = Mutex::new(Vec::new());
/// Those made while the program runs ([`Measure::of_system`], [`Measure::of_pass`]), by name.
static MADE: Mutex<BTreeMap<String, &'static Measure>> = Mutex::new(BTreeMap::new());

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
        Self::of(name, None, Kind::Scope)
    }

    /// Work that spans threads (a part of a frame), drawn on a track named `track` with what
    /// shares it: each inside another or after it.
    #[must_use]
    pub const fn on_track(track: &'static str, name: &'static str) -> Self {
        Self::of(name, Some(track), Kind::Scope)
    }

    /// One turn of a loop (a frame, a tick) on the track `track`. A capture's report tells what
    /// the slowest ones were made of.
    #[must_use]
    pub const fn turn_of(track: &'static str, name: &'static str) -> Self {
        Self::of(name, Some(track), Kind::Turn)
    }

    /// The runs of the system `name` of an engine's schedules, timed only while a capture is
    /// recorded: there are hundreds a frame. `name` is the function's own, which the engine knows
    /// only once it runs; never a text of a player nor of a file.
    #[must_use]
    pub fn of_system(name: &str) -> &'static Self {
        Self::made(name, Kind::System)
    }

    /// The pass `name` of the graphics card, whose length is known afterwards
    /// ([`Self::lasted`]). `name` as in [`Self::of_system`].
    #[must_use]
    pub fn of_pass(name: &str) -> &'static Self {
        Self::made(name, Kind::Pass)
    }

    /// The measure made for `name`, one for the whole process: what is made is never given back, so
    /// the same name (a server started again) finds the same measure.
    fn made(name: &str, kind: Kind) -> &'static Self {
        let mut made = lock(&MADE);
        if let Some(measure) = made.get(name) {
            return measure;
        }
        let kept: &'static str = Box::leak(name.to_owned().into_boxed_str());
        let measure: &'static Self = Box::leak(Box::new(Self::of(kept, None, kind)));
        made.insert(name.to_owned(), measure);
        measure
    }

    const fn of(name: &'static str, track: Option<&'static str>, kind: Kind) -> Self {
        Self {
            work: Work { name, track, kind },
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
        matches!(self.work.kind, Kind::Turn)
    }

    pub(crate) fn kind(&self) -> Kind {
        self.work.kind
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
        let timed = is_on() && (self.work.kind != Kind::System || record::since().is_some());
        Scope {
            open: timed.then(|| Open {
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

    /// Records work that took `nanos` at a moment that is not known: drawn as a curve, in ms.
    pub fn lasted(&'static self, nanos: u64) {
        if is_on() {
            self.register();
            self.durations.record(nanos);
            record::count(self.work.name, nanos as f64 / 1e6);
        }
    }

    fn register(&'static self) {
        if !self.known.swap(true, Ordering::Relaxed) {
            lock(&MEASURES).push(self);
        }
    }

    fn add(&'static self, started: u64, ended: u64, item: Option<Item>) {
        self.register();
        let duration = ended.saturating_sub(started);
        self.durations.record(duration);
        record::span(&self.work, started, duration, item);
    }

    /// Every duration measured so far.
    #[must_use]
    pub fn snapshot(&self) -> crate::HistogramSnapshot {
        self.durations.snapshot()
    }

    /// Every measure used so far, in the order they were first used: one keeps its place.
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

    #[test]
    fn a_name_met_again_is_the_same_measure() {
        let first = Measure::of_system("test.measure.system");
        let again = Measure::of_system(&String::from("test.measure.system"));
        assert!(std::ptr::eq(first, again));
        assert_eq!(first.name(), "test.measure.system");
        assert_eq!(first.kind(), Kind::System);
        assert!(!first.is_turn());
    }
}
