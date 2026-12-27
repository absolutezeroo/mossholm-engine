//! What was to be heard and is not, and why ([`Unheard`]): for whoever writes the sounds of a pack, and
//! wonders where one is gone. With it, the sounds that the server told of and that the client had started by
//! itself ([`Unheard::twice`]): a rule that starts what the block's own look already does.

use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;

use bevy::prelude::*;
use game_content::sounds::Sound;

use super::{Play, beside};

/// How many of the last ones are kept, by name.
const KEPT: usize = 64;
/// A sound told by the server and one started here this near in time are the same event: the server's comes
/// a journey later.
const TWICE_S: f64 = 1.0;
/// The most started of late that are looked through for it.
const LATELY: usize = 128;

/// Why a sound is not heard, or no longer is.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub enum Why {
    /// The player shut it off, or everything.
    Shut,
    TooFar,
    /// The same has just started beside it.
    Same,
    /// Nothing is left of it where the ear is.
    Nothing,
    /// As many as there may be are heard, all louder.
    Faintest,
    /// It was heard, until a louder one, or one that warns, took its place.
    GaveWay,
    /// It was heard, until as many of the same as there may be (`at_once`) started after it.
    AtOnce,
    /// Its recording was not read in time.
    Unread,
    /// Its recording does not read.
    Broken,
    /// More started in one frame than are looked at.
    Crowded,
}

impl Why {
    /// In a few words, for the tools.
    #[must_use]
    pub const fn words(self) -> &'static str {
        match self {
            Self::Shut => "shut off by the player",
            Self::TooFar => "too far",
            Self::Same => "the same just started",
            Self::Nothing => "nothing left of it",
            Self::Faintest => "fainter than all the others",
            Self::GaveWay => "gave way to a louder one or a warning",
            Self::AtOnce => "gave way to the same (at_once)",
            Self::Unread => "not read in time",
            Self::Broken => "its recording does not read",
            Self::Crowded => "too many in one frame",
        }
    }
}

/// One that is not heard.
#[derive(Clone, Debug)]
pub struct Missed {
    pub sound: Arc<Sound>,
    pub at: Option<Vec3>,
    pub why: Why,
    /// When, in the seconds of [`Voices::now_s`](super::Voices::now_s).
    pub when_s: f64,
}

/// One started of late.
struct Asked {
    sound: Arc<Sound>,
    at: Option<Vec3>,
    from_server: bool,
    when_s: f64,
}

/// Since the world was entered.
#[derive(Default)]
pub struct Unheard {
    last: VecDeque<Missed>,
    counts: BTreeMap<Why, u64>,
    /// How many that warn were lost for want of room.
    warnings: u64,
    /// Those told to go on that do not, this frame: they are asked for again at each.
    going: Vec<Missed>,
    asked: VecDeque<Asked>,
    twice: u64,
    last_twice: Option<Arc<Sound>>,
}

impl Unheard {
    pub(super) fn add(&mut self, sound: &Arc<Sound>, at: Option<Vec3>, why: Why, now: f64) {
        self.count(why, 1);
        self.warnings += u64::from(sound.warns && matches!(why, Why::Faintest | Why::GaveWay));
        if self.last.len() >= KEPT {
            self.last.pop_front();
        }
        self.last.push_back(Missed {
            sound: Arc::clone(sound),
            at,
            why,
            when_s: now,
        });
    }

    pub(super) fn count(&mut self, why: Why, times: usize) {
        if times > 0 {
            *self.counts.entry(why).or_default() += times as u64;
        }
    }

    /// One told to go on is not heard in this frame.
    pub(super) fn add_going(&mut self, sound: &Arc<Sound>, at: Option<Vec3>, why: Why, now: f64) {
        self.going.push(Missed {
            sound: Arc::clone(sound),
            at,
            why,
            when_s: now,
        });
    }

    pub(super) fn begin_frame(&mut self) {
        self.going.clear();
    }

    /// Notes that `play` is asked for, and whether the other side has just started the same beside it.
    pub(super) fn ask(&mut self, play: &Play, now: f64) {
        while (self.asked.front()).is_some_and(|one| now - one.when_s > TWICE_S) {
            self.asked.pop_front();
        }
        let other = self.asked.iter().position(|one| {
            one.from_server != play.from_server
                && one.sound.name == play.sound.name
                && beside(one.at, play.at)
        });
        if let Some(other) = other {
            // Each is the other of one alone.
            self.asked.remove(other);
            self.twice += 1;
            self.last_twice = Some(Arc::clone(&play.sound));
            return;
        }
        if self.asked.len() >= LATELY {
            self.asked.pop_front();
        }
        self.asked.push_back(Asked {
            sound: Arc::clone(&play.sound),
            at: play.at,
            from_server: play.from_server,
            when_s: now,
        });
    }

    /// The last ones, the latest first.
    pub fn last(&self) -> impl Iterator<Item = &Missed> {
        self.last.iter().rev()
    }

    /// Those told to go on that are not heard now.
    pub fn going(&self) -> &[Missed] {
        &self.going
    }

    /// How many there were, by why.
    pub fn counts(&self) -> impl Iterator<Item = (Why, u64)> {
        self.counts.iter().map(|(&why, &count)| (why, count))
    }

    /// How many of those that warn were lost for want of room: with any, `most` is too low, or too many sounds
    /// say that they warn.
    pub fn warnings(&self) -> u64 {
        self.warnings
    }

    /// How many sounds the server told of and the client started too, and the last of them.
    pub fn twice(&self) -> (u64, Option<&str>) {
        let last = self.last_twice.as_ref();
        (self.twice, last.map(|sound| sound.name.as_str()))
    }
}
