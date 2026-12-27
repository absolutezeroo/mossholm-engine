//! What each effect came to since the world was entered ([`Tally`]): how often it started, how many particles
//! it gave, how many did not come and why, and, when asked, how long its particles take to move.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use game_content::particles::{Effect, Matters};

/// How long what goes by the second and by the frame is counted before it is told, in seconds.
const WINDOW_S: f32 = 0.5;

/// Why an effect, or some of its particles, did not come.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub(crate) enum Why {
    TooFar,
    Off,
    /// One of it has just started beside it, and its file keeps them `apart`.
    Beside,
    SetAside,
    /// Too many effects started in the frame.
    Crowd,
    /// Too many emitters wait or go on.
    Emitters,
    /// The places of what matters as much are taken.
    Room,
    Nothing,
}

impl Why {
    const COUNT: usize = Self::Nothing as usize + 1;
    const ALL: [Self; Self::COUNT] = [
        Self::TooFar,
        Self::Off,
        Self::Beside,
        Self::SetAside,
        Self::Crowd,
        Self::Emitters,
        Self::Room,
        Self::Nothing,
    ];

    pub fn words(self) -> &'static str {
        match self {
            Self::TooFar => "started too far",
            Self::Off => "turned off by the player",
            Self::Beside => "one just started beside it (apart)",
            Self::SetAside => "set aside to look at another",
            Self::Crowd => "too many started at once",
            Self::Emitters => "too many emitters at work",
            Self::Room => "no room left",
            Self::Nothing => "nothing to show (its picture, or its block)",
        }
    }
}

/// What an effect came to.
#[derive(Clone, Debug)]
pub(crate) struct Row {
    pub name: String,
    pub matters: Matters,
    pub starts: u64,
    pub born: u64,
    refused: [u64; Why::COUNT],
    born_lately: u32,
    /// Particles that come in a second, of late.
    pub per_s: f32,
    spent: Duration,
    /// How long its particles take to move in a frame, of late: nothing unless it is timed.
    pub a_frame: Duration,
}

impl Row {
    /// How many effects or particles did not come, by why: those there are.
    pub fn refused(&self) -> impl Iterator<Item = (Why, u64)> + '_ {
        let all = Why::ALL.into_iter().zip(self.refused);
        all.filter(|(_, count)| *count > 0)
    }
}

/// The time from a particle to the next, whose row it is given to.
pub(crate) struct Lap {
    since: Instant,
    row: Option<usize>,
}

impl Lap {
    pub fn begin() -> Self {
        Self {
            since: Instant::now(),
            row: None,
        }
    }
}

/// A row for each effect that was to start: at most as many as the packs have.
#[derive(Default, Debug)]
pub(crate) struct Tally {
    rows: Vec<Row>,
    of: BTreeMap<String, usize>,
    /// The time is taken: once for each particle, which is not free.
    pub timed: bool,
    window_s: f32,
    frames: u32,
}

impl Tally {
    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    /// The row of `effect`, one more the first time.
    pub(crate) fn row(&mut self, effect: &Effect) -> usize {
        if let Some(&row) = self.of.get(&effect.name) {
            return row;
        }
        let row = self.rows.len();
        self.of.insert(effect.name.clone(), row);
        self.rows.push(Row {
            name: effect.name.clone(),
            matters: effect.matters,
            starts: 0,
            born: 0,
            refused: [0; Why::COUNT],
            born_lately: 0,
            per_s: 0.0,
            spent: Duration::ZERO,
            a_frame: Duration::ZERO,
        });
        row
    }

    pub(crate) fn starts(&mut self, row: usize) {
        if let Some(row) = self.rows.get_mut(row) {
            row.starts += 1;
        }
    }

    pub(crate) fn born(&mut self, row: usize, count: usize) {
        if let Some(row) = self.rows.get_mut(row) {
            row.born += count as u64;
            row.born_lately = row.born_lately.saturating_add(count as u32);
        }
    }

    pub(crate) fn refuse(&mut self, row: usize, why: Why, count: usize) {
        if let Some(row) = self.rows.get_mut(row) {
            row.refused[why as usize] += count as u64;
        }
    }

    /// Gives the time since the last one to its row; what follows is for `next`.
    pub(crate) fn lap(&mut self, lap: &mut Lap, next: Option<usize>) {
        let now = Instant::now();
        if let Some(row) = lap.row.and_then(|row| self.rows.get_mut(row)) {
            row.spent += now - lap.since;
        }
        *lap = Lap {
            since: now,
            row: next,
        };
    }

    /// A frame of `seconds` begins.
    pub(crate) fn frame(&mut self, seconds: f32) {
        self.window_s += seconds;
        self.frames += 1;
        if self.window_s < WINDOW_S {
            return;
        }
        for row in &mut self.rows {
            row.per_s = row.born_lately as f32 / self.window_s;
            row.a_frame = row.spent / self.frames;
            row.born_lately = 0;
            row.spent = Duration::ZERO;
        }
        (self.window_s, self.frames) = (0.0, 0);
    }
}
