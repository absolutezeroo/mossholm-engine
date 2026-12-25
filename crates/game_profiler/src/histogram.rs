//! Durations counted in buckets, so that percentiles cost a fixed memory and recording one costs a
//! few atomic additions from any thread.
//!
//! The buckets are log-linear: each doubling of the value is cut in 32, so a percentile is at most
//! 1/32 (3.1 %) above the duration it stands for. Totals only grow; the figures of an interval are
//! the difference of two [`HistogramSnapshot`]s (percentiles themselves can never be subtracted).

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

/// Buckets per doubling, as a power of two.
const FINE_BITS: u32 = 5;
const FINE: u64 = 1 << FINE_BITS;
/// Longest duration told apart: about 18 minutes; longer ones count as that.
const LONGEST: u64 = (1 << 40) - 1;
const BUCKETS: usize = bucket_of(LONGEST) + 1;

/// The bucket of `value` nanoseconds.
const fn bucket_of(value: u64) -> usize {
    let value = if value > LONGEST { LONGEST } else { value };
    if value < FINE {
        return value as usize;
    }
    // The highest bit gives the doubling, the 5 below it the place in it.
    let shift = value.ilog2() - FINE_BITS;
    ((shift as u64 + 1) * FINE + (value >> shift) - FINE) as usize
}

/// The longest duration bucket `index` holds.
const fn top_of(index: usize) -> u64 {
    let index = index as u64;
    if index < FINE {
        return index;
    }
    let shift = index / FINE - 1;
    ((index % FINE + FINE + 1) << shift) - 1
}

/// Durations recorded from any thread. Empty, it takes a few bytes: the buckets (about 9 KiB) come
/// with the first duration.
#[derive(Debug, Default)]
pub struct Histogram {
    buckets: OnceLock<Vec<AtomicU64>>,
    total: AtomicU64,
}

impl Histogram {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            buckets: OnceLock::new(),
            total: AtomicU64::new(0),
        }
    }

    /// Counts one duration of `nanos`.
    pub fn record(&self, nanos: u64) {
        let buckets = self
            .buckets
            .get_or_init(|| (0..BUCKETS).map(|_| AtomicU64::new(0)).collect());
        if let Some(bucket) = buckets.get(bucket_of(nanos)) {
            bucket.fetch_add(1, Ordering::Relaxed);
            self.total.fetch_add(nanos, Ordering::Relaxed);
        }
    }

    /// Everything recorded so far.
    #[must_use]
    pub fn snapshot(&self) -> HistogramSnapshot {
        HistogramSnapshot {
            counts: self.buckets.get().map_or_else(Vec::new, |buckets| {
                buckets
                    .iter()
                    .map(|bucket| bucket.load(Ordering::Relaxed))
                    .collect()
            }),
            total: self.total.load(Ordering::Relaxed),
        }
    }
}

/// The durations of a [`Histogram`] at one moment, or between two ([`Self::since`]).
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct HistogramSnapshot {
    /// Per bucket; empty before the first duration.
    counts: Vec<u64>,
    total: u64,
}

impl HistogramSnapshot {
    /// What was recorded after `earlier`, a snapshot of the same histogram.
    #[must_use]
    pub fn since(&self, earlier: &Self) -> Self {
        Self {
            counts: self
                .counts
                .iter()
                .enumerate()
                .map(|(index, count)| {
                    count.saturating_sub(earlier.counts.get(index).copied().unwrap_or(0))
                })
                .collect(),
            total: self.total.saturating_sub(earlier.total),
        }
    }

    /// How many durations.
    #[must_use]
    pub fn count(&self) -> u64 {
        self.counts.iter().sum()
    }

    /// Their sum, in nanoseconds.
    #[must_use]
    pub fn total(&self) -> u64 {
        self.total
    }

    /// Their mean, in nanoseconds; 0 without any.
    #[must_use]
    pub fn mean(&self) -> u64 {
        self.total.checked_div(self.count()).unwrap_or(0)
    }

    /// The duration `percent` of them do not pass (nearest rank, at most 3.1 % too long); 0
    /// without any. 100 gives the longest.
    #[must_use]
    pub fn percentile(&self, percent: f64) -> u64 {
        let count = self.count();
        let rank = ((percent / 100.0 * count as f64).ceil() as u64).clamp(1, count.max(1));
        let mut seen = 0;
        for (index, of_bucket) in self.counts.iter().enumerate() {
            seen += of_bucket;
            if seen >= rank {
                return top_of(index);
            }
        }
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buckets_follow_each_other_and_hold_what_they_say() {
        for index in 1..BUCKETS {
            let first = top_of(index - 1) + 1;
            assert_eq!(bucket_of(first), index, "first of {index}");
            assert_eq!(bucket_of(top_of(index)), index, "last of {index}");
            // At most 1/32 wide.
            assert!((top_of(index) - first) * FINE <= first, "{index}");
        }
        assert_eq!(bucket_of(u64::MAX), BUCKETS - 1);
    }

    #[test]
    fn percentiles_are_near_the_durations_recorded() {
        let histogram = Histogram::new();
        for micros in 1..=1_000 {
            histogram.record(micros * 1_000);
        }
        let all = histogram.snapshot();
        assert_eq!(all.count(), 1_000);
        assert_eq!(all.mean(), 500_500);
        for (percent, exact) in [(50.0, 500_000), (99.0, 990_000), (100.0, 1_000_000)] {
            let told = all.percentile(percent);
            assert!(
                (exact..=exact + exact / 32).contains(&told),
                "p{percent}: {told}"
            );
        }
    }

    #[test]
    fn an_interval_is_the_difference_of_two_snapshots() {
        let histogram = Histogram::new();
        let empty = histogram.snapshot();
        assert_eq!(
            (empty.count(), empty.mean(), empty.percentile(99.0)),
            (0, 0, 0)
        );
        histogram.record(1_000_000);
        let before = histogram.snapshot();
        histogram.record(10);
        histogram.record(20);
        let between = histogram.snapshot().since(&before);
        assert_eq!((between.count(), between.total()), (2, 30));
        assert_eq!(between.percentile(100.0), 20, "the long one came before");
        assert_eq!(before.since(&empty), before);
    }
}
