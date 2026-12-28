//! Which rows of a long list are built, from how high they are, what is in sight and which must be there. Numbers
//! alone: `super::long` builds the rows and measures them.
//!
//! Heights are *pitches*: from the top of a row to the top of the next, the space between them included. A row that
//! shows nothing has none.

use std::collections::BTreeSet;

/// The most rows built under the first in sight, and above it.
const MOST_BELOW: usize = 64;
const MOST_ABOVE: usize = 32;
/// The rows built at each end of the list, by which the keyboard enters it.
const ENDS: usize = 2;
/// The rows built on each side of one that must be there.
pub(crate) const BESIDE: usize = 8;
/// What a row counts for before any was measured.
const FIRST_GUESS: f64 = 80.0;

/// How high the rows of a list are: as measured, or the mean of those that were.
#[derive(Clone, PartialEq, Debug)]
pub(crate) struct Pitches {
    known: Vec<Option<f64>>,
    /// Of a row never measured. It moves only by [`Pitches::learn`]: what stands on it moves with it.
    guess: f64,
}

impl Default for Pitches {
    fn default() -> Self {
        Self::new(0, None)
    }
}

impl Pitches {
    pub(crate) fn new(count: usize, guess: Option<f64>) -> Self {
        Self {
            known: vec![None; count],
            guess: guess.unwrap_or(FIRST_GUESS),
        }
    }

    pub(crate) fn count(&self) -> usize {
        self.known.len()
    }

    pub(crate) fn guess(&self) -> f64 {
        self.guess
    }

    pub(crate) fn known(&self, row: usize) -> Option<f64> {
        self.known.get(row).copied().flatten()
    }

    pub(crate) fn of(&self, row: usize) -> f64 {
        self.known(row).unwrap_or(self.guess)
    }

    pub(crate) fn set(&mut self, row: usize, pitch: Option<f64>) {
        if let Some(known) = self.known.get_mut(row) {
            *known = pitch;
        }
    }

    /// Takes the mean of what is known for the rest, unless it is about what it was.
    pub(crate) fn learn(&mut self) {
        let (mut sum, mut count) = (0.0, 0.0);
        for pitch in self.known.iter().flatten() {
            sum += pitch;
            count += 1.0;
        }
        if count > 0.0 && (sum / count - self.guess).abs() > 1.0 {
            self.guess = sum / count;
        }
    }

    /// The height of `rows` together.
    pub(crate) fn between(&self, rows: std::ops::Range<usize>) -> f64 {
        let known = self.known.get(rows).unwrap_or_default();
        known.iter().map(|pitch| pitch.unwrap_or(self.guess)).sum()
    }

    /// Where the top of `row` is, from that of the list.
    pub(crate) fn top(&self, row: usize) -> f64 {
        self.between(0..row.min(self.count()))
    }

    /// The row that is `at` from the top of the list; the first or the last beyond its ends.
    pub(crate) fn at(&self, at: f64) -> usize {
        let mut bottom = 0.0;
        for row in 0..self.count() {
            bottom += self.of(row);
            if bottom > at {
                return row;
            }
        }
        self.count().saturating_sub(1)
    }

    /// Where a list of which `sight` is shown is really seen from, told to be from `from`: past its end, what is seen
    /// is its end.
    pub(crate) fn seen(&self, from: f64, sight: f64) -> f64 {
        from.min(self.top(self.count()) - sight).max(0.0)
    }

    /// The row a page of `sight` further than `row`, `down` or up; at least the next one.
    pub(crate) fn page(&self, row: usize, sight: f64, down: bool) -> usize {
        let last = self.count().saturating_sub(1);
        let mut left = sight - self.of(row);
        let mut to = row;
        loop {
            let next = if down { to + 1 } else { to.wrapping_sub(1) };
            if next > last {
                return to;
            }
            left -= self.of(next);
            if left < 0.0 && to != row {
                return to;
            }
            to = next;
        }
    }
}

/// The rows to build where the list is seen from `from`, over `sight`: those in sight and as far again on each side,
/// the ends, and `pins` with those beside them. At most 128, however low the rows are, for up to two pins.
pub(crate) fn rows(pitches: &Pitches, from: f64, sight: f64, pins: &[usize]) -> BTreeSet<usize> {
    let count = pitches.count();
    let mut rows = BTreeSet::new();
    if count == 0 {
        return rows;
    }
    let from = pitches.seen(from, sight);
    let first = pitches.at(from);
    let top = pitches.top(first) - from;
    let mut bottom = top;
    for row in (first..count).take(MOST_BELOW) {
        if bottom >= sight * 2.0 {
            break;
        }
        rows.insert(row);
        bottom += pitches.of(row);
    }
    let mut above = top;
    for row in (0..first).rev().take(MOST_ABOVE) {
        if above <= -sight {
            break;
        }
        rows.insert(row);
        above -= pitches.of(row);
    }
    rows.extend(0..ENDS.min(count));
    rows.extend(count.saturating_sub(ENDS)..count);
    for &pin in pins.iter().filter(|pin| **pin < count) {
        rows.extend(pin.saturating_sub(BESIDE)..(pin + BESIDE + 1).min(count));
    }
    rows
}

#[cfg(test)]
mod tests;
