//! Thread pools: [`Pool`] follows the tasks given to one, whoever owns the threads.
//!
//! An executor does not tell how long its queue is nor how busy its threads are, so the work itself
//! says it: [`Pool::track`] wraps a task's future, which knows when it was handed over, when a
//! thread first ran it, each turn it ran (a task that waits for an answer leaves its thread) and
//! whether it was dropped before its end. A task cancelled while it waits counts as given up when
//! the executor drops it, which may be later than its cancellation.
//!
//! Always counted, even with the scopes off: a gauge that starts half way is wrong for ever. It
//! costs a lock that is held for a few additions, three times per task.

use std::future::poll_fn;
use std::pin::pin;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::{Histogram, HistogramSnapshot, lock, now};

static POOLS: Mutex<Vec<&'static Pool>> = Mutex::new(Vec::new());

/// The tasks of one pool of threads, a `static` beside the pool.
#[derive(Debug)]
pub struct Pool {
    name: &'static str,
    state: Mutex<State>,
    /// From the hand-over to the first turn on a thread.
    wait: Histogram,
    known: AtomicBool,
}

#[derive(Debug, Clone, Copy, Default)]
struct State {
    threads: usize,
    queued: usize,
    running: usize,
    submitted: u64,
    finished: u64,
    given_up: u64,
    /// Thread time spent in tasks, and task time spent waiting for a thread, up to `at`: kept as
    /// `running` and `queued` times the time gone by, so a task counts while it runs and not only
    /// when it ends (an interval could else read 0 % then 200 %).
    busy: u64,
    waited: u64,
    at: u64,
}

impl State {
    /// Brings the sums to `at`.
    fn advance(&mut self, at: u64) {
        let gone = at.saturating_sub(self.at);
        self.busy += gone * self.running as u64;
        self.waited += gone * self.queued as u64;
        self.at = self.at.max(at);
    }
}

impl Pool {
    #[must_use]
    pub const fn new(name: &'static str) -> Self {
        Self {
            name,
            state: Mutex::new(State {
                threads: 0,
                queued: 0,
                running: 0,
                submitted: 0,
                finished: 0,
                given_up: 0,
                busy: 0,
                waited: 0,
                at: 0,
            }),
            wait: Histogram::new(),
            known: AtomicBool::new(false),
        }
    }

    #[must_use]
    pub fn name(&self) -> &'static str {
        self.name
    }

    /// The pool has `threads` threads: what its busy share is out of.
    pub fn set_threads(&'static self, threads: usize) {
        self.register();
        lock(&self.state).threads = threads;
    }

    fn register(&'static self) {
        if !self.known.swap(true, Ordering::Relaxed) {
            lock(&POOLS).push(self);
        }
    }

    /// `work`, followed from now on: give the answer to the pool at once.
    pub fn track<F: Future>(&'static self, work: F) -> impl Future<Output = F::Output> + use<F> {
        self.register();
        let mut ticket = Ticket::new(self);
        async move {
            let mut work = pin!(work);
            let result = poll_fn(|context| {
                let _turn = ticket.turn();
                work.as_mut().poll(context)
            })
            .await;
            ticket.finish();
            result
        }
    }

    /// Changes the state now. The clock is read under the lock, so the sums never go back.
    fn change(&self, change: impl FnOnce(&mut State)) {
        let mut state = lock(&self.state);
        state.advance(now());
        change(&mut state);
    }

    /// The pool now, its sums since the start of the process.
    #[must_use]
    pub fn snapshot(&self) -> PoolSnapshot {
        PoolSnapshot {
            wait: self.wait.snapshot(),
            ..self.counts()
        }
    }

    /// [`Self::snapshot`] without how long each task waited, which is what costs a copy.
    #[must_use]
    pub fn counts(&self) -> PoolSnapshot {
        let mut state = lock(&self.state);
        state.advance(now());
        let state = *state;
        PoolSnapshot {
            name: self.name,
            threads: state.threads,
            queued: state.queued,
            running: state.running,
            submitted: state.submitted,
            finished: state.finished,
            given_up: state.given_up,
            busy: state.busy,
            waited: state.waited,
            at: state.at,
            wait: HistogramSnapshot::default(),
        }
    }

    /// Every pool used so far.
    #[must_use]
    pub fn all() -> Vec<&'static Self> {
        lock(&POOLS).clone()
    }
}

/// A task's place in the pool's counts, given back when it is dropped, whatever the reason.
struct Ticket {
    pool: &'static Pool,
    submitted: u64,
    started: bool,
    finished: bool,
}

impl Ticket {
    fn new(pool: &'static Pool) -> Self {
        pool.change(|state| {
            state.queued += 1;
            state.submitted += 1;
        });
        Self {
            pool,
            submitted: now(),
            started: false,
            finished: false,
        }
    }

    /// A thread runs the task until the answer is dropped.
    fn turn(&mut self) -> Turn {
        let first = !self.started;
        self.started = true;
        self.pool.change(|state| {
            state.queued -= usize::from(first);
            state.running += 1;
        });
        if first {
            self.pool.wait.record(now().saturating_sub(self.submitted));
        }
        Turn(self.pool)
    }

    fn finish(&mut self) {
        self.finished = true;
    }
}

impl Drop for Ticket {
    fn drop(&mut self) {
        let (started, finished) = (self.started, self.finished);
        self.pool.change(|state| {
            state.queued -= usize::from(!started);
            if finished {
                state.finished += 1;
            } else {
                state.given_up += 1;
            }
        });
    }
}

/// A thread in a task: ends with the turn, by a panic too.
struct Turn(&'static Pool);

impl Drop for Turn {
    fn drop(&mut self) {
        self.0.change(|state| state.running -= 1);
    }
}

/// A [`Pool`] at one moment, or between two ([`Self::since`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PoolSnapshot {
    pub name: &'static str,
    pub threads: usize,
    /// Tasks waiting for a thread, and tasks a thread is running, at that moment.
    pub queued: usize,
    pub running: usize,
    /// Tasks handed over, ended, and dropped before their end.
    pub submitted: u64,
    pub finished: u64,
    pub given_up: u64,
    /// Thread time spent in tasks, and time tasks waited for a thread, summed over them, in ns.
    pub busy: u64,
    pub waited: u64,
    /// The moment, or the length of the interval, in ns.
    pub at: u64,
    /// How long each task waited for its first turn.
    pub wait: HistogramSnapshot,
}

impl PoolSnapshot {
    /// What happened after `earlier`, a snapshot of the same pool; the gauges stay those of now.
    #[must_use]
    pub fn since(&self, earlier: &Self) -> Self {
        Self {
            submitted: self.submitted.saturating_sub(earlier.submitted),
            finished: self.finished.saturating_sub(earlier.finished),
            given_up: self.given_up.saturating_sub(earlier.given_up),
            busy: self.busy.saturating_sub(earlier.busy),
            waited: self.waited.saturating_sub(earlier.waited),
            at: self.at.saturating_sub(earlier.at),
            wait: self.wait.since(&earlier.wait),
            ..self.clone()
        }
    }

    /// The share of its threads' time an interval spent in tasks, from 0 to 1; 0 for a pool whose
    /// threads were never told. Past 1, threads the pool was not told of ran its tasks too.
    #[must_use]
    pub fn busy_share(&self) -> f64 {
        share(self.busy, self.at.saturating_mul(self.threads as u64))
    }

    /// The mean number of tasks waiting over an interval.
    #[must_use]
    pub fn mean_queued(&self) -> f64 {
        share(self.waited, self.at)
    }
}

fn share(part: u64, whole: u64) -> f64 {
    if whole == 0 {
        0.0
    } else {
        part as f64 / whole as f64
    }
}

#[cfg(test)]
mod tests {
    use std::task::{Context, Poll, Waker};
    use std::thread::sleep;
    use std::time::Duration;

    use super::*;

    /// Runs `task` for one turn on this thread.
    fn turn<F: Future>(task: std::pin::Pin<&mut F>) -> Poll<F::Output> {
        task.poll(&mut Context::from_waker(Waker::noop()))
    }

    /// Waits for its second turn.
    fn twice() -> impl Future<Output = u8> {
        let mut turns = 0;
        poll_fn(move |_| {
            sleep(Duration::from_millis(5));
            turns += 1;
            if turns == 2 {
                Poll::Ready(7)
            } else {
                Poll::Pending
            }
        })
    }

    #[test]
    fn a_task_waits_then_runs_turn_by_turn_then_ends() {
        static POOL: Pool = Pool::new("test.pool.turns");
        POOL.set_threads(1);
        let before = POOL.snapshot();
        let mut task = Box::pin(POOL.track(twice()));
        sleep(Duration::from_millis(5));
        let waiting = POOL.snapshot().since(&before);
        assert_eq!(
            (waiting.queued, waiting.running, waiting.submitted),
            (1, 0, 1)
        );
        assert_eq!(waiting.busy, 0);
        assert!(waiting.waited >= 5_000_000, "counted while it still waits");
        assert!(turn(task.as_mut()).is_pending());
        // Between two turns it holds no thread, and it is not in the queue of new tasks.
        let between = POOL.snapshot();
        assert_eq!((between.queued, between.running), (0, 0));
        sleep(Duration::from_millis(20));
        let rest = POOL.snapshot();
        assert_eq!(rest.busy, between.busy, "waiting for an answer is not work");
        assert_eq!(turn(task.as_mut()), Poll::Ready(7));
        drop(task);
        let done = POOL.snapshot().since(&before);
        assert_eq!((done.finished, done.given_up), (1, 0));
        assert_eq!(done.wait.count(), 1);
        assert!(done.busy >= 10_000_000 && done.busy < done.at);
        assert!(done.busy_share() > 0.0 && done.busy_share() < 1.0);
    }

    #[test]
    fn a_running_task_counts_before_it_ends() {
        static POOL: Pool = Pool::new("test.pool.running");
        POOL.set_threads(1);
        let mut task = Box::pin(POOL.track(async {
            sleep(Duration::from_millis(10));
            POOL.snapshot()
        }));
        let Poll::Ready(during) = turn(task.as_mut()) else {
            panic!("it never waits");
        };
        assert_eq!(during.running, 1);
        assert!(during.busy >= 10_000_000);
    }

    #[test]
    fn a_dropped_task_leaves_the_counts_right() {
        static POOL: Pool = Pool::new("test.pool.dropped");
        drop(POOL.track(twice()));
        let mut started = Box::pin(POOL.track(twice()));
        assert!(turn(started.as_mut()).is_pending());
        drop(started);
        let panics = std::panic::catch_unwind(|| {
            let mut task = Box::pin(POOL.track(async { panic!("a bug in a task") }));
            let _: Poll<()> = turn(task.as_mut());
        });
        assert!(panics.is_err());
        let now = POOL.snapshot();
        assert_eq!((now.queued, now.running), (0, 0));
        assert_eq!((now.submitted, now.finished, now.given_up), (3, 0, 3));
        assert!(Pool::all().iter().any(|pool| pool.name() == POOL.name()));
    }
}
