//! Where the time goes, in the build everybody runs (ADR 0077). Four things are measured:
//!
//! - [`Measure`]: a named piece of work, timed by a [`Scope`] from its creation to its drop;
//! - [`Pool`]: a pool of threads: how long tasks wait for a thread, how busy the threads are,
//!   what is given up before it runs;
//! - [`Journey`]: an item followed from stage to stage across threads, so that waiting is told
//!   apart from working, with why it was wanted and how it ended;
//! - [`count`]: a number that changes (a queue's length), drawn as a curve.
//!
//! [`capture`] records them between two moments. A [`Capture`] is written twice: as a file for
//! Perfetto's timeline and SQL ([`Capture::to_perfetto`]), and as a page of text for a terminal or
//! an agent ([`Capture::report`]).
//!
//! Every measure is a `static` of the module that does the work, registered the first time it is
//! used. It is process-wide on purpose: in single player the client and the integrated server
//! share one clock, so their times compare directly.

#![warn(clippy::too_many_arguments)]

use std::sync::{Mutex, MutexGuard, PoisonError};

pub mod capture;
mod clock;
mod histogram;
mod journey;
mod measure;
mod os_threads;
mod perfetto;
mod pool;
mod record;
mod report;

pub use capture::Capture;
pub use clock::now;
pub use histogram::{Histogram, HistogramSnapshot};
pub use journey::{Journey, JourneySnapshot, MAX_KINDS, MAX_STAGES, Trip};
pub use measure::{Measure, Scope, count, is_on, set_on};
pub use os_threads::ThreadTime;
pub use pool::{Pool, PoolSnapshot};

/// What a scope or a journey is about: a position, or any three numbers that name an item.
pub type Item = [i32; 3];

/// Locks `mutex` even after a panic of another holder: measures lose nothing worth stopping for.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
