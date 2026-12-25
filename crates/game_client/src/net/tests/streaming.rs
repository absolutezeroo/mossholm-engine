//! End to end, in one process: the real server streams the chunks around each player (ADR 0014,
//! steps S2 and S3: generated on demand) and the real client acknowledges them. Moving the player streams the new chunks
//! nearest first and unloads the far ones past the hysteresis, client meshes included.

use std::collections::BTreeSet;

use bevy::prelude::*;
use game_protocol::{VIEW_DISTANCE_MAX, VIEW_DISTANCE_MIN};
use game_server::streaming::{ChunkStream, Interest, MAX_BELOW, MAX_HALF_HEIGHT, StreamingLimits};
use game_sim::VoxelWorld;
use game_voxel::{ChunkPos, SUB_BLOCK_UNITS, SubBlockPos};

use super::app_state;
use super::edits::{Game, flat_world};
use crate::AppState;
use crate::net::view_distance::{GrantedViewDistance, ViewLimit, columns_held, most_chunks_held};
use crate::net::world_sync::WorldInbox;
use crate::settings::ViewDistance;
use crate::terrain::chunks::ChunkEntities;
use crate::terrain::meshing::MeshingSettings;

const WINDOW: usize = 4;

fn interest() -> Interest {
    Interest::new(2, 1).unwrap()
}

/// The chunks client 0 holds.
fn held(game: &Game) -> BTreeSet<ChunkPos> {
    game.clients[0]
        .0
        .world()
        .resource::<VoxelWorld>()
        .chunk_positions()
        .collect()
}

/// The interest cylinder around `centre`: the server generates what it lacks.
fn wanted(centre: ChunkPos) -> BTreeSet<ChunkPos> {
    interest().wanted(centre).into_iter().collect()
}

/// Every server-side stream: the window is never exceeded, no ack is ever in excess.
fn check_streams(game: &mut Game) -> Vec<ChunkStream> {
    let streams: Vec<ChunkStream> = game
        .server
        .world_mut()
        .query::<&ChunkStream>()
        .iter(game.server.world())
        .cloned()
        .collect();
    for stream in &streams {
        assert!(stream.chunks().in_flight_len() <= WINDOW);
        assert_eq!((stream.excess_acks, stream.dropped_acks), (0, 0));
    }
    streams
}

/// Steps until client 0 holds exactly `expected`, checking the streams at every step.
fn stream_until(game: &mut Game, expected: &BTreeSet<ChunkPos>) {
    for _ in 0..600 {
        check_streams(game);
        if held(game) == *expected {
            return;
        }
        game.step();
    }
    panic!(
        "client 0 holds {:?}, expected {expected:?}",
        held(game)
            .symmetric_difference(expected)
            .collect::<Vec<_>>()
    );
}

/// Feet on the floor of the flat world, in chunk column `(x, 0, 0)`.
fn feet_in_chunk(x: i32) -> SubBlockPos {
    let u = SUB_BLOCK_UNITS;
    SubBlockPos::new(x * 32 * u + u / 2, u, u / 2)
}

#[test]
fn moving_the_player_streams_new_chunks_and_unloads_far_ones() {
    let mut game = Game::start(
        |stone| flat_world(stone, -3..=12, -3..=3),
        StreamingLimits {
            interest: interest(),
            window: WINDOW,
            ..StreamingLimits::default()
        },
    );
    let origin = ChunkPos::new(0, 0, 0);
    let first = wanted(origin);
    assert!(first.len() > 2 * WINDOW, "needs several windows: acks work");
    stream_until(&mut game, &first);

    // Three chunks east: the new cylinder streams in; a chunk 4 columns away stays (inside the
    // retained cylinder R + 2), one 5 columns away is unloaded.
    game.teleport(1, feet_in_chunk(3));
    let east = ChunkPos::new(3, 0, 0);
    let retained = interest().retained();
    let second: BTreeSet<_> = first
        .iter()
        .copied()
        .filter(|&pos| retained.contains(east, pos))
        .chain(wanted(east))
        .collect();
    stream_until(&mut game, &second);
    let kept = ChunkPos::new(-1, 0, 0);
    assert!(second.contains(&kept) && !wanted(east).contains(&kept));
    assert!(!second.contains(&ChunkPos::new(-2, 0, 0)));
    assert!(second.contains(&ChunkPos::new(5, 0, 0)));

    // Further east: the hysteresis chunk goes too.
    game.teleport(1, feet_in_chunk(8));
    let far = ChunkPos::new(8, 0, 0);
    let third: BTreeSet<_> = second
        .iter()
        .copied()
        .filter(|&pos| retained.contains(far, pos))
        .chain(wanted(far))
        .collect();
    stream_until(&mut game, &third);
    assert!(!third.contains(&kept));

    // Unloaded chunks lose their meshes; every ack came back.
    let meshed: Vec<_> = game.clients[0]
        .0
        .world()
        .resource::<ChunkEntities>()
        .positions()
        .collect();
    assert!(meshed.iter().all(|pos| third.contains(pos)), "{meshed:?}");
    for _ in 0..600 {
        if check_streams(&mut game)
            .iter()
            .all(|s| s.chunks().in_flight_len() == 0)
        {
            break;
        }
        game.step();
    }
    for stream in check_streams(&mut game) {
        assert_eq!(stream.sent, stream.acked);
    }
}

/// ADR 0014, amendment of 2026-12-10: each client gets the cylinder of its own view distance,
/// capped by the server and granted back to it; shrinking one client's view distance unloads
/// chunks for that client only.
#[test]
fn each_client_streams_its_own_view_distance() {
    let mut game = Game::start_with_views(
        |stone| flat_world(stone, -1..=1, -1..=1),
        StreamingLimits {
            interest: interest(),
            window: 32,
            max_view_radius: Some(6),
            view_cooldown_ticks: 1,
            ..StreamingLimits::default()
        },
        // Client 1 asks for more than the server allows.
        [ViewDistance::from_clamped(3), ViewDistance::from_clamped(9)],
    );
    let origin = ChunkPos::new(0, 0, 0);
    let around = |radius| -> BTreeSet<ChunkPos> {
        Interest::new(radius, interest().half_height())
            .unwrap()
            .wanted(origin)
            .into_iter()
            .collect()
    };
    let held_by = |game: &Game, i: usize| -> BTreeSet<ChunkPos> {
        game.clients[i]
            .0
            .world()
            .resource::<VoxelWorld>()
            .chunk_positions()
            .collect()
    };
    let granted = |game: &Game, i: usize| {
        game.clients[i]
            .0
            .world()
            .resource::<GrantedViewDistance>()
            .0
    };
    let (near, far) = (around(3), around(6));
    game.step_until(|game| {
        held_by(game, 0) == near
            && held_by(game, 1) == far
            && granted(game, 0) == Some(3)
            && granted(game, 1) == Some(6)
    });

    // Client 1 comes down to 2: what leaves its new retained cylinder (R + 2 = 4) is
    // unloaded on its side only.
    game.clients[1]
        .0
        .world_mut()
        .insert_resource(ViewDistance::from_clamped(2));
    let kept: BTreeSet<_> = far
        .iter()
        .copied()
        .filter(|&pos| interest().retained().contains(origin, pos))
        .collect();
    assert!(kept.len() < far.len());
    game.step_until(|game| granted(game, 1) == Some(2) && held_by(game, 1) == kept);
    for _ in 0..10 {
        game.step();
    }
    assert_eq!(held_by(&game, 0), near, "the other client is untouched");
    assert_eq!(held_by(&game, 1), kept);
}

/// Audit CLIENT-01: a view lowered for the graphics card's memory is asked of the server, which
/// unloads what is past it; the player's next choice is asked as it is.
#[test]
fn a_view_lowered_for_the_memory_is_what_the_server_streams() {
    let setting = ViewDistance::from_clamped(6);
    let mut game = Game::start_with_views(
        |stone| flat_world(stone, -1..=1, -1..=1),
        StreamingLimits {
            interest: interest(),
            window: 32,
            max_view_radius: Some(6),
            view_cooldown_ticks: 1,
            ..StreamingLimits::default()
        },
        [setting, ViewDistance::from_clamped(2)],
    );
    let columns = |game: &Game| {
        let held = held(game);
        let columns: BTreeSet<_> = held.iter().map(|pos| (pos.x, pos.z)).collect();
        columns.len()
    };
    let granted = |game: &Game| {
        let world = game.clients[0].0.world();
        world.resource::<GrantedViewDistance>().0
    };
    game.step_until(|game| granted(game) == Some(6) && columns(game) > columns_held(3));
    let world = game.clients[0].0.world_mut();
    let mut limit = world.resource_mut::<ViewLimit>();
    limit.lower(setting, 3, std::time::Duration::ZERO);
    game.step_until(|game| granted(game) == Some(3) && columns(game) <= columns_held(3));
    assert_eq!(
        *game.clients[0].0.world().resource::<ViewDistance>(),
        setting,
        "the setting is the player's"
    );
    game.clients[0]
        .0
        .insert_resource(ViewDistance::from_clamped(5));
    game.step_until(|game| granted(game) == Some(5));
}

/// Audit SERVEUR-03: the most chunks the client lets a server leave with it is what the server's
/// own cylinder keeps there, at every view distance, for a player whose cylinder reaches the
/// whole height of the world.
#[test]
fn the_most_chunks_held_are_those_the_server_retains() {
    let centre = ChunkPos::new(0, 0, 0);
    for radius in VIEW_DISTANCE_MIN..=VIEW_DISTANCE_MAX {
        let tallest = Interest::new(i32::from(radius), MAX_HALF_HEIGHT)
            .and_then(|interest| interest.with_below(MAX_BELOW))
            .unwrap()
            .retained();
        let reach = tallest.radius();
        let retained = (-reach..=reach)
            .flat_map(|x| (-reach..=reach).map(move |z| (x, z)))
            .flat_map(|(x, z)| (-20..=20).map(move |y| ChunkPos::new(x, y, z)))
            .filter(|&pos| tallest.contains(centre, pos))
            .count();
        let most = most_chunks_held(GrantedViewDistance(Some(radius)));
        assert_eq!(most, retained, "view distance {radius}");
    }
    let farthest = most_chunks_held(GrantedViewDistance(Some(VIEW_DISTANCE_MAX)));
    assert_eq!(most_chunks_held(GrantedViewDistance(None)), farthest);
}

/// Audit SERVEUR-03: the real server never leaves more with a client than the client allows,
/// the player sent back and forth before the chunks around them arrived, walking, and asking for
/// another view distance meanwhile, with a client slow to apply and slower to unload.
#[test]
fn an_honest_server_never_goes_past_the_chunks_it_may_leave() {
    let mut game = Game::start_with_views(
        |stone| flat_world(stone, -1..=1, -1..=1),
        StreamingLimits {
            interest: interest(),
            window: 32,
            max_view_radius: Some(6),
            view_cooldown_ticks: 1,
            ..StreamingLimits::default()
        },
        [ViewDistance::from_clamped(6), ViewDistance::from_clamped(2)],
    );
    game.clients[0].0.insert_resource(MeshingSettings {
        arrival_budget_ms: 0.0,
        min_arrivals_per_frame: 12,
        max_unloads_per_frame: 12,
        ..MeshingSettings::default()
    });
    // The cylinders of this test are 3 of the world's 32 layers high.
    let most = |game: &Game| {
        let world = game.clients[0].0.world();
        most_chunks_held(*world.resource::<GrantedViewDistance>()) / 32 * 3
    };
    let mut full = false;
    let mut check = |game: &Game| {
        let app = &game.clients[0].0;
        assert_eq!(
            app_state(app),
            AppState::Session,
            "an honest server is left"
        );
        let pending = app.world().resource::<WorldInbox>().pending_unloads();
        let (kept, most) = (held(game).len() - pending, most(game));
        assert!(kept <= most, "{kept} chunks kept, at most {most}");
        full |= kept == most;
    };
    // Where the player is sent, the view distance asked for there, and for how many ticks: a few
    // are not enough for what was asked to arrive.
    for (column, view, ticks) in [
        (0, 6, 90),
        // What stays fills the smaller cylinder and its hysteresis to the last chunk.
        (0, 2, 60),
        (1, 6, 60),
        (2, 6, 7),
        (3, 4, 60),
        (40, 2, 7),
        (0, 6, 7),
        (41, 6, 90),
        (41, 3, 7),
        (42, 3, 60),
        (0, 6, 60),
        (-1, 6, 7),
        (-2, 4, 60),
        (5, 2, 60),
    ] {
        game.teleport(1, feet_in_chunk(column));
        game.clients[0]
            .0
            .insert_resource(ViewDistance::from_clamped(view));
        for _ in 0..ticks {
            game.step();
            check(&game);
        }
    }
    assert!(full, "the test never reached the bound");
}
