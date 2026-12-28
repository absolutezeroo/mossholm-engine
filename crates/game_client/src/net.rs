//! The client side of the network: the connection to the server, the world it pushes (chunks)
//! and the player entities it replicates. game_sim runs on the client for prediction only,
//! through game_net's bridges (`NetClientPlugin`).

pub mod appearance;
pub mod connection;
mod creatures;
pub(crate) mod death;
pub mod discovery;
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
pub(crate) use server_files::apply::{ServerFiles, SessionPictures};
pub mod view_distance;
mod world_sync;

pub use world_sync::ChunkRevisions;
pub use world_sync::WorldInbox;
pub(crate) use world_sync::{
    BreaksTold, LyingTold, ParticlesTold, SoundsTold, apply_world_messages,
};

#[cfg(test)]
mod tests;

use bevy::prelude::*;

pub fn plugin(app: &mut App) {
    // A session's world state (ADR 0028).
    crate::session::reset_on_leave::<world_sync::WorldInbox>(app);
    crate::session::reset_on_leave::<world_sync::ChunkRevisions>(app);
    crate::session::reset_on_leave::<crate::skies::biomes::BiomeMaps>(app);
    crate::session::reset_on_leave::<crate::skies::cover::SkyAbove>(app);
    crate::session::reset_on_leave::<edits::PredictedEdits>(app);
    crate::session::reset_on_leave::<view_distance::GrantedViewDistance>(app);
    crate::session::reset_on_leave::<view_distance::ViewLimit>(app);
    // The block inspector's edits: emptied, its capacity kept.
    app.init_resource::<edit_trace::EditTrace>()
        .add_systems(
            OnExit(crate::app_state::AppState::Session),
            (
                edit_trace::clear_edit_trace,
                // A session's decisions never reach the next one's edits (their `seq`s start
                // again at 0): the `game` binary inserts a new feed with each session.
                |mut commands: Commands<'_, '_>| {
                    commands.remove_resource::<crate::debug::edit_decisions::EditDecisionFeed>();
                    commands.remove_resource::<crate::debug::block_reports::BlockReports>();
                },
            )
                .in_set(crate::session::SessionReset),
        )
        // Single player: the integrated server's decisions on the host's edits, whose feed the
        // `game` binary inserts with each session.
        .add_systems(
            PreUpdate,
            crate::debug::edit_decisions::read_edit_decisions
                .run_if(resource_exists::<crate::debug::edit_decisions::EditDecisionFeed>),
        )
        // And what it says of the block aimed at.
        .add_systems(
            Update,
            crate::debug::block_reports::ask_about_the_target
                .in_set(crate::schedule::ClientSet::Receive)
                .run_if(resource_exists::<crate::debug::block_reports::BlockReports>),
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
