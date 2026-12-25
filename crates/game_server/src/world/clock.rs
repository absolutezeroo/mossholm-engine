//! The world's clock (step K7, ADR 0052): the game ticks the world has run for since it was made.
//! It is the time what lasts is counted in. Unlike `game_sim::Tick`, which starts again with the
//! server, it goes on from where the world was left; unlike the time of day, it stands still while
//! the world is closed or paused, and by default while nobody plays (`session/presence.rs`), and
//! never jumps.
//!
//! Opened with the world (`open_world_database`), it advances by one with each fixed step
//! ([`AdvanceWorldClock`]) and is saved with everything a tick stores (`save/clock.rs`), so no time
//! read from it and stored is ever ahead of the stored clock. It is the server's alone: nothing
//! sends it.

use bevy::prelude::*;
use game_persistence::{DbClient, DbError, MAX_WORLD_CLOCK};

#[cfg(test)]
mod tests;

/// The world's clock (module doc). Any system may read it; only the fixed step moves it, always
/// forward.
#[derive(Resource, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Default)]
pub struct WorldClock(u64);

impl WorldClock {
    /// The clock of the world `client` serves, as it was last saved: 0 for a world that has none
    /// yet, an error for one that cannot be read, never 0 (every time stored so far would be in
    /// the future). Start-up only: it blocks.
    pub fn saved(client: &mut DbClient) -> Result<Self, DbError> {
        client.world_clock_blocking().map(Self)
    }

    /// The game ticks the world has run for (30 a second, `game_sim::TICK_HZ`), at most
    /// [`MAX_WORLD_CLOCK`].
    pub fn ticks(self) -> u64 {
        self.0
    }

    /// A clock at `ticks`, for the tests that need one far along.
    #[cfg(test)]
    pub(crate) fn at(ticks: u64) -> Self {
        Self(ticks)
    }
}

/// Where the clock advances: in `FixedFirst`, so all a fixed step runs reads that step's time, and
/// all `Update` runs reads the time of the last step of its frame. The sessions put a condition on
/// it: whether time passes in an empty server.
#[derive(SystemSet, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct AdvanceWorldClock;

pub(super) fn plugin(app: &mut App) {
    app.init_resource::<WorldClock>()
        .add_systems(FixedFirst, advance.in_set(AdvanceWorldClock));
}

fn advance(mut clock: ResMut<'_, WorldClock>) {
    clock.0 = clock.0.saturating_add(1).min(MAX_WORLD_CLOCK);
}
