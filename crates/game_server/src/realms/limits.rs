//! How many realms there may be beside the main one, what they may hold, and how long one stays open for nobody.

use std::fmt;
use std::ops::RangeInclusive;

use bevy::prelude::Resource;
use game_content::modes::RuleSet;
use game_content::pack::is_valid_pack_id;
use game_sim::TICK_HZ;
use serde::{Deserialize, Serialize};

use crate::ticks::ticks_of_ms;

/// Default seconds a realm stays open once nobody is in it nor asks for it: who goes out and back finds it.
pub(crate) const DEFAULT_REALM_IDLE_SECS: u32 = 60;
pub(crate) const REALM_IDLE_SECS_RANGE: RangeInclusive<u32> = 5..=86_400;
/// Default realms open at once, those on their way counted. At 0 none opens.
pub(crate) const DEFAULT_REALMS_OPEN_MOST: u32 = 64;
pub(crate) const REALMS_OPEN_MOST_RANGE: RangeInclusive<u32> = 0..=1024;
/// Default realms on their way at once: each has its generator made on the threads that make the players' chunks.
pub(crate) const DEFAULT_REALMS_OPENING_AT_ONCE: u32 = 2;
pub(crate) const REALMS_OPENING_AT_ONCE_RANGE: RangeInclusive<u32> = 1..=16;
/// Default MiB of loaded chunks past which no other realm opens: what fourteen players far apart are shown.
pub(crate) const DEFAULT_REALM_MEMORY_MIB: u32 = 512;
pub(crate) const REALM_MEMORY_MIB_RANGE: RangeInclusive<u32> = 16..=65_536;
/// Default milliseconds before the scripts send a player they sent to another realm once more: two of them that send it to and fro
/// would have the land shown again at each tick.
pub(crate) const DEFAULT_REALM_PASSAGE_COOLDOWN_MS: u32 = 1000;
pub(crate) const REALM_PASSAGE_COOLDOWN_MS_RANGE: RangeInclusive<u32> = 100..=60_000;
/// Default realms made on demand in an hour, by all the packs and by one: each is a land to make and rows to take out again.
pub(crate) const DEFAULT_REALMS_MADE_PER_HOUR: u32 = 600;
pub(crate) const DEFAULT_PACK_REALMS_MADE_PER_HOUR: u32 = 300;
/// Default realms that one player has made in an hour, by going into blocks: who goes in and out does not use up what the others may have.
pub(crate) const DEFAULT_PLAYER_REALMS_MADE_PER_HOUR: u32 = 30;
pub(crate) const REALMS_MADE_PER_HOUR_RANGE: RangeInclusive<u32> = 0..=100_000;
/// What a loaded chunk weighs on the server, in KiB: the most that was measured (`perf/budgets.json`).
const CHUNK_KIB: u32 = 15;
/// How long before one that the database did not answer for is tried again: a few seconds, as its chunks are.
pub(super) const TRIED_AGAIN_TICKS: u32 = 5 * TICK_HZ;

/// The bounds on the realms beside the main one.
#[derive(Resource, Clone, Copy, PartialEq, Eq, Debug)]
pub struct RealmLimits {
    pub idle_ticks: u32,
    pub open_most: usize,
    /// Never more than a quarter of the threads that generate, one at least ([`Self::opening_on`]).
    pub opening_at_once: usize,
    /// The chunks loaded in all of them past which no other opens. Who is in one is never refused its land.
    pub chunks_most: usize,
    /// What no realm may change of what a player may do: one that does never opens.
    pub modes_never: RuleSet,
    /// How long after a script or a block sent a player to another realm one may again.
    pub passage_cooldown_ticks: u32,
    /// How many realms may be made on demand within an hour, by all the packs and by each. One that is there already opens whatever
    /// these say.
    pub made_per_hour: usize,
    pub made_per_hour_by_pack: usize,
    /// And for each player who has some made by a block.
    pub made_per_hour_by_player: usize,
    /// Whether a realm may destroy what players brought there as it ends: one that would never opens where it may not.
    pub may_destroy: bool,
}

/// The setting `realm_modes_never`: rules, by the names a mode's file has for them.
#[derive(Clone, PartialEq, Eq, Default, Debug, Serialize, Deserialize)]
#[serde(transparent)]
pub struct NeverLent(Vec<String>);

impl NeverLent {
    /// Those, or the first name that is no rule's.
    pub(crate) fn rules(&self) -> Result<RuleSet, &str> {
        (self.0.iter()).try_fold(RuleSet::NONE, |all, name| {
            all.and(name).ok_or(name.as_str())
        })
    }
}

impl fmt::Display for NeverLent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "[{}]", self.0.join(", "))
    }
}

/// The setting `realm_guards`: the packs, by id, without which no realm opens.
#[derive(Resource, Clone, PartialEq, Eq, Default, Debug, Serialize, Deserialize)]
#[serde(transparent)]
pub struct RealmGuards(pub(crate) Vec<String>);

impl RealmGuards {
    /// The first that is no id of a pack.
    pub(crate) fn wrong(&self) -> Option<&str> {
        let wrong = self.0.iter().find(|id| !is_valid_pack_id(id));
        wrong.map(String::as_str)
    }
}

impl fmt::Display for RealmGuards {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "[{}]", self.0.join(", "))
    }
}

impl RealmLimits {
    /// Those of the settings `realm_idle_secs`, `realms_open_most`, `realms_opening_at_once` and `realm_memory_mib`. Any rule may
    /// be lent.
    pub(crate) fn of(idle_secs: u32, (open, opening): (u32, u32), memory_mib: u32) -> Self {
        // Far below what a `usize` holds: their ranges say so.
        let size = |count: u32| usize::try_from(count).unwrap_or(usize::MAX);
        Self {
            idle_ticks: idle_secs.saturating_mul(TICK_HZ),
            open_most: size(open),
            opening_at_once: size(opening),
            chunks_most: size(memory_mib.saturating_mul(1024) / CHUNK_KIB),
            modes_never: RuleSet::NONE,
            passage_cooldown_ticks: ticks_of_ms(DEFAULT_REALM_PASSAGE_COOLDOWN_MS),
            made_per_hour: size(DEFAULT_REALMS_MADE_PER_HOUR),
            made_per_hour_by_pack: size(DEFAULT_PACK_REALMS_MADE_PER_HOUR),
            made_per_hour_by_player: size(DEFAULT_PLAYER_REALMS_MADE_PER_HOUR),
            may_destroy: true,
        }
    }

    /// These, `all`, `by_pack` and `by_player` being the settings `realms_made_per_hour`, `pack_realms_made_per_hour` and
    /// `player_realms_made_per_hour`, and `may_destroy` `realm_may_destroy_items`.
    #[must_use]
    pub(crate) fn making(
        self,
        (all, by_pack, by_player): (u32, u32, u32),
        may_destroy: bool,
    ) -> Self {
        let size = |count: u32| usize::try_from(count).unwrap_or(usize::MAX);
        Self {
            made_per_hour: size(all),
            made_per_hour_by_pack: size(by_pack),
            made_per_hour_by_player: size(by_player),
            may_destroy,
            ..self
        }
    }

    /// How many may be on their way at once where `threads` generate.
    pub(super) fn opening_on(&self, threads: usize) -> usize {
        self.opening_at_once.min((threads / 4).max(1))
    }
}

impl Default for RealmLimits {
    fn default() -> Self {
        Self::of(
            DEFAULT_REALM_IDLE_SECS,
            (DEFAULT_REALMS_OPEN_MOST, DEFAULT_REALMS_OPENING_AT_ONCE),
            DEFAULT_REALM_MEMORY_MIB,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The chunks that the players wait for are never behind realms on all the threads.
    #[test]
    fn openings_leave_the_threads_to_the_land() {
        let limits = RealmLimits {
            opening_at_once: 4,
            ..RealmLimits::default()
        };
        assert_eq!(
            [1, 4, 8, 12, 64].map(|threads| limits.opening_on(threads)),
            [1, 1, 2, 3, 4]
        );
    }

    #[test]
    fn memory_is_counted_in_chunks() {
        let limits = RealmLimits::of(60, (0, 1), 15);
        assert_eq!(limits.chunks_most, 1024);
        assert_eq!((limits.idle_ticks, limits.open_most), (60 * TICK_HZ, 0));
    }
}
