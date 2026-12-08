//! The `game` assembly without a window: a headless client app (the client's core plugin, as
//! in `game_client/src/net/tests.rs`) and the integrated server on its own thread, both in
//! real time.

use std::time::{Duration, Instant};

use bevy::prelude::*;
use game_client::ClientCorePlugin;
use game_sim::{Blocks, TICK_DURATION, VoxelWorld};
use lightyear::prelude::{Controlled, Predicted};

use super::{IntegratedServer, WorldSettings, start};

/// Generous: world generation runs unoptimized in test builds.
const DEADLINE: Duration = Duration::from_secs(120);

fn started() -> (App, IntegratedServer) {
    let env = |name: &str| match name {
        "VOXEL_SEED" => Some("7".to_owned()),
        "VOXEL_WORLD_RADIUS" => Some("1".to_owned()),
        _ => None,
    };
    let config = game_server::ServerConfig::from_env(&env).unwrap().config;
    let (registry, worldgen) = game_server::load_core_pack(&config.content_dir.value).unwrap();
    let mut client = App::new();
    client
        .add_plugins((MinimalPlugins, ClientCorePlugin))
        .insert_resource(Blocks(registry.clone()))
        .init_resource::<Assets<Mesh>>()
        .init_resource::<Assets<StandardMaterial>>();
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

#[test]
fn stop_during_world_generation_joins_the_thread() {
    let (_client, server) = started();
    server.stop().unwrap();
}
