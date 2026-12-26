//! What each thread writes while a capture runs: its scopes and its counts, in a buffer of its own
//! behind a lock that only the end of the capture ever contends for, so threads do not wait for
//! each other. Past its limit a buffer overwrites its oldest events: what is kept is the end, and
//! it counts what it lost. A scope is kept when it both began and ended inside the capture, so
//! nothing is drawn half.

use std::cell::OnceCell;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use crate::{Item, lock, now};

/// When the capture being recorded began; [`NONE`] when there is none.
static SINCE: AtomicU64 = AtomicU64::new(NONE);
const NONE: u64 = u64::MAX;
/// A system shorter than this, in ns, is only counted: hundreds of them run each frame, and would push
/// what matters out of the buffers.
const SHORT_SYSTEM: u64 = 50_000;
/// Events kept per buffer.
static LIMIT: AtomicUsize = AtomicUsize::new(0);
/// Every thread's buffer.
static THREADS: Mutex<Vec<Arc<Mutex<Buffer>>>> = Mutex::new(Vec::new());

thread_local! {
    /// This thread's buffer, also in [`THREADS`]: the capture still has it once the thread ended.
    static BUFFER: OnceCell<Arc<Mutex<Buffer>>> = const { OnceCell::new() };
}

#[derive(Debug)]
struct Buffer {
    thread: String,
    events: Ring<Event>,
}

/// What a piece of work is called and where it is drawn.
#[derive(Debug)]
pub(crate) struct Work {
    pub name: &'static str,
    /// Its own track on the timeline, for work that spans threads.
    pub track: Option<&'static str>,
    pub kind: Kind,
}

/// What a piece of work is, which says where a report puts it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    /// A scope placed by hand.
    Scope,
    /// One turn of a loop.
    Turn,
    /// A system of the engine's schedules.
    System,
    /// A pass of the graphics card.
    Pass,
}

/// Something that happened on a thread.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Event {
    Span {
        work: &'static Work,
        started: u64,
        duration: u64,
        item: Option<Item>,
    },
    Count {
        name: &'static str,
        at: u64,
        value: f64,
    },
}

/// What one thread wrote during a capture.
#[derive(Debug)]
pub(crate) struct ThreadEvents {
    pub name: String,
    pub events: Vec<Event>,
    pub lost: u64,
}

/// The last events of one capture.
#[derive(Debug)]
pub(crate) struct Ring<T> {
    /// The capture they are of ([`SINCE`]).
    since: u64,
    kept: VecDeque<T>,
    lost: u64,
}

impl<T> Ring<T> {
    pub(crate) const fn new() -> Self {
        Self {
            since: NONE,
            kept: VecDeque::new(),
            lost: 0,
        }
    }

    pub(crate) fn push(&mut self, since: u64, value: T) {
        if self.since != since {
            *self = Self {
                since,
                ..Self::new()
            };
        }
        if self.kept.len() >= LIMIT.load(Ordering::Relaxed).max(1) {
            self.kept.pop_front();
            self.lost += 1;
        }
        self.kept.push_back(value);
    }

    /// The events of the capture `since`, taken out.
    pub(crate) fn take(&mut self, since: u64) -> (Vec<T>, u64) {
        let ring = std::mem::replace(self, Self::new());
        if ring.since == since {
            (ring.kept.into(), ring.lost)
        } else {
            (Vec::new(), 0)
        }
    }
}

/// Begins a capture at `since`, of at most `limit` events per buffer.
pub(crate) fn begin(since: u64, limit: usize) {
    // The buffers of threads that ended: nobody else holds them.
    lock(&THREADS).retain(|buffer| Arc::strong_count(buffer) > 1);
    LIMIT.store(limit, Ordering::Relaxed);
    SINCE.store(since, Ordering::Release);
}

/// Ends the capture: nothing more is written.
pub(crate) fn end() {
    SINCE.store(NONE, Ordering::Release);
}

/// When the capture being recorded began.
pub(crate) fn since() -> Option<u64> {
    let since = SINCE.load(Ordering::Acquire);
    (since != NONE).then_some(since)
}

/// What each thread wrote during the capture `since`, taken out of its buffer without a copy.
pub(crate) fn take(since: u64) -> Vec<ThreadEvents> {
    let mut threads: Vec<ThreadEvents> = lock(&THREADS)
        .iter()
        .map(|buffer| {
            let mut buffer = lock(buffer);
            let (events, lost) = buffer.events.take(since);
            ThreadEvents {
                name: buffer.thread.clone(),
                events,
                lost,
            }
        })
        .filter(|thread| !thread.events.is_empty())
        .collect();
    threads.sort_by(|a, b| a.name.cmp(&b.name));
    threads
}

pub(crate) fn span(work: &'static Work, started: u64, duration: u64, item: Option<Item>) {
    // One begun before the capture is left out.
    if let Some(since) = since()
        && started >= since
        && (work.kind != Kind::System || duration >= SHORT_SYSTEM)
    {
        let event = Event::Span {
            work,
            started,
            duration,
            item,
        };
        push(since, event);
    }
}

pub(crate) fn count(name: &'static str, value: f64) {
    if let Some(since) = since() {
        let at = now();
        push(since, Event::Count { name, at, value });
    }
}

fn push(since: u64, event: Event) {
    // An error: the thread is ending and its buffer is gone. Nothing is measured there.
    let _ = BUFFER.try_with(|buffer| {
        let buffer = buffer.get_or_init(|| {
            let thread = std::thread::current();
            let buffer = Arc::new(Mutex::new(Buffer {
                thread: thread.name().unwrap_or("unnamed").to_owned(),
                events: Ring::new(),
            }));
            lock(&THREADS).push(Arc::clone(&buffer));
            buffer
        });
        lock(buffer).events.push(since, event);
    });
}
