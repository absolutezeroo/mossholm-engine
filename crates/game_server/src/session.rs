//! Whose the players are: the identity of a link (`identity.rs`), the players of this run (`sessions.rs`), where
//! each is placed (`placement.rs`), what each waits for before it uses items again (`cooldowns.rs`), where it goes back to
//! from another realm (`way.rs`), and whether somebody plays, so that the world's time passes (`presence.rs`). How one enters and is saved is in `joining`,
//! above.

mod cooldowns;
pub(crate) mod identity;
mod ids;
mod limits;
pub(crate) mod placement;
mod presence;
mod sessions;
mod way;

use bevy::prelude::*;

use crate::schedule::ServerSet;

pub(crate) use cooldowns::{Cooldowns, tell_cooldowns};
pub use identity::{HostLink, LanIdentities, LinkIdentity};
pub use ids::PlayerIds;
pub use limits::{
    DEFAULT_MAX_NEW_PLAYERS_PER_HOUR, DEFAULT_MAX_NEW_PLAYERS_PER_HOUR_PER_ADDRESS,
    DEFAULT_PLAYER_LOAD_TIMEOUT_MS, DEFAULT_PRE_GAME_TIMEOUT_MS, DEFAULT_PRE_GAME_VIOLATION_LIMIT,
    DEFAULT_SAVE_INTERVAL_TICKS, JoinLimits, MAX_NEW_PLAYERS_PER_HOUR_PER_ADDRESS_RANGE,
    MAX_NEW_PLAYERS_PER_HOUR_RANGE, PLAYER_LOAD_TIMEOUT_MS_RANGE, PRE_GAME_TIMEOUT_MS_RANGE,
    PRE_GAME_VIOLATION_LIMIT_RANGE, SAVE_INTERVAL_TICKS_RANGE,
};
pub use placement::{DEFAULT_MAX_RISE_BLOCKS, MAX_RISE_BLOCKS_RANGE, Placing};
pub(crate) use placement::{Teleported, any_in_world, place_players, posture_at, put_at};
pub(crate) use presence::time_passes;
pub(crate) use sessions::LinkControls;
pub use sessions::{JoinRefusal, SessionPlayer, Sessions};
pub(crate) use way::{Place, Way};

pub(crate) fn plugin(app: &mut App) {
    app.register_required_components::<SessionPlayer, Cooldowns>();
    app.register_required_components::<SessionPlayer, Way>();
    app.init_resource::<JoinLimits>()
        .init_resource::<Sessions>()
        .configure_sets(
            FixedFirst,
            crate::world::AdvanceWorldClock.run_if(time_passes),
        )
        .add_systems(
            Update,
            placement::place_players
                .in_set(ServerSet::Join)
                // The joins of this tick spawned (they come before), its chunks integrated; before anything
                // reads the players' positions (and before the next simulation step).
                .run_if(crate::schedule::running),
        );
}
