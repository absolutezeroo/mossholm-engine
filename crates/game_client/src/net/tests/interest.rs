//! Player interest management (ADR 0032) end to end, in one process (the [`Game`] harness:
//! the real server and real clients over crossbeam, manual time): a far player is never
//! received, a border band keeps its state, a player joining far away is never sent to far
//! clients, not even for one tick, and each client keeps its own player throughout.

use bevy::prelude::*;
use game_server::{MainState as _, PlayerInterest, PlayerInterestLimits};
use game_sim::SimPos;
use game_voxel::{SUB_BLOCK_UNITS, SubBlockPos};
use lightyear::prelude::{Predicted, Replicated, ReplicationSender};

use super::edits::Game;

/// Radius 2 and hysteresis 1, in chunk columns, for these tests.
const LIMITS: PlayerInterestLimits = PlayerInterestLimits {
    radius: 2,
    hysteresis: 1,
    crossings_per_tick: 256,
    max_visible: 64,
    swap_margin: 8,
    cap_recomputes_per_tick: 32,
};

/// Feet on the floor of the flat world, in the middle of chunk column (`cx`, 0).
fn column(cx: i32) -> SubBlockPos {
    let u = SUB_BLOCK_UNITS;
    SubBlockPos::new((cx * 32 + 16) * u, u, 16 * u)
}

/// A client: the players it received, its own included.
fn received(client: &mut App) -> usize {
    let world = client.world_mut();
    world
        .query_filtered::<Entity, (With<SimPos>, With<Replicated>)>()
        .iter(world)
        .count()
}

/// A client: whether it still predicts its own player.
fn has_own_player(client: &mut App) -> bool {
    let world = client.world_mut();
    world
        .query_filtered::<Entity, With<Predicted>>()
        .iter(world)
        .count()
        == 1
}

/// `n` steps of the game.
fn steps(game: &mut Game, n: usize) {
    for _ in 0..n {
        game.step();
    }
}

/// Both clients received `counts`, within the step bound.
fn wait_for(game: &mut Game, counts: [usize; 2]) {
    for _ in 0..super::harness::MAX_STEPS {
        let now = [
            received(&mut game.clients[0].0),
            received(&mut game.clients[1].0),
        ];
        if now == counts {
            return;
        }
        game.step();
    }
    panic!("clients never received {counts:?} players");
}

/// The game with [`LIMITS`] and both players received by both clients.
fn game() -> Game {
    let mut game = Game::new();
    game.server.insert_resource(LIMITS);
    // The server takes the new limits at its next update (a new grid, every pair set again).
    game.step();
    wait_for(&mut game, [2, 2]);
    game
}

#[test]
fn a_far_player_is_hidden_and_shown_again_with_a_band_between() {
    let mut game = game();
    // In the band (3 columns, radius 2 + 1): still visible.
    game.teleport(2, column(3));
    steps(&mut game, 30);
    assert_eq!(
        [
            received(&mut game.clients[0].0),
            received(&mut game.clients[1].0)
        ],
        [2, 2]
    );
    // Past it: hidden from each other, each keeping its own player.
    game.teleport(2, column(4));
    wait_for(&mut game, [1, 1]);
    assert!(has_own_player(&mut game.clients[0].0) && has_own_player(&mut game.clients[1].0));
    // Back into the band: still hidden.
    game.teleport(2, column(3));
    steps(&mut game, 30);
    assert_eq!(received(&mut game.clients[0].0), 1);
    // Within the radius: shown again, both ways.
    game.teleport(2, column(2));
    wait_for(&mut game, [2, 2]);
    assert!(has_own_player(&mut game.clients[0].0) && has_own_player(&mut game.clients[1].0));
}

#[test]
fn a_player_joining_near_one_client_is_never_sent_to_a_far_one() {
    let mut game = game();
    game.teleport(2, column(40));
    wait_for(&mut game, [1, 1]);
    let mut extra = game.extra_client(3, 6103);
    let mut taken = 0;
    while received(&mut extra.app) < 2 {
        assert!(
            taken < super::harness::MAX_STEPS,
            "the third player never joined"
        );
        game.step_with(&mut [&mut extra.app]);
        taken += 1;
        // The far client never receives the newcomer, nor the newcomer the far player, not
        // for one tick.
        assert_eq!(received(&mut game.clients[1].0), 1, "sent to a far client");
        assert!(
            received(&mut extra.app) <= 2,
            "the far player sent to the newcomer"
        );
    }
    // The near client sees it, the newcomer sees the near player only.
    for _ in 0..super::harness::MAX_STEPS {
        if received(&mut game.clients[0].0) == 2 {
            break;
        }
        game.step_with(&mut [&mut extra.app]);
    }
    assert_eq!(received(&mut game.clients[0].0), 2);
    for _ in 0..30 {
        game.step_with(&mut [&mut extra.app]);
    }
    assert_eq!(received(&mut extra.app), 2);
    assert_eq!(received(&mut game.clients[1].0), 1);
}

#[test]
fn crossings_past_the_budget_wait_for_the_next_tick() {
    let mut game = game();
    game.server.insert_resource(PlayerInterestLimits {
        crossings_per_tick: 1,
        ..LIMITS
    });
    game.step();
    game.teleport(1, column(-40));
    game.teleport(2, column(40));
    game.server.update();
    let interest = game.server.main_state::<PlayerInterest>().unwrap();
    assert_eq!(interest.queued(), 1, "one crossing handled, one waiting");
    game.server.update();
    assert_eq!(
        game.server.main_state::<PlayerInterest>().unwrap().queued(),
        0
    );
    wait_for(&mut game, [1, 1]);
}

/// A link admitted into replication again (it lost `ReplicationSender` and gained it back,
/// so lightyear gives it a new, all-visible `ClientVisibility`) never receives a far
/// player, not for one tick.
#[test]
fn a_link_admitted_again_never_receives_a_far_player() {
    let mut game = game();
    game.teleport(2, column(40));
    wait_for(&mut game, [1, 1]);
    let link = game.server_link(1);
    game.server
        .world_mut()
        .entity_mut(link)
        .remove::<ReplicationSender>();
    for _ in 0..5 {
        game.step();
        assert!(received(&mut game.clients[0].0) <= 1);
    }
    game.server
        .world_mut()
        .entity_mut(link)
        .insert(ReplicationSender);
    for _ in 0..60 {
        game.step();
        assert!(
            received(&mut game.clients[0].0) <= 1,
            "the far player sent to a link admitted again"
        );
    }
    // It is still in game, and sees the other once near again.
    game.teleport(2, column(1));
    wait_for(&mut game, [2, 2]);
}

/// While crossings wait past the budget, a player stepping back and forth across a border
/// keeps one queue entry: the queue stays bounded by the players (review of IM-6).
#[test]
fn a_backlog_of_oscillating_players_keeps_the_queue_bounded() {
    let mut game = game();
    game.server.insert_resource(PlayerInterestLimits {
        crossings_per_tick: 1,
        ..LIMITS
    });
    game.step();
    for tick in 0..40 {
        let side = if tick % 2 == 0 { 0 } else { 1 };
        game.teleport(1, column(-40 - side));
        game.teleport(2, column(40 + side));
        game.server.update();
        let interest = game.server.main_state::<PlayerInterest>().unwrap();
        assert!(
            interest.queue_len() <= 2,
            "queue grew to {}",
            interest.queue_len()
        );
        assert!(interest.queued() <= 2);
    }
}

/// Feet on the floor of the flat world on block (`x`, `z`).
fn block(x: i32, z: i32) -> SubBlockPos {
    let u = SUB_BLOCK_UNITS;
    SubBlockPos::new(x * u + u / 2, u, z * u + u / 2)
}

/// Step IM-10: with a cap of one, each client receives only its nearest player, and a nearer
/// newcomer replaces it only when nearer by more than the swap margin.
#[test]
fn a_capped_client_receives_its_nearest_players_only() {
    let mut game = game();
    game.server.insert_resource(PlayerInterestLimits {
        max_visible: 1,
        ..LIMITS
    });
    game.step();
    let mut extra = game.extra_client(3, 6104);
    let step = |game: &mut Game, extra: &mut super::edits::ExtraClient| {
        game.step_with(&mut [&mut extra.app]);
    };
    for _ in 0..super::harness::MAX_STEPS {
        // Its own player arrived: it is in game.
        if received(&mut extra.app) >= 1 {
            break;
        }
        step(&mut game, &mut extra);
    }
    // 1 and 2 two blocks apart, 3 twenty blocks farther.
    game.teleport(1, block(16, 16));
    game.teleport(2, block(18, 16));
    let third = game.server_player(3);
    game.server.world_mut().get_mut::<SimPos>(third).unwrap().0 = block(40, 16);
    let (one, two) = (game.server_player(1), game.server_player(2));
    for _ in 0..60 {
        step(&mut game, &mut extra);
    }
    let interest = game.server.main_state::<PlayerInterest>().unwrap();
    // 1 and 2 receive each other; 3 receives one of them (whichever it took first: the
    // other is nearer by two blocks only, within the swap margin), and nobody receives 3.
    assert!(interest.sees(one, two) && interest.sees(two, one));
    assert_eq!(interest.visible_count(third), 1);
    assert!(!interest.sees(one, third) && !interest.sees(two, third));
    assert_eq!(
        [
            received(&mut game.clients[0].0),
            received(&mut game.clients[1].0),
            received(&mut extra.app)
        ],
        [2, 2, 2],
        "each client receives itself and one player"
    );
    // 3 comes one block from 1: nearer than 2, but not by more than the margin: no swap.
    game.server.world_mut().get_mut::<SimPos>(third).unwrap().0 = block(17, 17);
    for _ in 0..60 {
        step(&mut game, &mut extra);
    }
    let interest = game.server.main_state::<PlayerInterest>().unwrap();
    assert!(interest.sees(one, two) && !interest.sees(one, third));
    // 2 walks away (still a candidate, 34 blocks): 3 replaces it for 1.
    game.teleport(2, block(50, 16));
    for _ in 0..60 {
        step(&mut game, &mut extra);
    }
    let interest = game.server.main_state::<PlayerInterest>().unwrap();
    assert!(interest.sees(one, third) && !interest.sees(one, two));
    assert_eq!(received(&mut game.clients[0].0), 2);
}
