//! What the client sees happen ([`Happened`]): the blocks that were broken, placed, that changed or went
//! elsewhere, and what the players and the creatures do with them: steps, jumps, landings, strikes. Told once a frame; the
//! particles (`crate::particles`) and the sounds (`crate::sounds`) start from the same list. The server
//! sends nothing for any of it.

pub mod blocks;
mod creatures;
pub mod players;

use bevy::prelude::*;
use game_sim::Blocks;

use self::blocks::BlockHappened;
use self::players::PlayerDid;
use crate::schedule::ClientSet;
use crate::terrain::light::BlocksWritten;

/// What happened since the last frame.
#[derive(Resource, Default, Debug)]
pub struct Happened {
    pub blocks: Vec<BlockHappened>,
    /// By players, and by creatures.
    pub players: Vec<PlayerDid>,
}

/// What fills [`Happened`]: what reads it runs after.
#[derive(SystemSet, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Watches;

/// The windowed client's alone.
pub fn plugin(app: &mut App) {
    app.init_resource::<Happened>()
        .init_resource::<BlocksWritten>()
        .init_resource::<crate::particle_options::ParticleSettings>()
        .add_systems(
            Update,
            (
                blocks::watch,
                players::watch
                    // Another player is where this frame draws them.
                    .after(crate::net::players::smoothing::draw_other_players),
                creatures::watch
                    .after(crate::creatures::follow)
                    .run_if(resource_exists::<crate::creatures::Creatures>),
            )
                .chain()
                .in_set(Watches)
                .run_if(resource_exists::<Blocks>)
                .in_set(ClientSet::Scene),
        );
    crate::session::land::reset_with_land::<BlocksWritten>(app);
    crate::session::land::reset_with_land::<Happened>(app);
}
