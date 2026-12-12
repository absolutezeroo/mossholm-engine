//! Step M0-2 (ADR 0028): leaving a session and joining again in the same client app, against
//! the real server.

use bevy::prelude::*;
use game_sim::{Blocks, SimPos, VoxelWorld};
use lightyear::prelude::client::Client;

use super::edits::Game;
use super::harness::MAX_STEPS;
use crate::terrain::chunks::{ChunkEntities, TerrainChunk};
use crate::{AppState, ClientPhase, LeaveSession};

fn app_state(app: &App) -> AppState {
    *app.world().resource::<State<AppState>>().get()
}

/// The server's players (each with its `SessionPlayer`).
fn server_players(game: &mut Game) -> usize {
    count::<With<game_server::SessionPlayer>>(&mut game.server)
}

fn count<F: bevy::ecs::query::QueryFilter>(app: &mut App) -> usize {
    let world = app.world_mut();
    world.query_filtered::<Entity, F>().iter(world).count()
}

/// A client leaves: every piece of its session is gone (the client entity, the server's
/// registry, the world, chunk meshes, replicated players), the server drops its player; then
/// the same app joins again with a new client entity and plays: chunks and its player come
/// back. The rejoin is accepted at once (the old link's disconnect reached the server first).
#[test]
fn a_client_leaves_then_joins_again_in_the_same_app() {
    let mut game = Game::new();
    // Meshing is asynchronous: wait for the first meshed chunks (asserting them at once after
    // the connection failed when the mesh tasks were slower, `docs/PITFALLS.md` section 6).
    game.step_until(|game| game.clients[0].0.world().resource::<ChunkEntities>().len() > 0);
    assert!(
        count::<With<TerrainChunk>>(&mut game.clients[0].0) > 0,
        "meshed chunks"
    );
    game.clients[0].0.world_mut().trigger(LeaveSession);
    game.step_until(|game| app_state(&game.clients[0].0) == AppState::Title);
    // The server hears of the departure well before netcode's 3 s timeout (90 steps). On this
    // in-memory link it would also learn it from the channel closing with the client entity;
    // over UDP only the disconnect packets tell it, hence the frames `session` waits before
    // despawning the entity (not observable here).
    for _ in 0..30 {
        if server_players(&mut game) == 1 {
            break;
        }
        game.step();
    }
    assert_eq!(
        server_players(&mut game),
        1,
        "the left client's player is gone"
    );

    let app = &mut game.clients[0].0;
    assert_eq!(count::<With<Client>>(app), 0, "the old client entity");
    // Asked for: no notice on the title (a lost session has one).
    assert!(!app.world().contains_resource::<crate::MenuNotice>());
    assert!(!app.world().contains_resource::<Blocks>());
    assert!(app.world().get_resource::<State<ClientPhase>>().is_none());
    assert_eq!(app.world().resource::<VoxelWorld>().len(), 0);
    assert_eq!(app.world().resource::<ChunkEntities>().len(), 0);
    assert_eq!(count::<With<TerrainChunk>>(app), 0);
    assert_eq!(count::<With<SimPos>>(app), 0, "replicated players");

    game.rejoin(0, 1, 6301);
    game.step_until(|game| {
        let app = &game.clients[0].0;
        app.world()
            .get_resource::<State<ClientPhase>>()
            .is_some_and(|phase| *phase.get() == ClientPhase::InGame)
            && !app.world().resource::<VoxelWorld>().is_empty()
    });
    for _ in 0..MAX_STEPS {
        if server_players(&mut game) == 2 {
            break;
        }
        game.step();
    }
    assert_eq!(server_players(&mut game), 2, "joined again");
}
