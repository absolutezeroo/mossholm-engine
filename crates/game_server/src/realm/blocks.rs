//! [`RealmBlocks`]: the blocks of a realm, and the two systems of the simulation that go through them, which
//! a game with a single world has from `game_sim` itself ([`game_sim::OneWorldPlugin`]).

use bevy::prelude::*;
use game_sim::{
    Blocks, Bodies, MovingPlayer, Tick, VoxelWorld, add_world_systems, fields_are_due, move_player,
};

use super::{Main, MainState as _};

/// The loaded blocks of a realm.
#[derive(Component, Deref, DerefMut, Default, Debug)]
pub struct RealmBlocks(pub VoxelWorld);

/// Before every other plugin that reads the blocks.
pub(crate) fn plugin(app: &mut App) {
    app.init_main::<RealmBlocks>();
    add_world_systems(app, follow_fields, move_players);
}

/// Tells each realm which blocks have a field (ADR 0093), as `game_sim` does for a single world.
fn follow_fields(blocks: Res<'_, Blocks>, mut realms: Query<'_, '_, &mut RealmBlocks>) {
    for mut realm in &mut realms {
        if fields_are_due(&realm, &blocks) {
            realm.follow_fields(&blocks);
        }
    }
}

fn move_players(
    world: Main<'_, '_, RealmBlocks>,
    blocks: Res<'_, Blocks>,
    bodies: Res<'_, Bodies>,
    tick: Res<'_, Tick>,
    mut players: Query<'_, '_, MovingPlayer>,
) {
    for player in &mut players {
        move_player(player, (&world, &blocks, &bodies), *tick);
    }
}
