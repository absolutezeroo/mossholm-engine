//! Edits of a player who is moving (ADR 0070): the server applies each between the same two
//! ticks as the client did, so its player goes through the very same positions. The client
//! runs a few ticks ahead even on a perfect link: applied on arrival, a block placed under a
//! jump was refused (the server's player still stood in its cell), and the ground dug
//! underfoot went too early (the client's player was then moved back).

use std::collections::BTreeMap;
use std::time::Duration;

use bevy::prelude::*;
use game_net::WriteMoveInput;
use game_protocol::{Edit, MoveInput, PlaceAim};
use game_server::edit::EditLimiter;
use game_sim::{SimPos, Tick};
use game_voxel::{BlockId, BlockPos, Face, SUB_BLOCK_UNITS, SubBlockPos};
use lightyear::prelude::LinkConditionerConfig;

use super::conditions::{CLIENT_ID, Held, authoritative, predicted, write_held};
use super::edits::Game;

/// The floor block the players spawn on, and the cell above it, theirs.
const GROUND: BlockPos = BlockPos::new(0, 0, 0);
const FEET: BlockPos = BlockPos::new(0, 1, 0);

/// Where client 0's player was at each tick, on its client and on the server.
#[derive(Default)]
struct Paths {
    client: BTreeMap<u32, SimPos>,
    server: BTreeMap<u32, SimPos>,
}

impl Paths {
    fn step(&mut self, game: &mut Game) {
        game.step();
        self.client
            .insert(tick(&game.clients[0].0), predicted(game).0);
        self.server
            .insert(tick(&game.server), authoritative(game).0);
    }

    /// The same position at every tick both recorded, at least `ticks` of them from `from` on.
    #[track_caller]
    fn assert_same(&self, from: u32, ticks: usize) {
        let mut compared = 0;
        for (tick, client) in self.client.range(from..) {
            if let Some(server) = self.server.get(tick) {
                assert_eq!(
                    client,
                    server,
                    "tick {tick}, {} after the edit",
                    tick - from
                );
                compared += 1;
            }
        }
        assert!(compared >= ticks, "only {compared} ticks compared");
    }
}

fn tick(app: &App) -> u32 {
    app.world().resource::<Tick>().0
}

/// A game whose client 0 plays the buttons of its [`Held`], and runs ahead of the server.
fn game() -> Game {
    let mut game = Game::new();
    game.clients[0]
        .0
        .init_resource::<Held>()
        .add_systems(FixedPreUpdate, write_held.in_set(WriteMoveInput));
    // The other player spawned on the same block: out of the way of what is placed there.
    let half = SUB_BLOCK_UNITS / 2;
    game.teleport(
        2,
        SubBlockPos::new(6 * SUB_BLOCK_UNITS + half, SUB_BLOCK_UNITS, half),
    );
    for _ in 0..30 {
        game.step();
    }
    assert!(
        tick(&game.clients[0].0) > tick(&game.server),
        "the client leads: without a lead these tests would prove nothing"
    );
    game
}

/// Client 0's edits, accepted and refused by the server.
fn judged(game: &mut Game) -> (u32, u32) {
    let link = game.server_link(CLIENT_ID);
    let limiter = game.server.world().get::<EditLimiter>(link).unwrap();
    (limiter.accepted, limiter.rejected)
}

/// Jumps, places a block in the cell left as soon as the feet are above it, and lands on it.
fn place_under_a_jump(game: &mut Game) -> (Paths, u32) {
    let mut paths = Paths::default();
    let stone = game.stone;
    game.clients[0].0.insert_resource(Held(MoveInput::JUMP));
    let above = (FEET.y + 1) * SUB_BLOCK_UNITS;
    for _ in 0..30 {
        paths.step(game);
        if predicted(game).0.0.y >= above {
            break;
        }
    }
    assert!(predicted(game).0.0.y >= above, "the jump clears a block");
    game.clients[0].0.insert_resource(Held(0));
    let edited_at = tick(&game.clients[0].0);
    game.edit(
        0,
        Edit::Place {
            against: GROUND,
            face: Face::PosY,
            block: stone,
            aim: PlaceAim::at_face_centre(Face::PosY),
        },
    );
    assert_eq!(
        Game::block(&game.clients[0].0, FEET),
        Some(stone),
        "predicted"
    );
    (paths, edited_at)
}

#[test]
fn a_block_placed_under_a_jump_is_accepted_and_carries_the_player() {
    let mut game = game();
    let stone = game.stone;
    let (mut paths, edited_at) = place_under_a_jump(&mut game);
    for _ in 0..40 {
        paths.step(&mut game);
    }
    assert_eq!(judged(&mut game), (1, 0));
    assert_eq!(Game::block(&game.server, FEET), Some(stone));
    assert_eq!(
        predicted(&mut game).0.0.y,
        (FEET.y + 1) * SUB_BLOCK_UNITS,
        "standing on the block"
    );
    paths.assert_same(edited_at, 30);
}

/// The ground goes at the same tick on both sides: never sooner on the server, and the two
/// falls are one.
#[test]
fn digging_under_ones_feet_moves_nobody_back() {
    let mut game = game();
    let mut paths = Paths::default();
    let edited_at = tick(&game.clients[0].0);
    game.edit(0, Edit::Break { block: GROUND });
    for _ in 0..40 {
        paths.step(&mut game);
        assert_eq!(
            Game::block(&game.server, GROUND) == Some(BlockId::AIR),
            tick(&game.server) >= edited_at,
            "the server's tick {}, the edit's {edited_at}",
            tick(&game.server)
        );
    }
    assert_eq!(judged(&mut game), (1, 0));
    assert_eq!(predicted(&mut game).0.0.y, GROUND.y * SUB_BLOCK_UNITS);
    paths.assert_same(edited_at, 30);
}

/// A server that is late simulates two ticks in one update, as any does now and then: the edit is
/// applied between them, not after both. Failed before: its player fell a tick late.
#[test]
fn an_edit_is_applied_between_two_ticks_of_one_update() {
    let mut game = game();
    let mut paths = Paths::default();
    let edited_at = tick(&game.clients[0].0);
    game.edit(0, Edit::Break { block: GROUND });
    assert!(
        tick(&game.server) < edited_at,
        "the server has yet to get there"
    );
    while tick(&game.server) < edited_at - 1 {
        paths.step(&mut game);
    }
    game.step_server_late();
    paths.step(&mut game);
    assert_eq!(
        tick(&game.server),
        edited_at + 1,
        "both ticks in one update"
    );
    for _ in 0..40 {
        paths.step(&mut game);
    }
    assert_eq!(judged(&mut game), (1, 0));
    paths.assert_same(edited_at, 30);
}

/// The same jump on a link of 50 ms ± 10 ms each way: the request still arrives before its
/// tick, since the client's lead covers the way and the jitter. Whatever the draw of the
/// jitter, both end standing on the same block; a request that came too late may be refused.
#[test]
fn a_block_placed_under_a_jump_over_a_slow_link_ends_the_same_on_both_sides() {
    let mut game = game();
    let conditions = LinkConditionerConfig::default()
        .with_incoming_latency(Duration::from_millis(50))
        .with_incoming_jitter(Duration::from_millis(10));
    game.condition_links(&conditions);
    // The client's lead grows as it measures the link.
    for _ in 0..60 {
        game.step();
    }
    let (mut paths, _) = place_under_a_jump(&mut game);
    game.step_until(|game| game.pending(0) == 0);
    for _ in 0..60 {
        paths.step(&mut game);
    }
    let (accepted, refused) = judged(&mut game);
    assert_eq!(accepted + refused, 1);
    assert_eq!(
        Game::block(&game.clients[0].0, FEET),
        Game::block(&game.server, FEET)
    );
    assert_eq!(predicted(&mut game), authoritative(&mut game));
}
