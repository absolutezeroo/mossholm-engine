//! Client lifecycle on the server: a new link may replicate, a connected client goes
//! through the pre-game handshake (`pre_game.rs`: the content announced, the registry
//! snapshot on request, `Ready`), then gets its identity (`identity.rs`), its player (with the
//! movement abilities its rights give, `abilities.rs`, kept in step with them) and its chunk
//! stream; a disconnected client loses its player. The world's time passes while someone plays
//! (`presence.rs`).

mod abilities;
mod assets;
mod cooldowns;
mod identity;
mod ids;
mod join;
mod limits;
mod modes;
mod placement;
mod pre_game;
mod presence;
mod saves;
mod sessions;

use bevy::prelude::*;

use crate::schedule::{ServerSet, Step};

pub(crate) use abilities::{follow_rights, move_abilities};
pub use assets::{ServedAssets, ServedAssetsError};
pub(crate) use cooldowns::{Cooldowns, tell_cooldowns};
pub use identity::{HostLink, LanIdentities, LinkIdentity};
pub use ids::PlayerIds;
pub(crate) use join::Joining;
pub use limits::{
    DEFAULT_MAX_NEW_PLAYERS_PER_HOUR, DEFAULT_MAX_NEW_PLAYERS_PER_HOUR_PER_ADDRESS,
    DEFAULT_PLAYER_LOAD_TIMEOUT_MS, DEFAULT_PRE_GAME_TIMEOUT_MS, DEFAULT_PRE_GAME_VIOLATION_LIMIT,
    DEFAULT_SAVE_INTERVAL_TICKS, JoinLimits, MAX_NEW_PLAYERS_PER_HOUR_PER_ADDRESS_RANGE,
    MAX_NEW_PLAYERS_PER_HOUR_RANGE, PLAYER_LOAD_TIMEOUT_MS_RANGE, PRE_GAME_TIMEOUT_MS_RANGE,
    PRE_GAME_VIOLATION_LIMIT_RANGE, SAVE_INTERVAL_TICKS_RANGE,
};
pub use modes::WorldMode;
pub(crate) use modes::{KeptMode, set_of};
pub use placement::{DEFAULT_MAX_RISE_BLOCKS, MAX_RISE_BLOCKS_RANGE, Placing};
pub(crate) use placement::{Teleported, any_in_world, place_players, posture_at};
pub use pre_game::{
    ContentSnapshot, LinkPhase, PreGameViolations, WorldContentError, insert_world_registry,
};
pub(crate) use presence::time_passes;
pub use saves::LastSaved;
pub(crate) use saves::{GaugeSaves, save_players_on_stop};
pub(crate) use sessions::LinkControls;
pub use sessions::{JoinRefusal, SessionPlayer, Sessions};

pub(crate) fn plugin(app: &mut App) {
    app.register_required_components::<SessionPlayer, Cooldowns>();
    app.register_required_components::<SessionPlayer, modes::KeptMode>();
    app.init_resource::<JoinLimits>()
        .init_resource::<Sessions>()
        .configure_sets(
            FixedFirst,
            crate::world::AdvanceWorldClock.run_if(time_passes),
        )
        .add_observer(pre_game::await_content)
        .add_observer(join::forget_join)
        .add_observer(join::end_session)
        .add_observer(saves::save_on_leave)
        // The tick's player saves ride its commit, as the leave saves recorded this tick do.
        .add_systems(
            PostUpdate,
            saves::save_players_on_interval.before(crate::world::commit_chunk_saves),
        )
        .add_systems(
            crate::schedule::FinalSave,
            saves::save_players_on_stop.before(crate::world::commit_chunk_saves),
        )
        .add_systems(
            Update,
            // Every frame, stopping included (it then only reads): an unread pre-game message
            // is a lightyear `warn` per frame.
            (
                pre_game::run_pre_game,
                assets::send_assets,
                // After its commands (a player spawned this frame is seen), before the joins.
                pre_game::despawn_players_of_quarantined_links,
            )
                .chain()
                .in_set(ServerSet::Join)
                .before(join::forget_players_that_left),
        )
        .add_systems(
            Update,
            (
                join::forget_players_that_left,
                // Its players spawned, before anything reads where they are.
                join::advance_joins.before(placement::place_players),
            )
                .chain()
                .in_set(ServerSet::Join)
                // A chunk acquired this tick (stage `Arrive`) is in the world for its joins.
                .run_if(crate::schedule::running),
        )
        .add_systems(
            Update,
            placement::place_players
                .in_set(ServerSet::Join)
                // The joins of this tick spawned (they come before), its chunks integrated; before anything
                // reads the players' positions (and before the next simulation step).
                .run_if(crate::schedule::running),
        )
        .add_systems(
            Update,
            // After every change of a tick's rights: the spawns (`advance_joins`) and the grants'
            // ends (`end_grants`), both in stage `Join`, and the commands (`dispatch_commands`). `Update` runs
            // after this tick's simulation step, so the next step flies with them, and
            // `PostUpdate` replicates them with this tick.
            // Before the chunks are streamed, generated and unloaded (they read the positions
            // a rescue may move, and the world it reads).
            // The dead that come back are put at the spawn point first, their abilities then worked
            // out with the others'.
            (
                crate::gauges::death::come_back.run_if(crate::schedule::running),
                follow_rights.in_set(Step::FollowRights),
            )
                .chain()
                .in_set(ServerSet::Commands)
                .after(Step::RunCommands),
        );
}
