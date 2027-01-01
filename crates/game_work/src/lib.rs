//! How much work runs at once behind the frame ([`Places`], ADR 0089).
//!
//! The land a player flies into is made, lit, meshed and drawn afar by pools of threads that know
//! nothing of one another. Each is sized from the machine's cores, but together they are as many as
//! its hardware threads, and they are busy at the same moment: the frame, which needs a few of these
//! threads itself, is then late. A machine with few cores is hit first, since every pool has at
//! least one thread.
//!
//! So the pools share a number of places, and a task runs only while it has one:
//!
//! - [`Places::run`] wraps a task. Without a free place it is not run: its thread goes back to its
//!   pool, and the task is woken once it is given one. No thread ever waits for a place. The place is
//!   given back each time the task stops, whether it ended or waits for an answer.
//! - Work that everything else waits for takes a place without asking ([`Places::take`]): the others
//!   then have one fewer.
//! - **Who goes first** when a place is freed: the [`Kind`] that had the least time so far, each
//!   kind's time counted for less the larger its share. A kind in demand thus gets its share, and none
//!   is ever left out, not even with a single place. In one kind, tasks go in the order they asked.
//! - A kind is never given more places than it has threads: a place nobody can run in is lost.
//!
//! In Rust terms: a task is a `Future`, which an executor calls (`poll`) with a `Waker`. Answering
//! `Pending` gives the thread back; calling the waker asks for another call.

#![warn(clippy::too_many_arguments)]

use std::collections::BTreeMap;
use std::future::poll_fn;
use std::pin::pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Poll, Waker};
use std::time::{Duration, Instant};

/// A kind of work behind the frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    /// Meshes of the chunks around the player.
    Meshes,
    /// Chunks generated or read back.
    Chunks,
    /// Meshes of the far view.
    FarMeshes,
    /// Tiles of the far view, built from the land.
    FarTiles,
    /// The ways creatures look for round what stands before them.
    Ways,
}

impl Kind {
    const ALL: [Self; 5] = [
        Self::Meshes,
        Self::Chunks,
        Self::FarMeshes,
        Self::FarTiles,
        Self::Ways,
    ];

    /// What a nanosecond of this kind's work counts for: the less, the larger its share. The
    /// chunks around the player get four times (meshes) and three times (the chunks themselves) what
    /// each part of the far view gets. A creature stands while its way is looked for: as the chunks.
    fn price(self) -> u64 {
        match self {
            Self::Meshes => 3,
            Self::Chunks | Self::Ways => 4,
            Self::FarMeshes | Self::FarTiles => 12,
        }
    }
}

/// How late a kind may be on the others, in priced nanoseconds: one that asked for little during a
/// calm moment may not take every place for long after it.
const MOST_LATE: u64 = 12 * 50_000_000;
/// The length of a turn before any was seen.
const FIRST_GUESS: Duration = Duration::from_millis(1);

/// The places shared by the work behind the frame.
#[derive(Debug)]
pub struct Places {
    most: usize,
    state: Mutex<State>,
}

#[derive(Debug, Default)]
struct State {
    taken: usize,
    /// The number of the next task that waits.
    next: u64,
    /// Tasks given a place and not run since, with what their turn was counted for.
    given: BTreeMap<u64, u64>,
    /// In the order of [`Kind::ALL`].
    lines: [Line; Kind::ALL.len()],
    /// The priced time of the last kind that got a place: where one that had stopped starts again.
    reached: u64,
}

/// The tasks of one kind.
#[derive(Debug)]
struct Line {
    /// Those without a place, in the order they asked.
    waiting: BTreeMap<u64, Waker>,
    /// Those with one.
    running: usize,
    /// Threads that run this kind.
    threads: usize,
    /// Priced time had so far, each turn counted as a usual one until it ends.
    had: u64,
    usual: Duration,
}

impl Default for Line {
    fn default() -> Self {
        Self {
            waiting: BTreeMap::new(),
            running: 0,
            threads: 1,
            had: 0,
            usual: FIRST_GUESS,
        }
    }
}

fn nanos(time: Duration) -> u64 {
    u64::try_from(time.as_nanos()).unwrap_or(u64::MAX)
}

impl State {
    fn line(&mut self, kind: Kind) -> &mut Line {
        // The variants are numbered from 0, as many as there are lines.
        &mut self.lines[kind as usize]
    }

    /// A task of `kind` asks for a place. A kind that had stopped starts again where the others
    /// are: the time it did not ask for is not owed to it.
    fn asks(&mut self, kind: Kind) {
        let reached = self.reached;
        let line = self.line(kind);
        if line.running == 0 && line.waiting.is_empty() {
            line.had = line.had.max(reached);
        }
    }

    /// The task numbered `task` waits for a place, `waker` called once it has one. The waker it
    /// replaces is returned, to be dropped once the lock is released.
    #[must_use]
    fn wait(&mut self, kind: Kind, task: u64, waker: Waker) -> Option<Waker> {
        self.asks(kind);
        self.line(kind).waiting.insert(task, waker)
    }

    /// Counts a turn of `kind` that begins, and says what it is counted for.
    fn begin(&mut self, kind: Kind) -> u64 {
        let reached = self.reached;
        let line = self.line(kind);
        line.had = line.had.max(reached.saturating_sub(MOST_LATE));
        let from = line.had;
        let counted = nanos(line.usual).saturating_mul(kind.price());
        line.had = from.saturating_add(counted);
        line.running += 1;
        self.reached = reached.max(from);
        self.taken += 1;
        counted
    }

    /// A turn of `kind` counted for `counted` is over; it lasted `lasted`, `None` if it never ran.
    fn end(&mut self, kind: Kind, counted: u64, lasted: Option<Duration>) {
        let line = self.line(kind);
        let cost = lasted.map_or(0, |time| nanos(time).saturating_mul(kind.price()));
        line.had = line.had.saturating_sub(counted).saturating_add(cost);
        if let Some(lasted) = lasted {
            line.usual = (line.usual * 7 + lasted) / 8;
        }
        line.running -= 1;
        self.taken -= 1;
    }

    /// Gives the free places to those who wait: the wakers to call once the lock is released.
    #[must_use]
    fn give(&mut self, most: usize) -> Vec<Waker> {
        let mut woken = Vec::new();
        while self.taken < most {
            let next = Kind::ALL
                .into_iter()
                .zip(&self.lines)
                .filter(|(_, line)| !line.waiting.is_empty() && line.running < line.threads)
                .min_by_key(|(_, line)| line.had)
                .map(|(kind, _)| kind);
            let Some(kind) = next else { break };
            let Some((task, waker)) = self.line(kind).waiting.pop_first() else {
                break;
            };
            let counted = self.begin(kind);
            self.given.insert(task, counted);
            woken.push(waker);
        }
        woken
    }
}

impl Places {
    /// `most` places, at least one.
    #[must_use]
    pub fn new(most: usize) -> Self {
        Self {
            most: most.max(1),
            state: Mutex::default(),
        }
    }

    /// The places of a machine with `threads` hardware threads when the settings leave the choice:
    /// half of them. Measured with the work behind the frame held to a part of the cores (flights
    /// of 2026-12-26, on 2, 4 and 8 cores): with half, the frames over 16.7 ms went from 3.3 to
    /// 0.03 % on 2 cores and from 1.6 to 0.4 % on 8; with a quarter, the land came too late.
    #[must_use]
    pub fn automatic(threads: usize) -> usize {
        (threads / 2).max(1)
    }

    /// How many there are.
    #[must_use]
    pub fn most(&self) -> usize {
        self.most
    }

    /// How many nobody has now.
    #[must_use]
    pub fn free(&self) -> usize {
        self.most.saturating_sub(self.lock().taken)
    }

    /// `work`, run only while it has a place, on a pool of `threads` threads.
    pub fn run<F: Future>(
        self: &Arc<Self>,
        kind: Kind,
        threads: usize,
        work: F,
    ) -> impl Future<Output = F::Output> + use<F> {
        let mut turns = Turns {
            places: Arc::clone(self),
            kind,
            threads: threads.max(1),
            waits: None,
        };
        async move {
            let mut work = pin!(work);
            poll_fn(|context| match turns.next(context.waker()) {
                Some(_place) => work.as_mut().poll(context),
                None => Poll::Pending,
            })
            .await
        }
    }

    /// A place at once, even if none is free: for the work the others wait for. It is given back
    /// when dropped.
    #[must_use]
    pub fn take(&self) -> Place<'_> {
        self.lock().taken += 1;
        Place {
            places: self,
            turn: None,
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        // Nothing here panics half way through a change: what a dead thread left is whole.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Changes the state, then wakes whoever got a place by it, outside the lock.
    fn change(&self, change: impl FnOnce(&mut State)) {
        let woken = {
            let mut state = self.lock();
            change(&mut state);
            state.give(self.most)
        };
        for waker in woken {
            waker.wake();
        }
    }
}

/// A place taken, given back when dropped.
#[derive(Debug)]
pub struct Place<'a> {
    places: &'a Places,
    turn: Option<Turn>,
}

#[derive(Debug)]
struct Turn {
    kind: Kind,
    counted: u64,
    began: Instant,
}

impl Drop for Place<'_> {
    fn drop(&mut self) {
        let turn = self.turn.take();
        self.places.change(|state| match turn {
            Some(turn) => state.end(turn.kind, turn.counted, Some(turn.began.elapsed())),
            None => state.taken -= 1,
        });
    }
}

/// The turns of one task.
struct Turns {
    places: Arc<Places>,
    kind: Kind,
    threads: usize,
    /// Its number while it waits for a place, or has one it has not run in yet.
    waits: Option<u64>,
}

impl Turns {
    /// A place to run in now, or `None`: `waker` is then called once there is one.
    fn next(&mut self, waker: &Waker) -> Option<Place<'_>> {
        let kind = self.kind;
        // Made before the lock and freed after it, as is the one it replaces.
        let waker = waker.clone();
        let mut replaced = None;
        let counted = {
            let mut state = self.places.lock();
            state.line(kind).threads = self.threads;
            let given = self.waits.and_then(|task| state.given.remove(&task));
            if given.is_some() {
                self.waits = None;
                given
            } else if self.waits.is_none() && state.taken < self.places.most {
                state.asks(kind);
                Some(state.begin(kind))
            } else {
                let task = self.waits.unwrap_or_else(|| {
                    state.next += 1;
                    state.next
                });
                self.waits = Some(task);
                replaced = state.wait(kind, task, waker);
                None
            }
        };
        drop(replaced);
        counted.map(|counted| Place {
            places: &self.places,
            turn: Some(Turn {
                kind,
                counted,
                began: Instant::now(),
            }),
        })
    }
}

impl Drop for Turns {
    /// A task given up while it waited leaves the line, or gives back the place it never ran in.
    fn drop(&mut self) {
        let Some(task) = self.waits else { return };
        let kind = self.kind;
        let mut left = None;
        self.places.change(|state| {
            if let Some(counted) = state.given.remove(&task) {
                state.end(kind, counted, None);
            } else {
                left = state.line(kind).waiting.remove(&task);
            }
        });
        drop(left);
    }
}

#[cfg(test)]
mod tests;
