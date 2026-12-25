//! How long a join may take: the setting `player_load_timeout_ms`, its range, and milliseconds in
//! server ticks.

use bevy::prelude::*;
use game_sim::TICK_HZ;

use crate::session::placement::DEFAULT_MAX_RISE_BLOCKS;
use crate::session::saves::DEFAULT_SAVE_INTERVAL_TICKS;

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
    /// `pre_game.rs`, step N8-4).
    pub pre_game_timeout_ticks: u32,
    /// A link is refused at this many violations ([`PreGameViolations`],
    /// `pre_game_violation_limit`).
    ///
    /// [`PreGameViolations`]: crate::session::PreGameViolations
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
            pre_game_timeout_ticks: ticks_of_ms(
                crate::session::pre_game::DEFAULT_PRE_GAME_TIMEOUT_MS,
            ),
            pre_game_violation_limit: crate::session::pre_game::DEFAULT_PRE_GAME_VIOLATION_LIMIT,
            max_new_players_per_hour: DEFAULT_MAX_NEW_PLAYERS_PER_HOUR,
            max_new_players_per_hour_per_address: DEFAULT_MAX_NEW_PLAYERS_PER_HOUR_PER_ADDRESS,
        }
    }
}

/// `ms` milliseconds in whole server ticks, rounded up (at least 1).
pub fn ticks_of_ms(ms: u32) -> u32 {
    // From the exact rate, not `TICK_DURATION` (truncated to the nanosecond, it would make
    // 10 s last 300.000003 ticks, rounded up to 301).
    let ticks = (u64::from(ms) * u64::from(TICK_HZ)).div_ceil(1_000).max(1);
    u32::try_from(ticks).unwrap_or(u32::MAX)
}
