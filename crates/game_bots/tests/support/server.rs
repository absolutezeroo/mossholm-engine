//! The test server shared by the bots' integration tests (included with `#[path]`): the real
//! `ServerPlugin` on an endless flat world, listening on a loopback UDP port the OS picks.

use std::collections::{BTreeMap, BTreeSet};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use bevy::platform::time::Instant;
use bevy::prelude::*;
use game_net::{DEV_PRIVATE_KEY, PROTOCOL_ID};
use game_server::{
    ChunkGenerator, ChunkMessages, EditLimits, Interest, JoinLimits, ServerPlugin, ServerWorld,
    SkyFacts, SpawnPoint, StreamingLimits, chunk_data,
};
use game_sim::VoxelWorld;
use game_voxel::{
    BlockId, BlockPos, BlockRegistry, ChunkPos, ChunkStorage, SUB_BLOCK_UNITS, SubBlockPos,
};
use lightyear::prelude::server::NetcodeConfig;

fn registry() -> BlockRegistry {
    game_content::test_support::shipped_registry()
}

/// Stone at block height 0 in the chunk layer 0, air above, stone below.
fn flat_chunk(stone: BlockId, pos: ChunkPos) -> ChunkStorage {
    match pos.y {
        ..=-1 => ChunkStorage::Uniform(stone),
        0 => {
            let mut floor = ChunkStorage::default();
            for x in 0..32 {
                for z in 0..32 {
                    floor.set(BlockPos::new(x, 0, z).split().1, stone);
                }
            }
            floor
        }
        1.. => ChunkStorage::Uniform(BlockId::AIR),
    }
}

/// An endless flat world, generated on demand, with the chunks around the origin ready.
fn flat_world(stone: BlockId) -> ServerWorld {
    let mut voxels = VoxelWorld::default();
    let mut messages = BTreeMap::new();
    let mut spawn_area = BTreeSet::new();
    for x in -1..=1 {
        for z in -1..=1 {
            for y in -1..=1 {
                let pos = ChunkPos::new(x, y, z);
                let chunk = flat_chunk(stone, pos);
                messages.insert(pos, chunk_data(pos, &chunk).unwrap());
                voxels.insert_chunk(pos, chunk);
                spawn_area.insert(pos);
            }
        }
    }
    let u = SUB_BLOCK_UNITS;
    ServerWorld {
        voxels,
        messages: ChunkMessages(messages),
        spawn: SpawnPoint(SubBlockPos::new(u / 2, u, u / 2)),
        // The floor's top at block y = 0 in every column.
        generator: ChunkGenerator::from_fn(move |pos| flat_chunk(stone, pos))
            .with_tops(|_, _| vec![0; 1024].into()),
        // Blockers read from the server's `Blocks` (inserted first).
        sky: spawn_area
            .iter()
            .map(|&pos| (pos, SkyFacts::default()))
            .collect(),
        spawn_area,
        on_disk: Vec::new(),
        owes: Vec::new(),
        data: Vec::new(),
    }
}

/// The server with these join limits, listening on a loopback UDP port the OS picked, and
/// that address.
pub fn server(now: Instant, join: JoinLimits) -> (App, SocketAddr) {
    let registry = registry();
    let stone = registry.id_of("mossholm_survival:stone").unwrap();
    let mut server = App::new();
    server.add_plugins((MinimalPlugins, ServerPlugin));
    // As `add_server_plugins` does: a failed bind is logged, never a panic.
    server.set_error_handler(bevy::ecs::error::warn);
    // The bots hold no world, so they time no block: breaks come at once.
    server.insert_resource(EditLimits {
        mining_tolerance_ticks: u32::MAX,
        ..EditLimits::default()
    });
    // A small interest cylinder, as the client's own tests use: a test bot built in debug
    // need not receive a full view's worth of chunks to prove the protocol.
    server
        .insert_resource(join)
        // What is tested here is not the inventory: the test that is about it takes this away.
        .init_resource::<game_server::AsksNoInventory>()
        .insert_resource(StreamingLimits {
            interest: Interest::new(2, 1).unwrap(),
            ..StreamingLimits::default()
        });
    // The registry first: the world's sky reads its blockers from it.
    let shipped = game_content::test_support::shipped();
    server.insert_resource(game_server::ItemIds::default());
    game_server::insert_world_registry(
        &mut server,
        registry,
        shipped.items,
        &Default::default(),
        Default::default(),
        Default::default(),
        &Default::default(),
        Default::default(),
        shipped.modes,
        &[],
    )
    .unwrap();
    flat_world(stone).insert_into(&mut server);
    server.finish();
    server.cleanup();
    server
        .world_mut()
        .resource_mut::<Time<Real>>()
        .update_with_instant(now);
    let endpoint = game_server::start_netcode(
        &mut server,
        NetcodeConfig {
            protocol_id: PROTOCOL_ID,
            private_key: DEV_PRIVATE_KEY,
            ..default()
        },
        (),
    );
    let address = game_server::open_lan(
        server.world_mut(),
        endpoint,
        SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0),
    )
    .unwrap();
    (server, address)
}
