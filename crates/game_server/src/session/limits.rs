//! What `server.ron` bounds of a session ([`JoinLimits`]): the wait before `Ready`, the join, the new players
//! and the saves, each with its default and its range.

use bevy::prelude::*;

use crate::session::placement::DEFAULT_MAX_RISE_BLOCKS;
use crate::ticks::ticks_of_ms;

/// Default of `player_load_timeout_ms` in `server.ron`: how long a join may wait for its
/// player's load (and for the confirmation of the player's earlier saves).
pub const DEFAULT_PLAYER_LOAD_TIMEOUT_MS: u32 = 10_000;
/// Range of `player_load_timeout_ms`.
pub const PLAYER_LOAD_TIMEOUT_MS_RANGE: std::ops::RangeInclusive<u32> = 100..=120_000;
/// Default of `max_new_players_per_hour` in `server.ron`: more than a server ever sees, so that
/// only somebody who makes up identities meets it (each leaves rows in the database for good).
pub const DEFAULT_MAX_NEW_PLAYERS_PER_HOUR: u32 = 2_000;
/// Range of `max_new_players_per_hour`.
pub const MAX_NEW_PLAYERS_PER_HOUR_RANGE: std::ops::RangeInclusive<u32> = 1..=1_000_000;

/// Default of `max_new_players_per_hour_per_address`: a household or a classroom behind one address
/// has room, and twenty machines are needed to use up the whole.
pub const DEFAULT_MAX_NEW_PLAYERS_PER_HOUR_PER_ADDRESS: u32 = 100;
/// Range of `max_new_players_per_hour_per_address`.
pub const MAX_NEW_PLAYERS_PER_HOUR_PER_ADDRESS_RANGE: std::ops::RangeInclusive<u32> = 1..=1_000_000;

/// Default of `player_save_interval_ticks` in `server.ron`: 30 s. Rows are tiny; the interval
/// trades only the position lost in a crash, never consistency.
pub const DEFAULT_SAVE_INTERVAL_TICKS: u32 = 900;
/// Range of `player_save_interval_ticks` (1 s to 10 min).
pub const SAVE_INTERVAL_TICKS_RANGE: std::ops::RangeInclusive<u32> = 30..=18_000;

/// Default of `pre_game_timeout_ms` in `server.ron`: how long a connected client may take to
/// answer `Ready` (a snapshot of a few KiB, verified; the cache read later).
pub const DEFAULT_PRE_GAME_TIMEOUT_MS: u32 = 30_000;
/// Range of `pre_game_timeout_ms`.
pub const PRE_GAME_TIMEOUT_MS_RANGE: std::ops::RangeInclusive<u32> = 1_000..=300_000;
/// Default of `pre_game_violation_limit` in `server.ron`: a link is refused at its N-th
/// violation (`PreGameViolations`; 3 are tolerated by default). An honest client has none.
pub const DEFAULT_PRE_GAME_VIOLATION_LIMIT: u32 = 4;
/// Range of `pre_game_violation_limit`.
pub const PRE_GAME_VIOLATION_LIMIT_RANGE: std::ops::RangeInclusive<u32> = 1..=64;

/// How long a join may take, from `server.ron` (`ServerConfig::join_limits`).
#[derive(Resource, Clone, Copy, PartialEq, Eq, Debug)]
pub struct JoinLimits {
    /// Server ticks a join may wait before its login is refused.
    pub load_timeout_ticks: u32,
    /// Blocks a returning player found inside blocks may be lifted (`player_max_rise_blocks`,
    /// `placement.rs`).
    pub max_rise_blocks: u32,
    /// Server ticks between two interval saves of a player (`player_save_interval_ticks`,
    /// `saves.rs`).
    pub save_interval_ticks: u32,
    /// Server ticks a connected client may take to answer `Ready` (`pre_game_timeout_ms`,
    /// `pre_game.rs`).
    pub pre_game_timeout_ticks: u32,
    /// A link is refused at this many violations (`PreGameViolations`,
    /// `pre_game_violation_limit`).
    pub pre_game_violation_limit: u32,
    /// Players created per hour for identities never seen (`max_new_players_per_hour`).
    pub max_new_players_per_hour: u32,
    /// Of those, how many for links from one address, this machine's own not counted
    /// (`max_new_players_per_hour_per_address`).
    pub max_new_players_per_hour_per_address: u32,
}

impl Default for JoinLimits {
    fn default() -> Self {
        Self::from_timeout_ms(DEFAULT_PLAYER_LOAD_TIMEOUT_MS)
    }
}

impl JoinLimits {
    /// The limits of a timeout of `ms` milliseconds, rounded up to whole ticks (at least 1).
    pub fn from_timeout_ms(ms: u32) -> Self {
        Self {
            load_timeout_ticks: ticks_of_ms(ms),
            max_rise_blocks: DEFAULT_MAX_RISE_BLOCKS,
            save_interval_ticks: DEFAULT_SAVE_INTERVAL_TICKS,
            pre_game_timeout_ticks: ticks_of_ms(DEFAULT_PRE_GAME_TIMEOUT_MS),
            pre_game_violation_limit: DEFAULT_PRE_GAME_VIOLATION_LIMIT,
            max_new_players_per_hour: DEFAULT_MAX_NEW_PLAYERS_PER_HOUR,
            max_new_players_per_hour_per_address: DEFAULT_MAX_NEW_PLAYERS_PER_HOUR_PER_ADDRESS,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_load_timeout_is_rounded_up_to_whole_ticks() {
        // 30 ticks per second, 33.3 ms each.
        assert_eq!(JoinLimits::from_timeout_ms(10_000).load_timeout_ticks, 300);
        assert_eq!(JoinLimits::from_timeout_ms(100).load_timeout_ticks, 3);
        assert_eq!(JoinLimits::from_timeout_ms(1).load_timeout_ticks, 1);
        assert_eq!(
            JoinLimits::from_timeout_ms(0).load_timeout_ticks,
            1,
            "at least one tick"
        );
        assert_eq!(
            JoinLimits::default(),
            JoinLimits::from_timeout_ms(DEFAULT_PLAYER_LOAD_TIMEOUT_MS)
        );
    }
}
