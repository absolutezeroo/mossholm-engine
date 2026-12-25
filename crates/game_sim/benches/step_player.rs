//! `cargo bench -p game_sim --bench step_player`: what a server's tick spends on moving its
//! players (audit A59). One iteration steps [`PLAYERS`] players once, one after the other as the
//! movement system does, each at another moment of the leg: the median over [`PLAYERS`] is the
//! cost of one's movement, caches warm. What a player costs a server's whole simulation is
//! measured by `cargo xtask load-test` (`server-simulation-per-player` in `perf/budgets.json`).

#[path = "../tests/support/course.rs"]
mod course;

use course::{Leg, TICKS};
use divan::Bencher;
use divan::counter::ItemsCount;
use game_protocol::MoveInput;
use game_sim::{BodyMotion, PlayerState, step_player};
use game_voxel::{ChunkPos, ChunkStorage};

/// The players a server aims for (ADR 0029).
const PLAYERS: usize = 1000;

/// Chunks loaded around the leg's own: every cell read looks its chunk up in a tree, as deep
/// here (32,768 chunks) as a busy server's.
const LOADED: std::ops::Range<i32> = -32..32;
const LOADED_UP: std::ops::Range<i32> = -4..4;

fn main() {
    divan::main();
}

#[divan::bench(args = Leg::ALL)]
fn players_tick(bencher: Bencher<'_, '_>, leg: Leg) {
    let registry = course::registry();
    let mut world = leg.world(&registry);
    for y in LOADED_UP {
        for z in LOADED {
            for x in LOADED {
                let pos = ChunkPos::new(x, y, z);
                if world.chunk(pos).is_none() {
                    world.insert_chunk(pos, ChunkStorage::default());
                }
            }
        }
    }
    let players: Vec<(PlayerState, MoveInput)> = (0..TICKS)
        .zip(leg.states(&world, &registry))
        .map(|(tick, state)| (state, leg.input(tick)))
        .cycle()
        .take(PLAYERS)
        .collect();
    bencher
        .counter(ItemsCount::new(PLAYERS))
        .with_inputs(|| players.clone())
        .bench_local_refs(|players| {
            for (state, input) in players {
                step_player(state, &BodyMotion::DEFAULT, *input, &world, &registry);
            }
        });
}
