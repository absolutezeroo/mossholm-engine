//! The client side of the network: the connection to the server, the world it pushes (chunks)
//! and the player entities it replicates. game_sim runs on the client for prediction only,
//! through game_net's bridges (`NetClientPlugin`).

pub mod connection;
pub mod discovery;
pub mod edits;
pub mod invitation;
mod players;
mod pre_game;

pub use pre_game::ClientPhase;
pub mod view_distance;
mod world_sync;

#[cfg(test)]
mod tests;

use bevy::prelude::*;

pub fn plugin(app: &mut App) {
    // A session's world state (ADR 0028, step M0-2).
    crate::session::reset_on_leave::<world_sync::WorldInbox>(app);
    crate::session::reset_on_leave::<world_sync::ChunkRevisions>(app);
    crate::session::reset_on_leave::<edits::PredictedEdits>(app);
    crate::session::reset_on_leave::<view_distance::GrantedViewDistance>(app);
    app.add_plugins((
        connection::plugin,
        world_sync::plugin,
        players::plugin,
        pre_game::plugin,
        view_distance::plugin,
    ));
}
