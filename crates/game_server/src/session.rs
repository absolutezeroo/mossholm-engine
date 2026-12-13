//! Client lifecycle on the server: a new link may replicate, a connected client goes
//! through the pre-game handshake (`pre_game.rs`: the content announced, the registry
//! snapshot on request, `Ready`), then gets its identity (`identity.rs`), its player (with the
//! movement abilities its rights give, `abilities.rs`, kept in step with them) and its chunk
//! stream; a disconnected client loses its player.

mod abilities;
mod identity;
mod ids;
mod join;
mod placement;
mod pre_game;
mod saves;

use bevy::prelude::*;

pub(crate) use abilities::{follow_rights, move_abilities};
pub use identity::{HostLink, LanIdentities, LinkIdentity};
pub use ids::PlayerIds;
pub(crate) use join::Joining;
pub use join::ticks_of_ms;
pub use join::{
    DEFAULT_PLAYER_LOAD_TIMEOUT_MS, JoinLimits, JoinRefusal, PLAYER_LOAD_TIMEOUT_MS_RANGE,
    SessionPlayer, Sessions,
};
pub use placement::{DEFAULT_MAX_RISE_BLOCKS, MAX_RISE_BLOCKS_RANGE, Placing};
pub use pre_game::{
    ContentSnapshot, DEFAULT_PRE_GAME_TIMEOUT_MS, DEFAULT_PRE_GAME_VIOLATION_LIMIT, LinkPhase,
    PRE_GAME_TIMEOUT_MS_RANGE, PRE_GAME_VIOLATION_LIMIT_RANGE, PreGameViolations,
    insert_world_registry,
};
pub use saves::{DEFAULT_SAVE_INTERVAL_TICKS, LastSaved, SAVE_INTERVAL_TICKS_RANGE};

pub(crate) fn plugin(app: &mut App) {
    app.init_resource::<JoinLimits>()
        .init_resource::<Sessions>()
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
            crate::shutdown::FinalSave,
            saves::save_players_on_stop.before(crate::world::commit_chunk_saves),
        )
        .add_systems(
            Update,
            // Every frame, stopping included (it then only reads): an unread pre-game message
            // is a lightyear `warn` per frame.
            (
                pre_game::run_pre_game,
                // After its commands (a player spawned this frame is seen), before the joins.
                pre_game::despawn_players_of_refused_links,
            )
                .chain()
                .after(crate::world::collect_generated)
                .before(join::advance_joins),
        )
        .add_systems(
            Update,
            join::advance_joins
                .run_if(crate::shutdown::running)
                // A chunk acquired this tick is in the world for this tick's joins.
                .after(crate::world::collect_generated)
                .before(crate::intents::handle_intents)
                .before(crate::streaming::stream_chunks),
        )
        .add_systems(
            Update,
            placement::place_players
                .run_if(crate::shutdown::running)
                // The joins of this tick spawned, its chunks integrated; before anything reads
                // the players' positions (and before the next simulation step).
                .after(join::advance_joins)
                .before(crate::intents::handle_intents)
                .before(crate::streaming::stream_chunks),
        )
        .add_systems(
            Update,
            // After every change of a tick's rights: the spawns (`advance_joins`), the commands
            // and the grants' ends (`dispatch_commands`, itself after the joins). `Update` runs
            // after this tick's simulation step, so the next step flies with them, and
            // `PostUpdate` replicates them with this tick.
            // Before the chunks are streamed, generated and unloaded (they read the positions
            // a rescue may move, and the world it reads).
            follow_rights
                .after(join::advance_joins)
                .after(crate::commands::dispatch_commands)
                .before(crate::streaming::stream_chunks),
        );
}
