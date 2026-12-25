//! Can the world stand still between an agent's calls (step F1 of
//! `docs/specs/ai-control-and-bots.md`)? Client and server read **one** clock: frozen, both
//! keep updating while it stands still, so the debug channel would still answer; a step moves
//! it by one tick for both.
//!
//! This is another design than freezing the server's tick alone, which the client's estimate of
//! that tick (it advances with `Time<Real>`) would run away from. lightyear also reads the wall
//! clock in places (round trips), which no manual clock stops: hence real waiting here.

use std::time::Duration;

use bevy::prelude::*;
use game_net::WriteMoveInput;
use game_protocol::{Edit, MoveInput};
use game_sim::{SimPos, SimVel, Tick};
use game_voxel::{BlockId, BlockPos, SUB_BLOCK_UNITS, SubBlockPos};
use lightyear::prelude::client::LocalTimelineSync;
use lightyear::prelude::{Connected, LocalTimelineShift, PredictionMetrics};

use super::conditions::{CLIENT_ID, Held, authoritative, predicted, write_held};
use super::edits::Game;

/// Jumps of client 0's timeline ([`LocalTimelineShift`]), since [`walking`].
#[derive(Resource, Default)]
struct Shifts(u32);

/// What lightyear had to do on client 0 to follow the server.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Corrections {
    shifts: u32,
    pub(super) rollbacks: u32,
    /// Ticks simulated again, over all the rollbacks.
    rollback_ticks: u32,
}

pub(super) fn corrections(game: &Game) -> Corrections {
    let world = game.clients[0].0.world();
    let metrics = world.resource::<PredictionMetrics>();
    Corrections {
        shifts: world.resource::<Shifts>().0,
        rollbacks: metrics.rollbacks,
        rollback_ticks: metrics.rollback_ticks,
    }
}

fn server_tick(game: &Game) -> u32 {
    game.server.world().resource::<Tick>().0
}

fn client_tick(game: &Game) -> u32 {
    game.clients[0].0.world().resource::<Tick>().0
}

/// How many ticks client 0 runs ahead of the server.
fn lead(game: &Game) -> i64 {
    i64::from(client_tick(game)) - i64::from(server_tick(game))
}

fn assert_connected(game: &Game) {
    let (app, client) = &game.clients[0];
    assert!(app.world().get::<Connected>(*client).is_some(), "connected");
    assert!(app.world().resource::<LocalTimelineSync>().is_synced());
}

/// Two clients in a running game, client 0 walking, its corrections counted.
pub(super) fn walking() -> Game {
    let mut game = Game::new();
    game.clients[0]
        .0
        .init_resource::<Shifts>()
        .insert_resource(Held(MoveInput::FORWARD))
        .add_systems(FixedPreUpdate, write_held.in_set(WriteMoveInput))
        .add_observer(
            |_: On<'_, '_, LocalTimelineShift>, mut shifts: ResMut<'_, Shifts>| {
                shifts.0 += 1;
            },
        );
    game
}

/// Steps the game and gives the least and greatest lead seen.
pub(super) fn run(game: &mut Game, steps: usize) -> (i64, i64) {
    let mut range = (i64::MAX, i64::MIN);
    for _ in 0..steps {
        game.step();
        let lead = lead(game);
        range = (range.0.min(lead), range.1.max(lead));
    }
    range
}

/// Everything of the world that must stand still: both ticks, and where client 0's player is
/// on both sides.
type Still = (u32, u32, (SimPos, SimVel), (SimPos, SimVel));

fn still(game: &mut Game) -> Still {
    (
        server_tick(game),
        client_tick(game),
        predicted(game),
        authoritative(game),
    )
}

/// Freezes a walking player for `wall` of real time over `updates` updates, then goes on.
fn freeze_and_resume(wall: Duration, updates: u32) {
    let mut game = walking();
    let before = run(&mut game, 120);
    let corrected = corrections(&game);

    let frozen = still(&mut game);
    assert_ne!(frozen.2.1, SimVel::default(), "it walks");
    for update in 0..updates {
        game.update_frozen();
        assert_eq!(still(&mut game), frozen, "update {update}");
        std::thread::sleep(wall / updates);
    }
    assert_connected(&game);

    let after = run(&mut game, 300);
    assert_connected(&game);
    let now = corrections(&game);
    println!("lead before {before:?}, after {after:?}; {corrected:?}, then {now:?}");
    assert_eq!(server_tick(&game), frozen.0 + 300, "no tick lost or added");
    assert_eq!(now, corrected, "nothing to correct");
    assert!(
        after.0 >= before.0 - 1 && after.1 <= before.1 + 1,
        "the client's lead was {before:?}, it is {after:?}"
    );

    // Still one world: it walked on, and at rest both sides agree.
    assert_ne!(authoritative(&mut game).0, frozen.3.0);
    game.clients[0].0.insert_resource(Held(0));
    run(&mut game, 60);
    assert_eq!(predicted(&mut game), authoritative(&mut game));
}

#[test]
fn a_frozen_world_stands_still_and_goes_on_as_before() {
    freeze_and_resume(Duration::from_secs(2), 120);
}

/// The same past every network time-out, at a game's frame rate.
#[test]
#[ignore = "long: over a minute; run it after a change of lightyear or of the shared clock"]
fn a_minute_long_freeze_changes_nothing() {
    freeze_and_resume(Duration::from_secs(65), 65 * 60);
}

#[test]
fn a_step_is_exactly_one_server_tick() {
    let mut game = walking();
    run(&mut game, 60);
    let (start, corrected) = (server_tick(&game), corrections(&game));
    for step in 1..=40 {
        for _ in 0..10 {
            game.update_frozen();
        }
        game.step();
        assert_eq!(server_tick(&game), start + step);
    }
    assert_connected(&game);
    assert_eq!(corrections(&game), corrected);
}

/// An edit belongs to a tick (ADR 0070): one made while frozen shows on its client at once, so an
/// agent sees its block change without letting time pass; the server applies it as soon as it has
/// simulated the tick its client was at, and answers once.
#[test]
fn an_edit_made_while_frozen_shows_at_once_and_is_applied_at_its_tick() {
    let near = BlockPos::new(2, 0, 0);
    let mut game = walking();
    game.clients[0].0.insert_resource(Held(0));
    run(&mut game, 60);
    let tick = server_tick(&game);
    game.edit(0, Edit::Break { block: near });
    for _ in 0..10 {
        game.update_frozen();
    }
    assert_eq!(server_tick(&game), tick);
    assert_eq!(
        Game::block(&game.clients[0].0, near),
        Some(BlockId::AIR),
        "shown while frozen"
    );
    assert_eq!(game.pending(0), 1);
    assert_ne!(Game::block(&game.server, near), Some(BlockId::AIR));
    let made_at = client_tick(&game);
    while server_tick(&game) < made_at {
        assert_ne!(Game::block(&game.server, near), Some(BlockId::AIR));
        game.step();
    }
    assert_eq!(Game::block(&game.server, near), Some(BlockId::AIR));
    run(&mut game, 30);
    assert_eq!(game.pending(0), 0, "answered");
    for app in [&game.server, &game.clients[0].0, &game.clients[1].0] {
        assert_eq!(Game::block(app, near), Some(BlockId::AIR));
    }
    assert_connected(&game);
}

/// The corrections the tests above do not see are seen when there are some: a player the
/// server moves is rolled back.
#[test]
fn a_correction_is_counted() {
    let mut game = walking();
    run(&mut game, 60);
    let before = corrections(&game);
    let feet = authoritative(&mut game).0.0;
    game.teleport(
        CLIENT_ID,
        SubBlockPos::new(feet.x + 3 * SUB_BLOCK_UNITS, feet.y, feet.z),
    );
    run(&mut game, 20);
    let after = corrections(&game);
    println!("{before:?}, then {after:?}");
    assert!(after.rollbacks > before.rollbacks);
}

/// Why one clock: with the server's tick alone standing still for three seconds, the client's
/// clock runs away from it, and the client must jump back.
#[test]
fn a_server_frozen_alone_makes_the_client_jump() {
    let mut game = walking();
    run(&mut game, 60);
    let before = corrections(&game);
    let tick = server_tick(&game);
    for _ in 0..90 {
        game.step_clients_only();
    }
    assert_eq!(server_tick(&game), tick);
    let away = lead(&game);
    run(&mut game, 120);
    let after = corrections(&game);
    println!(
        "lead {away} after the freeze, {} at the end; {before:?}, then {after:?}",
        lead(&game)
    );
    assert!(after.shifts > before.shifts);
}
