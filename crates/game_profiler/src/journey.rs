//! Items followed across threads: a [`Journey`] names the stages one goes through, and is told of
//! each item once, when it ends ([`Trip`]).
//!
//! The owner of the item keeps its moments ([`now`](crate::now)) as it goes, because only the owner
//! knows how it ended: a mesh can be finished and never shown. Stages alternate waits and work, so
//! that a long journey says which of the two it is made of.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use crate::record::{self, Ring};
use crate::{Histogram, HistogramSnapshot, Item, is_on, lock};

/// Most stages of a journey, and most reasons or endings.
pub const MAX_STAGES: usize = 8;
pub const MAX_KINDS: usize = 8;

static JOURNEYS: Mutex<Vec<&'static Journey>> = Mutex::new(Vec::new());

/// The stages a kind of item goes through, why one is wanted and how it can end: a `static` of the
/// module that owns the items.
#[derive(Debug)]
pub struct Journey {
    name: &'static str,
    stages: &'static [&'static str],
    reasons: &'static [&'static str],
    endings: &'static [&'static str],
    /// Stages before this one are not drawn on the timeline, only written on the item.
    drawn_from: usize,
    /// Per stage, for the items that ended as `endings[0]`: a journey cut short says nothing of a
    /// stage it left.
    times: [Histogram; MAX_STAGES],
    /// From the first drawn stage to the end, for the same items.
    whole: Histogram,
    /// Per reason, then ending.
    counts: [[AtomicU64; MAX_KINDS]; MAX_KINDS],
    /// The last items of the capture being recorded.
    trips: Mutex<Ring<Trip>>,
    known: AtomicBool,
}

/// An item whose journey ended. `reason` and `ending` are places in the journey's lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Trip {
    pub item: Item,
    pub reason: u8,
    pub ending: u8,
    /// When it entered each stage, then when it left the last; 0 for a stage never reached.
    pub moments: [u64; MAX_STAGES + 1],
}

impl Journey {
    /// `endings[0]` is the good one: the item was used. At most [`MAX_STAGES`] stages and
    /// [`MAX_KINDS`] reasons and endings (checked when the `static` is compiled).
    #[must_use]
    pub const fn new(
        name: &'static str,
        stages: &'static [&'static str],
        reasons: &'static [&'static str],
        endings: &'static [&'static str],
    ) -> Self {
        assert!(!stages.is_empty() && stages.len() <= MAX_STAGES);
        assert!(!reasons.is_empty() && reasons.len() <= MAX_KINDS);
        assert!(!endings.is_empty() && endings.len() <= MAX_KINDS);
        Self {
            name,
            stages,
            reasons,
            endings,
            drawn_from: 0,
            times: [const { Histogram::new() }; MAX_STAGES],
            whole: Histogram::new(),
            counts: [const { [const { AtomicU64::new(0) }; MAX_KINDS] }; MAX_KINDS],
            trips: Mutex::new(Ring::new()),
            known: AtomicBool::new(false),
        }
    }

    /// Draws the items from stage `stage` on: a first stage where thousands of items wait for
    /// something else would hide the rest.
    #[must_use]
    pub const fn drawn_from(mut self, stage: usize) -> Self {
        assert!(stage < self.stages.len());
        self.drawn_from = stage;
        self
    }

    #[must_use]
    pub fn name(&self) -> &'static str {
        self.name
    }

    #[must_use]
    pub fn stages(&self) -> &'static [&'static str] {
        self.stages
    }

    pub(crate) fn first_drawn(&self) -> usize {
        self.drawn_from
    }

    pub(crate) fn reason(&self, trip: &Trip) -> &'static str {
        name_of(self.reasons, trip.reason)
    }

    pub(crate) fn ending(&self, trip: &Trip) -> &'static str {
        name_of(self.endings, trip.ending)
    }

    /// An item ended. Always counted; its times only while the profiler is on.
    pub fn ended(&'static self, trip: Trip) {
        if !self.known.swap(true, Ordering::Relaxed) {
            lock(&JOURNEYS).push(self);
        }
        let count = self
            .counts
            .get(usize::from(trip.reason))
            .and_then(|endings| endings.get(usize::from(trip.ending)));
        if let Some(count) = count {
            count.fetch_add(1, Ordering::Relaxed);
        }
        if !is_on() {
            return;
        }
        if trip.ending == 0 {
            for (stage, times) in self.times.iter().enumerate().take(self.stages.len()) {
                let (from, to) = self.span(&trip, stage);
                times.record(to - from);
            }
            let (from, _) = self.span(&trip, self.drawn_from);
            self.whole.record(self.end(&trip).saturating_sub(from));
        }
        // One given up before the stages drawn is only a count.
        if trip.moments.get(self.drawn_from).is_some_and(|&at| at > 0)
            && let Some(since) = record::since()
        {
            lock(&self.trips).push(since, trip);
        }
    }

    /// The items kept of the capture `since`, taken out, and how many it forgot.
    pub(crate) fn take_trips(&self, since: u64) -> (Vec<Trip>, u64) {
        lock(&self.trips).take(since)
    }

    /// When `trip` ended.
    pub(crate) fn end(&self, trip: &Trip) -> u64 {
        trip.moments.iter().copied().max().unwrap_or(0)
    }

    /// When `trip` entered and left `stage`. A stage it never reached is empty, at the end; the last
    /// one it reached lasts until the end.
    pub(crate) fn span(&self, trip: &Trip, stage: usize) -> (u64, u64) {
        let end = self.end(trip);
        let entered = |stage: usize| match trip.moments.get(stage) {
            Some(&moment) if moment > 0 && stage <= self.stages.len() => moment,
            _ => end,
        };
        let from = entered(stage);
        (from, entered(stage + 1).max(from))
    }

    /// Items that ended with `ending`, whatever the reason, since the start of the process.
    #[must_use]
    pub fn ended_as(&self, ending: u8) -> u64 {
        self.counts
            .iter()
            .filter_map(|endings| endings.get(usize::from(ending)))
            .map(|count| count.load(Ordering::Relaxed))
            .sum()
    }

    /// Items wanted for `reason` that ended with `ending`, since the start of the process.
    #[must_use]
    pub fn counted(&self, reason: u8, ending: u8) -> u64 {
        self.counts
            .get(usize::from(reason))
            .and_then(|endings| endings.get(usize::from(ending)))
            .map_or(0, |count| count.load(Ordering::Relaxed))
    }

    /// Everything counted since the start of the process.
    #[must_use]
    pub fn snapshot(&'static self) -> JourneySnapshot {
        JourneySnapshot {
            journey: self,
            times: self
                .times
                .iter()
                .take(self.stages.len())
                .map(Histogram::snapshot)
                .collect(),
            whole: self.whole.snapshot(),
            counts: self
                .counts
                .each_ref()
                .map(|endings| endings.each_ref().map(|n| n.load(Ordering::Relaxed))),
        }
    }

    pub(crate) fn all() -> Vec<&'static Self> {
        lock(&JOURNEYS).clone()
    }
}

fn name_of(names: &[&'static str], index: u8) -> &'static str {
    names.get(usize::from(index)).copied().unwrap_or("?")
}

/// A [`Journey`]'s items up to one moment, or between two ([`Self::since`]).
#[derive(Debug, Clone)]
pub struct JourneySnapshot {
    pub journey: &'static Journey,
    /// Per stage, the time of the items that ended well.
    pub times: Vec<HistogramSnapshot>,
    /// From the first drawn stage to the end, for the same items.
    pub whole: HistogramSnapshot,
    counts: [[u64; MAX_KINDS]; MAX_KINDS],
}

impl JourneySnapshot {
    #[must_use]
    pub fn since(&self, earlier: &Self) -> Self {
        let mut counts = self.counts;
        for (now, before) in counts
            .iter_mut()
            .flatten()
            .zip(earlier.counts.iter().flatten())
        {
            *now = now.saturating_sub(*before);
        }
        Self {
            journey: self.journey,
            times: self
                .times
                .iter()
                .zip(&earlier.times)
                .map(|(now, before)| now.since(before))
                .collect(),
            whole: self.whole.since(&earlier.whole),
            counts,
        }
    }

    /// The items by ending, in the journey's order.
    #[must_use]
    pub fn endings(&self) -> Vec<(&'static str, u64)> {
        (0..)
            .zip(self.journey.endings)
            .map(|(ending, &name)| {
                let of = |endings: &[u64; MAX_KINDS]| endings.get(ending).copied().unwrap_or(0);
                (name, self.counts.iter().map(of).sum())
            })
            .collect()
    }

    /// The items by reason, in the journey's order.
    #[must_use]
    pub fn reasons(&self) -> Vec<(&'static str, u64)> {
        self.journey
            .reasons
            .iter()
            .zip(&self.counts)
            .map(|(&name, endings)| (name, endings.iter().sum()))
            .collect()
    }

    /// Every item that ended.
    #[must_use]
    pub fn count(&self) -> u64 {
        self.counts.iter().flatten().sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn trip(reason: u8, ending: u8, first: [u64; 4]) -> Trip {
        let mut moments = [0; MAX_STAGES + 1];
        moments[0] = first[0];
        moments[1] = first[1];
        moments[2] = first[2];
        moments[3] = first[3];
        Trip {
            item: [1, 2, 3],
            reason,
            ending,
            moments,
        }
    }

    #[test]
    fn stages_are_timed_for_the_items_used_and_every_item_is_counted() {
        static TRIPS: Journey = Journey::new(
            "test.journey.times",
            &["wait", "work", "leave"],
            &["new", "again"],
            &["used", "lost"],
        );
        crate::set_on(true);
        TRIPS.ended(trip(0, 0, [10, 20, 50, 51]));
        let before = TRIPS.snapshot();
        TRIPS.ended(trip(1, 0, [10, 15, 30, 31]));
        TRIPS.ended(trip(1, 1, [10, 1_000, 0, 2_000]));
        let between = TRIPS.snapshot().since(&before);
        assert_eq!(between.endings(), [("used", 1), ("lost", 1)]);
        assert_eq!(between.reasons(), [("new", 0), ("again", 2)]);
        assert_eq!(between.count(), 2);
        let totals: Vec<u64> = between.times.iter().map(HistogramSnapshot::total).collect();
        assert_eq!(totals, [5, 15, 1], "the lost one is not timed");
        assert_eq!(between.whole.total(), 21);
        assert_eq!((TRIPS.ended_as(0), TRIPS.counted(1, 0)), (2, 1));
    }

    #[test]
    fn a_journey_cut_short_spends_its_end_in_the_stage_it_reached() {
        static TRIPS: Journey = Journey::new(
            "test.journey.cut",
            &["a", "b", "c"],
            &["r"],
            &["used", "lost"],
        );
        // Reached b at 20, given up at 90.
        let cut = Trip {
            moments: {
                let mut moments = [0; MAX_STAGES + 1];
                (moments[0], moments[1], moments[MAX_STAGES]) = (10, 20, 90);
                moments
            },
            ..trip(0, 1, [0; 4])
        };
        assert_eq!(TRIPS.span(&cut, 0), (10, 20));
        assert_eq!(TRIPS.span(&cut, 1), (20, 90));
        assert_eq!(TRIPS.span(&cut, 2), (90, 90));
    }
}
