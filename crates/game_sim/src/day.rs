//! What hour it is (ADR 0080): a pure function of the world's clock and of the record kept when the
//! hour was last set ([`DayAnchor`]). Nothing counts and nothing is stepped: setting the hour,
//! stopping it or passing it faster each write another anchor, and the world's clock, which what
//! grows relies on, is never touched.
//!
//! A pack cuts its day into parts ([`DayParts`]), each with the hour it begins at on a clock of 24
//! hours and the real time it lasts: the hours of a part pass evenly over it, so a night is made
//! longer without moving a colour. A day begins with its first part, which is when its number goes
//! up. Integers only (INV-05).

use game_content::skies::SkyRules;
use serde::{Deserialize, Serialize};

#[cfg(test)]
mod tests;

/// An hour, in the units hours are counted in here.
pub const HOUR: u32 = 1_000_000;

/// A whole turn of the clock.
pub const DAY_HOURS: u32 = 24 * HOUR;

/// What a pack writes an hour in: a thousandth of it.
pub const HOURS_PER_THOUSANDTH: u32 = HOUR / 1_000;

/// The rate of an hour that passes as the pack says.
pub const NORMAL_RATE: u32 = 1 << 16;

/// The fastest an hour passes.
pub const MAX_RATE: u32 = 100 * NORMAL_RATE;

/// The most parts a day has.
pub const MAX_DAY_PARTS: usize = 8;

/// The longest a part lasts, in ticks: a day of real time.
pub const MAX_PART_TICKS: u32 = 86_400 * crate::TICK_HZ;

/// A part of the day.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct DayPart {
    /// The hour it begins at, in thousandths, under 24,000.
    pub from: u16,
    /// The ticks it lasts, 1 at least.
    pub ticks: u32,
}

/// Why a list of parts makes no day.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
pub enum DayPartsError {
    #[error("{0} parts, at most {MAX_DAY_PARTS}")]
    TooMany(usize),
    #[error("part {0} begins at no hour of the clock")]
    Hour(usize),
    #[error("part {0} does not begin after the one before it")]
    Order(usize),
    #[error("part {0} lasts no time, or more than a day")]
    Length(usize),
}

/// How the hours of a day pass. Without a part, it is noon for ever.
#[derive(Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(try_from = "Vec<DayPart>", into = "Vec<DayPart>")]
pub struct DayParts(Vec<DayPart>);

impl TryFrom<Vec<DayPart>> for DayParts {
    type Error = DayPartsError;

    fn try_from(parts: Vec<DayPart>) -> Result<Self, DayPartsError> {
        if parts.len() > MAX_DAY_PARTS {
            return Err(DayPartsError::TooMany(parts.len()));
        }
        let mut before: Option<u16> = None;
        for (index, part) in parts.iter().enumerate() {
            if u32::from(part.from) * HOURS_PER_THOUSANDTH >= DAY_HOURS {
                return Err(DayPartsError::Hour(index));
            }
            if before.is_some_and(|before| before >= part.from) {
                return Err(DayPartsError::Order(index));
            }
            if !(1..=MAX_PART_TICKS).contains(&part.ticks) {
                return Err(DayPartsError::Length(index));
            }
            before = Some(part.from);
        }
        Ok(Self(parts))
    }
}

impl From<DayParts> for Vec<DayPart> {
    fn from(parts: DayParts) -> Self {
        parts.0
    }
}

impl DayParts {
    /// The parts of a sky, whose rules hold what this asks.
    #[must_use]
    pub fn of(rules: &SkyRules) -> Self {
        let parts = rules.parts.iter().map(|part| DayPart {
            from: part.from,
            ticks: part.lasts_s.saturating_mul(crate::TICK_HZ),
        });
        Self::try_from(parts.collect::<Vec<_>>()).unwrap_or_default()
    }

    #[must_use]
    pub fn parts(&self) -> &[DayPart] {
        &self.0
    }

    /// The ticks of a whole day, 0 where it is always noon.
    #[must_use]
    pub fn ticks(&self) -> u32 {
        // At most `MAX_DAY_PARTS` times `MAX_PART_TICKS`.
        self.0.iter().map(|part| part.ticks).sum()
    }

    /// The hour the day begins at.
    fn first(&self) -> u32 {
        (self.0.first()).map_or(DAY_HOURS / 2, |part| {
            u32::from(part.from) * HOURS_PER_THOUSANDTH
        })
    }

    /// Each part as the hours since the day began, where it starts and how many it has, and its
    /// ticks.
    fn spans(&self) -> impl Iterator<Item = (u32, u32, u32)> {
        let first = self.first();
        let since = move |part: &DayPart| u32::from(part.from) * HOURS_PER_THOUSANDTH - first;
        let ends = self.0.iter().skip(1).map(since).chain([DAY_HOURS]);
        self.0.iter().zip(ends).map(move |(part, end)| {
            let start = since(part);
            (start, end - start, part.ticks)
        })
    }

    /// The hours passed since the day began, `ticks` into it: a whole turn from its end on.
    #[must_use]
    pub fn hours_since(&self, ticks: u32) -> u32 {
        let mut left = ticks;
        for (start, hours, lasts) in self.spans() {
            if left < lasts {
                let into = u64::from(hours) * u64::from(left) / u64::from(lasts);
                // Under `hours`, itself at most a turn.
                return start + u32::try_from(into).unwrap_or(hours);
            }
            left -= lasts;
        }
        if self.0.is_empty() { 0 } else { DAY_HOURS }
    }

    /// The hour `ticks` into the day, under [`DAY_HOURS`].
    #[must_use]
    pub fn hour(&self, ticks: u32) -> u32 {
        (self.first() + self.hours_since(ticks)) % DAY_HOURS
    }

    /// The first tick of the day at which it is `hour` or past it: the whole day's ticks for an
    /// hour that only comes with the next day.
    #[must_use]
    pub fn ticks_at(&self, hour: u32) -> u32 {
        let since = (hour % DAY_HOURS + DAY_HOURS - self.first()) % DAY_HOURS;
        let mut before = 0;
        for (start, hours, lasts) in self.spans() {
            if since < start + hours {
                let into = u64::from(since - start) * u64::from(lasts);
                // At most `lasts`.
                let ticks = into.div_ceil(u64::from(hours));
                return before + u32::try_from(ticks).unwrap_or(lasts);
            }
            before += lasts;
        }
        before
    }

    /// The part `ticks` into the day is in, by its place in [`Self::parts`]; none where it is
    /// always noon.
    #[must_use]
    pub fn part_at(&self, ticks: u32) -> Option<usize> {
        let mut left = ticks;
        for (index, part) in self.0.iter().enumerate() {
            if left < part.ticks {
                return Some(index);
            }
            left -= part.ticks;
        }
        self.0.len().checked_sub(1)
    }
}

/// A moment of the sky: `ticks` into day number `day`.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Default)]
pub struct DayMoment {
    pub day: u32,
    pub ticks: u32,
}

/// What the hour is computed from: at world clock `clock` it was `ticks` into day `day`, passing at
/// `rate`. It keeps the parts it was counted with, so that a pack that changes the length of its
/// day moves no hour ([`Self::with_parts`]).
#[derive(Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub struct DayAnchor {
    pub clock: u64,
    pub day: u32,
    pub ticks: u32,
    /// In 1/65,536 of the pack's own ([`NORMAL_RATE`]); 0: the hour stands still.
    pub rate: u32,
    pub parts: DayParts,
}

impl DayAnchor {
    /// The first day of a world, at `hour`.
    #[must_use]
    pub fn first_day(parts: DayParts, hour: u32, clock: u64) -> Self {
        let whole = parts.ticks();
        let ticks = parts.ticks_at(hour);
        Self {
            clock,
            day: 0,
            ticks: if ticks < whole { ticks } else { 0 },
            rate: NORMAL_RATE,
            parts,
        }
    }

    /// It is `hour`, always, whatever the sky says of its day.
    #[must_use]
    pub fn still(hour: u32) -> Self {
        // A tick a thousandth of an hour: it is exactly the one a pack writes.
        let parts = DayParts(vec![DayPart {
            from: 0,
            ticks: DAY_HOURS / HOURS_PER_THOUSANDTH,
        }]);
        Self {
            rate: 0,
            ..Self::first_day(parts, hour, 0)
        }
    }

    /// The moment it is at `clock`: the anchor's own for a time before it. The largest day never
    /// ends.
    #[must_use]
    pub fn moment(&self, clock: u64) -> DayMoment {
        let whole = u128::from(self.parts.ticks());
        if whole == 0 {
            return DayMoment {
                day: self.day,
                ticks: 0,
            };
        }
        let passed = u128::from(clock.saturating_sub(self.clock)) * u128::from(self.rate);
        let ticks = u128::from(self.ticks) + passed / u128::from(NORMAL_RATE);
        let day = u128::from(self.day) + ticks / whole;
        match (u32::try_from(day), u32::try_from(ticks % whole)) {
            (Ok(day), Ok(ticks)) => DayMoment { day, ticks },
            _ => DayMoment {
                day: u32::MAX,
                ticks: self.parts.ticks() - 1,
            },
        }
    }

    /// The hour it is at `clock`, under [`DAY_HOURS`].
    #[must_use]
    pub fn hour(&self, clock: u64) -> u32 {
        self.parts.hour(self.moment(clock).ticks)
    }

    /// The same sky, anchored at `clock`.
    fn anchored(&self, clock: u64) -> Self {
        let DayMoment { day, ticks } = self.moment(clock);
        Self {
            clock,
            day,
            ticks,
            rate: self.rate,
            parts: self.parts.clone(),
        }
    }

    /// It is the next `hour` from `clock` on, never an earlier day: now, when it is that hour. Where
    /// it is always noon, nothing changes.
    #[must_use]
    pub fn forward_to(&self, clock: u64, hour: u32) -> Self {
        let now = self.anchored(clock);
        let whole = now.parts.ticks();
        if whole == 0 {
            return now;
        }
        let ticks = now.parts.ticks_at(hour);
        let days = u32::from(ticks < now.ticks) + ticks / whole;
        match now.day.checked_add(days) {
            Some(day) => Self {
                day,
                ticks: ticks % whole,
                ..now
            },
            None => now,
        }
    }

    /// The hour passes at `rate` from `clock` on, at most [`MAX_RATE`].
    #[must_use]
    pub fn at_rate(&self, clock: u64, rate: u32) -> Self {
        Self {
            rate: rate.min(MAX_RATE),
            ..self.anchored(clock)
        }
    }

    /// The same day and hour at `clock`, passing as `parts` say from then on. A sky that had none
    /// begins its day at `starts_at`.
    #[must_use]
    pub fn with_parts(&self, clock: u64, parts: DayParts, starts_at: u32) -> Self {
        let now = self.anchored(clock);
        let hour = if now.parts.ticks() == 0 {
            starts_at
        } else {
            now.parts.hour(now.ticks)
        };
        let whole = parts.ticks();
        let ticks = parts.ticks_at(hour);
        // An hour past the last tick of the new day is the first of the next.
        let next = whole > 0 && ticks >= whole;
        Self {
            clock,
            day: now.day.saturating_add(u32::from(next)),
            ticks: if next { 0 } else { ticks },
            rate: now.rate,
            parts,
        }
    }

    /// The hours passed at `clock` since the first day began, to follow what turns slower than a
    /// day.
    #[must_use]
    pub fn hours_lived(&self, clock: u64) -> u64 {
        let DayMoment { day, ticks } = self.moment(clock);
        u64::from(day) * u64::from(DAY_HOURS) + u64::from(self.parts.hours_since(ticks))
    }

    /// The hour the days begin at.
    #[must_use]
    pub fn first_hour(&self) -> u32 {
        self.parts.first()
    }
}
