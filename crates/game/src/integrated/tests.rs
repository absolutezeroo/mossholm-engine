//! The `game` assembly without a window: a headless client app (the client's core plugin, as
//! in `game_client/src/net/tests.rs`) and the integrated server on its own thread, both in
//! real time.

use std::time::{Duration, Instant};

use bevy::prelude::*;
use game_client::ClientCorePlugin;
use game_client::net::view_distance::GrantedViewDistance;
use game_client::settings::view::ViewDistance;
use game_sim::{Blocks, FLY_SPEED_MAX, MoveAbilities, TICK_DURATION, VoxelWorld};
use lightyear::prelude::{Controlled, Predicted};

use super::{IntegratedServer, WorldSettings, start};

/// Generous: world generation runs unoptimized in test builds.
const DEADLINE: Duration = Duration::from_secs(120);

fn started() -> (App, IntegratedServer) {
    let env = |name: &str| match name {
        "VOXEL_SEED" => Some("7".to_owned()),
        "VOXEL_SPAWN_PREGEN_RADIUS" => Some("1".to_owned()),
        _ => None,
    };
    let config = game_server::ServerConfig::from_env(&env).unwrap().config;
    let (registry, worldgen) = game_server::load_core_pack(&config.content_dir.value).unwrap();
    let mut client = App::new();
    client
        .add_plugins((MinimalPlugins, ClientCorePlugin))
        .insert_resource(Blocks(registry.clone()))
        .init_resource::<Assets<Mesh>>();
    let server = start(
        &mut client,
        WorldSettings {
            config,
            registry,
            worldgen,
        },
    )
    .unwrap();
    client.finish();
    client.cleanup();
    (client, server)
}

/// Updates `client` once per tick until `done`, or panics after [`DEADLINE`].
fn update_until(client: &mut App, mut done: impl FnMut(&mut App) -> bool) {
    let deadline = Instant::now() + DEADLINE;
    while !done(client) {
        assert!(Instant::now() < deadline, "not reached after {DEADLINE:?}");
        client.update();
        std::thread::sleep(TICK_DURATION);
    }
}

#[test]
fn the_client_joins_the_integrated_server_and_stop_joins_its_thread() {
    let (mut client, server) = started();
    let local_players = |app: &mut App| {
        app.world_mut()
            .query_filtered::<(), (With<Controlled>, With<Predicted>)>()
            .iter(app.world())
            .count()
    };
    update_until(&mut client, |app| {
        app.world()
            .resource::<VoxelWorld>()
            .chunk_positions()
            .count()
            > 0
            && local_players(app) == 1
    });
    server.stop().unwrap();
}

/// ADR 0026: the integrated server grants flight to its own host (`FlightPolicy::host`), at
/// every fly speed level (amendment of 2026-12-09), and the ability reaches the client's
/// predicted player, without `allow_flight`.
#[test]
fn the_host_player_may_fly() {
    let (mut client, server) = started();
    let local_abilities = |app: &mut App| {
        app.world_mut()
            .query_filtered::<&MoveAbilities, (With<Controlled>, With<Predicted>)>()
            .iter(app.world())
            .next()
            .copied()
    };
    update_until(&mut client, |app| local_abilities(app).is_some());
    assert_eq!(
        local_abilities(&mut client),
        Some(MoveAbilities {
            fly: true,
            max_fly_speed: FLY_SPEED_MAX,
        })
    );
    server.stop().unwrap();
}

/// ADR 0014, amendment of 2026-12-10: with the default configuration, the integrated server
/// grants a view distance of 24 to a client asking for 24: its cap is the code ceiling, not
/// the default `streaming_radius` of 8. The answer is the radius its stream now uses
/// (`ChunkStream::apply_view_request`); that the stream follows it is tested in `game_server`
/// (`tests/connection.rs`) and `game_client` (`net/tests/streaming.rs`), without generating
/// a radius of 24 in a debug build here.
#[test]
fn the_integrated_server_grants_the_requested_view_distance() {
    let (mut client, server) = started();
    client.insert_resource(ViewDistance { chunks: 24 });
    let granted = |app: &mut App| app.world().resource::<GrantedViewDistance>().0;
    update_until(&mut client, |app| granted(app).is_some());
    assert_eq!(granted(&mut client), Some(24));
    server.stop().unwrap();
}

#[test]
fn stop_during_world_generation_joins_the_thread() {
    let (_client, server) = started();
    server.stop().unwrap();
}
