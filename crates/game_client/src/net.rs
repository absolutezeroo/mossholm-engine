//! The client side of the network: the connection to the server, the world it pushes (chunks)
//! and the player entities it replicates. game_sim runs on the client for prediction only,
//! through game_net's bridges (`NetClientPlugin`).

pub mod appearance;
pub mod command_answers;
pub mod connection;
mod creatures;
pub(crate) mod death;
pub mod discovery;
pub mod edit_decisions;
pub mod edit_trace;
pub mod edits;
pub(crate) mod emotes;
pub mod far_view;
mod hand;
pub mod inventory;
pub mod invitation;
pub mod players;
mod pre_game;
mod server_files;
pub(crate) mod silence;

pub(crate) use creatures::{CreaturesTake, CreaturesTold};
pub use pre_game::ClientPhase;
pub(crate) use pre_game::Downloading;
pub(crate) use pre_game::ServerPacks;
pub mod view_distance;
mod world_sync;

pub(crate) use pre_game::{FilesReady, end_for_files};
pub(crate) use server_files::{ServerFiles, SessionFolder};

pub use world_sync::ChunkRevisions;
pub use world_sync::WorldInbox;
pub(crate) use world_sync::{BreaksTold, FlightsTold, LyingTold, ParticlesTold, SoundsTold};

#[cfg(test)]
mod tests;

use bevy::prelude::*;

pub fn plugin(app: &mut App) {
    // A session's world state (ADR 0028), most of it of the land shown (ADR 0109).
    crate::session::land::forget_with_land(app, world_sync::WorldInbox::leave_land);
    crate::session::land::reset_with_land::<world_sync::ChunkRevisions>(app);
    crate::session::land::reset_with_land::<crate::skies::biomes::BiomeMaps>(app);
    crate::session::land::reset_with_land::<crate::skies::cover::SkyAbove>(app);
    crate::session::land::forget_with_land(app, edits::PredictedEdits::leave_land);
    crate::session::reset_on_leave::<view_distance::GrantedViewDistance>(app);
    crate::session::reset_on_leave::<view_distance::ViewLimit>(app);
    // The block inspector's edits: emptied, its capacity kept.
    app.init_resource::<edit_trace::EditTrace>()
        .add_systems(crate::session::land::LeaveLand, edit_trace::clear_edit_trace)
        .add_systems(
            OnExit(crate::app_state::AppState::Session),
            (
                edit_trace::clear_edit_trace,
                // A session's decisions never reach the next one's edits (their `seq`s start
                // again at 0): the `game` binary inserts a new feed with each session.
                |mut commands: Commands<'_, '_>| {
                    commands.remove_resource::<crate::net::edit_decisions::EditDecisionFeed>();
                },
            )
                .in_set(crate::session::SessionReset),
        )
        // Single player: the integrated server's decisions on the host's edits, whose feed the
        // `game` binary inserts with each session.
        .add_systems(
            PreUpdate,
            crate::net::edit_decisions::read_edit_decisions
                .run_if(resource_exists::<crate::net::edit_decisions::EditDecisionFeed>),
        );
    app.add_plugins((
        connection::plugin,
        world_sync::plugin,
        creatures::plugin,
        players::plugin,
        pre_game::plugin,
        silence::plugin,
        view_distance::plugin,
        far_view::plugin,
        appearance::plugin,
        hand::plugin,
        death::plugin,
        emotes::plugin,
        inventory::plugin,
    ));
}
