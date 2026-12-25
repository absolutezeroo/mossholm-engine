//! Which body a player has, from the server to its client (ADR 0055): replicated when it enters the
//! world, and followed when the server changes it.

use game_sim::{Bodies, BodyMotion, BodyState};

use super::conditions::{CLIENT_ID, Held, authoritative, predicted};
use super::edits::Game;
use super::freeze::{corrections, run, walking};

/// A body walking twice as fast as the engine's.
fn fast() -> Bodies {
    let mut body = BodyMotion::DEFAULT;
    body.walk.accel *= 2;
    Bodies::with_players(body)
}

/// The same bodies everywhere, as the content hash makes them.
fn install(game: &mut Game, bodies: &Bodies) {
    game.server.insert_resource(bodies.clone());
    for (app, _) in &mut game.clients {
        app.insert_resource(bodies.clone());
    }
}

/// The bodies client 0 holds: its own player's and the other's.
fn held(game: &mut Game) -> Vec<BodyState> {
    let world = game.clients[0].0.world_mut();
    world.query::<&BodyState>().iter(world).copied().collect()
}

/// The server gives a walking player another body: its client follows after one correction, and
/// both sides walk at the new speed to the same place. Nobody else changes.
#[test]
fn a_body_the_server_changes_costs_one_correction() {
    let bodies = fast();
    let mut game = walking();
    install(&mut game, &bodies);
    run(&mut game, 60);
    assert_eq!(
        held(&mut game),
        [BodyState::default(); 2],
        "both replicated"
    );
    let (before, slow) = (corrections(&game), predicted(&mut game).1);
    assert_eq!(slow, authoritative(&mut game).1);

    let player = game.server_player(CLIENT_ID);
    let mut entity = game.server.world_mut().entity_mut(player);
    entity.insert(bodies.players());
    run(&mut game, 40);
    assert_eq!(corrections(&game).rollbacks, before.rollbacks + 1);
    let mut states = held(&mut game);
    states.sort_by_key(|state| state.body.0);
    assert_eq!(states, [BodyState::default(), bodies.players()]);
    let after = predicted(&mut game).1;
    assert_eq!(after, authoritative(&mut game).1);
    assert!(after.0.z < 3 * slow.0.z / 2, "{after:?} after {slow:?}");

    game.clients[0].0.insert_resource(Held(0));
    run(&mut game, 60);
    assert_eq!(predicted(&mut game), authoritative(&mut game));
}
