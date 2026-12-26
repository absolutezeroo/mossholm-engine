//! What time makes of a block (ADR 0053): which of its stages a cell is at, a pure function of the
//! world's clock and of the little its cell keeps ([`ProcessRecord`]). Nothing counts: a cell looked
//! at every tick and one looked at after a year are at the same stage at the same time, so a
//! process costs only when something of it is to be shown.
//!
//! Progress is counted in 1/1024 of a tick, exactly: what a change of speed leaves is what there was.
//! How long each stage lasts is drawn once for each cell, from its seed. Integers only (INV-05).

use game_content::blocks::{MAX_TIMED_PERCENT, MAX_TIMED_SPEEDS};
use game_voxel::BlockPos;

use crate::TICK_HZ;

/// The speed of a process nothing slows down nor speeds up, in progress per tick.
pub const FULL_SPEED: u16 = 1024;

/// The most a process is sped up to, about 64 times its own speed.
const FASTEST: u16 = u16::MAX;

/// A process of a block type, as its pack describes it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Process {
    /// How long each stage that ends lasts, in ticks, 1 at least.
    lasts: Vec<u64>,
    /// How much shorter or longer each may be, in thousandths of it, less than all of it.
    jitter: u64,
    end: ProcessEnd,
}

/// What a process does once every stage that ends has ended.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ProcessEnd {
    /// It stays in one more, which does not end.
    Stops,
    /// It is in the first again.
    Restarts,
    /// It is over: its block is another.
    Leaves,
}

/// What a cell keeps of its process.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ProcessRecord {
    /// The world's clock when `progress` was what it was.
    pub anchor: u64,
    /// In 1/1024 of a tick at full speed, since the process began.
    pub progress: u64,
    /// The progress it makes a tick: [`FULL_SPEED`] when nothing changes it ([`speed_of`]), 0 while
    /// it waits.
    pub speed: u16,
    /// What its stages are drawn from.
    pub seed: u64,
}

/// Where a process is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Reached {
    /// In this stage, counted from 0.
    Stage(usize),
    /// Past its last ([`ProcessEnd::Leaves`]).
    Over,
}

impl Process {
    /// One whose stages last `lasts_ms` milliseconds, each up to `jitter` hundredths of it shorter or
    /// longer.
    #[must_use]
    pub fn new(lasts_ms: &[u64], jitter: u8, end: ProcessEnd) -> Self {
        let ticks = |ms: &u64| ms.saturating_mul(u64::from(TICK_HZ)).div_ceil(1_000).max(1);
        Self {
            lasts: lasts_ms.iter().map(ticks).collect(),
            jitter: (u64::from(jitter) * 10).min(999),
            end,
        }
    }

    /// The progress at which each of its stages ends in a cell of this seed, in order.
    fn ends(&self, seed: u64) -> impl Iterator<Item = u64> {
        (0_u64..)
            .zip(&self.lasts)
            .scan(0_u64, move |end, (stage, &ticks)| {
                let drawn = splitmix64(seed ^ splitmix64(stage)) % (2 * self.jitter + 1);
                let thousandths = u128::from(1_000 - self.jitter + drawn);
                let lasts = u128::from(ticks) * u128::from(FULL_SPEED) * thousandths / 1_000;
                *end = end.saturating_add(u64::try_from(lasts).unwrap_or(u64::MAX));
                Some(*end)
            })
    }

    /// The laps a process that has made `progress` is past, in progress, and what it has made of the
    /// one it is in: none but its own for one that does not restart.
    fn lap(&self, seed: u64, progress: u64) -> (u64, u64) {
        if self.end != ProcessEnd::Restarts {
            return (0, progress);
        }
        let within = match self.ends(seed).last() {
            Some(whole) if whole > 0 => progress % whole,
            _ => progress,
        };
        (progress - within, within)
    }

    /// Whether the stage `stage` ends, so that its block changes with time.
    #[must_use]
    pub fn ends_stage(&self, stage: usize) -> bool {
        stage < self.lasts.len()
    }

    /// A process that is at the beginning of `stage` at `now`, or at its end past the last.
    #[must_use]
    pub fn begin(&self, stage: usize, now: u64, speed: u16, seed: u64) -> ProcessRecord {
        ProcessRecord {
            anchor: now,
            progress: self.ends(seed).take(stage).last().unwrap_or(0),
            speed,
            seed,
        }
    }

    /// Where the process of `record` is at `now`.
    #[must_use]
    pub fn reached(&self, record: &ProcessRecord, now: u64) -> Reached {
        let (_, within) = self.lap(record.seed, record.progress_at(now));
        let ended = self
            .ends(record.seed)
            .take_while(|&end| end <= within)
            .count();
        if self.end == ProcessEnd::Leaves && ended >= self.lasts.len() {
            Reached::Over
        } else {
            Reached::Stage(ended)
        }
    }

    /// When the process of `record` is next somewhere else than at `now`, if its speed stays what it
    /// is: the first tick [`Self::reached`] says so. `None`: never.
    #[must_use]
    pub fn next(&self, record: &ProcessRecord, now: u64) -> Option<u64> {
        let (laps, within) = self.lap(record.seed, record.progress_at(now));
        let end = self.ends(record.seed).find(|&end| end > within)?;
        record.when(laps.checked_add(end)?)
    }

    /// When the process of `record` is over, if its speed stays what it is: the first tick
    /// [`Self::reached`] says so. `None`: never.
    #[must_use]
    pub fn over(&self, record: &ProcessRecord) -> Option<u64> {
        if self.end != ProcessEnd::Leaves {
            return None;
        }
        record.when(self.ends(record.seed).last().unwrap_or(0))
    }
}

impl ProcessRecord {
    /// The first tick at which it has made `progress`, at the speed it goes: when it was what it is,
    /// for one that had already.
    fn when(&self, progress: u64) -> Option<u64> {
        let missing = progress.saturating_sub(self.progress);
        if missing == 0 {
            return Some(self.anchor);
        }
        if self.speed == 0 {
            return None;
        }
        self.anchor
            .checked_add(missing.div_ceil(u64::from(self.speed)))
    }

    /// The progress made by `now`: what it was, for a record of a time to come.
    #[must_use]
    pub fn progress_at(&self, now: u64) -> u64 {
        let made = u128::from(now.saturating_sub(self.anchor)) * u128::from(self.speed);
        self.progress
            .saturating_add(u64::try_from(made).unwrap_or(u64::MAX))
    }

    /// The same process, going at `speed` from `now` on.
    #[must_use]
    pub fn at_speed(&self, speed: u16, now: u64) -> Self {
        Self {
            anchor: now,
            progress: self.progress_at(now),
            speed,
            ..*self
        }
    }

    /// The same process, had the last `ticks` not been.
    #[must_use]
    pub fn without(&self, ticks: u64) -> Self {
        Self {
            anchor: self.anchor.saturating_add(ticks),
            ..*self
        }
    }
}

/// The speed of a process that each of these changes, in hundredths of what it is without it, in
/// whatever order: never so slow that it stands still, which is for what it needs to say. Those past
/// what a pack may write change nothing.
#[must_use]
pub fn speed_of(percents: impl IntoIterator<Item = u16>) -> u16 {
    let percents = percents.into_iter().take(MAX_TIMED_SPEEDS);
    let (speed, whole) = percents.fold((u128::from(FULL_SPEED), 1_u128), |(speed, whole), one| {
        let speed = speed.saturating_mul(u128::from(one.min(MAX_TIMED_PERCENT)));
        (speed, whole * 100)
    });
    u16::try_from((speed / whole).max(1)).unwrap_or(FASTEST)
}

/// What the stages of the block at `at` are drawn from, begun at `begun` in a world of seed `world`: a
/// process begun again draws them again, and one looked at again does not.
#[must_use]
pub fn process_seed(world: u64, at: BlockPos, begun: u64) -> u64 {
    [at.x, at.y, at.z]
        .into_iter()
        .map(|axis| u64::from(axis.cast_unsigned()))
        .chain([begun])
        .fold(splitmix64(world), |seed, part| splitmix64(seed ^ part))
}

/// One splitmix64 step (Vigna), as world generation has it: written out, so that no version of Rust
/// changes what a stored seed draws.
const fn splitmix64(x: u64) -> u64 {
    let mut z = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

#[cfg(test)]
mod tests;
