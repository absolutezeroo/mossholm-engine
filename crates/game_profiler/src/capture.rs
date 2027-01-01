//! Recording between two moments: [`start`], then [`stop`] gives the [`Capture`], what each thread
//! wrote in between (`record`) and what was counted.

use std::sync::Mutex;

use crate::os_threads::{self, ThreadTime, Threads};
use crate::record::{self, ThreadEvents};
use crate::{
    HistogramSnapshot, Journey, JourneySnapshot, Measure, Pool, PoolSnapshot, Trip, lock, now,
};

/// What was known when the capture began.
static BEFORE: Mutex<Option<Before>> = Mutex::new(None);
struct Before {
    since: u64,
    /// In the order of [`Measure::all`], which only grows.
    measures: Vec<HistogramSnapshot>,
    pools: Vec<PoolSnapshot>,
    journeys: Vec<JourneySnapshot>,
    threads: Threads,
}

/// Why a capture did not start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AlreadyRecording;

impl std::fmt::Display for AlreadyRecording {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("a capture is already being recorded")
    }
}

impl std::error::Error for AlreadyRecording {}

/// Starts recording: at most `limit` events per thread and `limit` items per journey, the last ones. The
/// scopes are recorded while the profiler is on ([`crate::set_on`]).
pub fn start(limit: usize) -> Result<(), AlreadyRecording> {
    let mut before = lock(&BEFORE);
    if before.is_some() {
        return Err(AlreadyRecording);
    }
    let since = now();
    *before = Some(Before {
        since,
        measures: Measure::all().into_iter().map(Measure::snapshot).collect(),
        pools: Pool::all().into_iter().map(Pool::snapshot).collect(),
        journeys: Journey::all().into_iter().map(Journey::snapshot).collect(),
        threads: os_threads::read(),
    });
    record::begin(since, limit);
    Ok(())
}

/// How long the capture being recorded has lasted, in ns; `None` when there is none.
#[must_use]
pub fn running_for() -> Option<u64> {
    record::since().map(|since| now().saturating_sub(since))
}

/// Ends the recording and gives what it holds; `None` when there was none. It takes memory out of
/// the buffers without copying it: writing the capture is what takes time, so do it on another
/// thread.
#[must_use]
pub fn stop() -> Option<Capture> {
    let before = lock(&BEFORE).take()?;
    record::end();
    let ended = now();
    let since = before.since;
    let threads = record::take(since);
    let (mut trips, mut trips_lost) = (Vec::new(), 0);
    for journey in Journey::all() {
        let (kept, lost) = journey.take_trips(since);
        trips.extend(kept.into_iter().map(|trip| (journey, trip)));
        trips_lost += lost;
    }
    Some(Capture {
        started: since,
        ended,
        threads,
        trips,
        trips_lost,
        measures: Measure::all()
            .into_iter()
            .enumerate()
            .map(|(place, measure)| {
                let now = measure.snapshot();
                let old = before.measures.get(place);
                (measure, old.map_or(now.clone(), |old| now.since(old)))
            })
            .filter(|(_, times)| times.count() > 0)
            .collect(),
        pools: Pool::all()
            .into_iter()
            .map(|pool| {
                let now = pool.snapshot();
                match before.pools.iter().find(|old| old.name == now.name) {
                    Some(old) => now.since(old),
                    // Its first task came during the capture.
                    None => PoolSnapshot {
                        at: ended.saturating_sub(since),
                        ..now
                    },
                }
            })
            .collect(),
        journeys: Journey::all()
            .into_iter()
            .map(|journey| {
                let now = journey.snapshot();
                let old = before
                    .journeys
                    .iter()
                    .find(|old| std::ptr::eq(old.journey, journey));
                old.map_or(now.clone(), |old| now.since(old))
            })
            .filter(|journey| journey.count() > 0)
            .collect(),
        cpu: os_threads::between(&before.threads, &os_threads::read()),
    })
}

/// What was recorded between [`start`] and [`stop`].
#[derive(Debug)]
pub struct Capture {
    pub(crate) started: u64,
    pub(crate) ended: u64,
    pub(crate) threads: Vec<ThreadEvents>,
    pub(crate) trips: Vec<(&'static Journey, Trip)>,
    pub(crate) trips_lost: u64,
    /// Each measure used, with its durations; whole even where a buffer overwrote events.
    pub(crate) measures: Vec<(&'static Measure, HistogramSnapshot)>,
    pub(crate) pools: Vec<PoolSnapshot>,
    pub(crate) journeys: Vec<JourneySnapshot>,
    pub(crate) cpu: Vec<ThreadTime>,
}

impl Capture {
    /// Its length, in nanoseconds.
    #[must_use]
    pub fn nanos(&self) -> u64 {
        self.ended.saturating_sub(self.started)
    }

    /// Its length, in seconds.
    #[must_use]
    pub fn seconds(&self) -> f64 {
        self.nanos() as f64 / 1e9
    }

    /// The pool `name` over the capture.
    #[must_use]
    pub fn pool(&self, name: &str) -> Option<&PoolSnapshot> {
        self.pools.iter().find(|pool| pool.name == name)
    }

    /// The journey `name` over the capture.
    #[must_use]
    pub fn journey(&self, name: &str) -> Option<&JourneySnapshot> {
        self.journeys
            .iter()
            .find(|journey| journey.journey.name() == name)
    }

    /// The durations of the measure `name` over the capture.
    #[must_use]
    pub fn measure(&self, name: &str) -> Option<&HistogramSnapshot> {
        self.measures
            .iter()
            .find(|(measure, _)| measure.name() == name)
            .map(|(_, times)| times)
    }

    /// The system's times of the threads named `name` (without their number), on Linux.
    #[must_use]
    pub fn threads_named(&self, name: &str) -> Option<&ThreadTime> {
        self.cpu.iter().find(|group| group.name == name)
    }

    /// Events and journeys the limit made it forget.
    #[must_use]
    pub fn lost(&self) -> u64 {
        self.trips_lost + self.threads.iter().map(|thread| thread.lost).sum::<u64>()
    }
}

/// A capture made by hand, for the tests of what is written from one.
#[cfg(test)]
pub(crate) fn empty() -> Capture {
    Capture {
        started: 0,
        ended: 1_000_000,
        threads: Vec::new(),
        trips: Vec::new(),
        trips_lost: 0,
        measures: Vec::new(),
        pools: Vec::new(),
        journeys: Vec::new(),
        cpu: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::record::Event;
    use crate::{MAX_STAGES, count};

    /// One test for all of it: a capture is the process's, and tests of one binary may share one.
    #[test]
    fn a_capture_holds_what_happened_inside_it() {
        static WORK: Measure = Measure::new("test.capture.work");
        static OPEN: Measure = Measure::new("test.capture.open");
        static LATE: Pool = Pool::new("test.capture.pool");
        static TRIP: Journey = Journey::new("test.capture.trip", &["a"], &["r"], &["used"]);
        let names = |capture: &Capture| {
            let mut names: Vec<_> = capture
                .threads
                .iter()
                .flat_map(|thread| &thread.events)
                .map(|event| match *event {
                    Event::Span { work, item, .. } => (work.name, item),
                    Event::Count { name, .. } => (name, None),
                })
                .filter(|(name, _)| name.starts_with("test.capture."))
                .collect();
            names.sort_unstable();
            names
        };
        crate::set_on(true);
        assert!(stop().is_none());
        assert_eq!(running_for(), None);
        drop(WORK.scope());
        count("test.capture.count", 1.0);
        let open_before = OPEN.scope();
        // The clock of some systems is coarse: begun at the very time the capture is, it would be inside it.
        std::thread::sleep(std::time::Duration::from_millis(1));
        start(3).unwrap();
        assert_eq!(start(3), Err(AlreadyRecording));
        drop(open_before);
        drop(WORK.scope_of([1, -2, 3]));
        count("test.capture.count", 2.0);
        std::thread::Builder::new()
            .name("test worker".to_owned())
            .spawn(|| {
                for x in 0..5 {
                    drop(WORK.scope_of([x, 0, 0]));
                }
            })
            .unwrap()
            .join()
            .unwrap();
        drop(LATE.track(async {}));
        TRIP.ended(Trip {
            item: [0; 3],
            reason: 0,
            ending: 0,
            moments: [5; MAX_STAGES + 1],
        });
        let open_after = OPEN.scope();
        let capture = stop().unwrap();
        drop(open_after);

        assert_eq!(
            names(&capture),
            [
                ("test.capture.count", None),
                ("test.capture.work", Some([1, -2, 3])),
                ("test.capture.work", Some([2, 0, 0])),
                ("test.capture.work", Some([3, 0, 0])),
                ("test.capture.work", Some([4, 0, 0])),
            ],
            "the last three of the thread that ended, nothing begun before"
        );
        // Of its own thread: other tests of the process may lose some too.
        let worker = capture.threads.iter().find(|t| t.name == "test worker");
        assert_eq!(worker.unwrap().lost, 2);
        assert!(capture.lost() >= 2);
        assert_eq!(
            capture.measure("test.capture.work").unwrap().count(),
            6,
            "the durations are whole"
        );
        let pool = capture.pool("test.capture.pool").unwrap();
        assert_eq!((pool.submitted, pool.given_up), (1, 1));
        assert_eq!(capture.journey("test.capture.trip").unwrap().count(), 1);
        assert!(capture.trips.iter().any(|(of, _)| of.name() == TRIP.name()));
        assert!(running_for().is_none());

        // A system is timed only inside a capture, and one that is short is only counted.
        let system = Measure::of_system("test.capture.system");
        drop(system.scope());
        assert_eq!(system.snapshot().count(), 0, "no capture");
        start(3).unwrap();
        let short = system.scope();
        drop(short);
        let long = system.scope();
        std::thread::sleep(std::time::Duration::from_millis(1));
        drop(long);
        Measure::of_pass("test.capture.pass").lasted(2_000_000);
        let systems = stop().unwrap();
        assert_eq!(systems.measure("test.capture.system").unwrap().count(), 2);
        assert_eq!(systems.measure("test.capture.pass").unwrap().count(), 1);
        let drawn = names(&systems);
        let long = ("test.capture.system", None);
        assert!(drawn.contains(&long) && drawn.contains(&("test.capture.pass", None)));

        // The next one starts empty.
        start(3).unwrap();
        assert!(running_for().is_some());
        let next = stop().unwrap();
        assert!(names(&next).is_empty());
        assert!(next.measure("test.capture.work").is_none());
    }
}
