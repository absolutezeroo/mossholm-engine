//! The client side of the network: the connection to the server, the world it pushes (chunks)
//! and the player entities it replicates. game_sim runs on the client for prediction only,
//! through game_net's bridges (`NetClientPlugin`).

pub mod connection;
pub mod edits;
mod players;
mod pre_game;

pub use pre_game::{ClientPhase, LocalRegistry};
pub mod view_distance;
mod world_sync;

#[cfg(test)]
mod tests;

use bevy::prelude::*;

pub fn plugin(app: &mut App) {
    app.add_plugins((
        connection::plugin,
        world_sync::plugin,
        players::plugin,
        pre_game::plugin,
        view_distance::plugin,
    ));
}
