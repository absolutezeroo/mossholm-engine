//! One bot against the real server in the same process, over loopback UDP (ADR 0030, step
//! LT-4): it connects, passes the pre-game handshake, gets its player, receives chunks and
//! acknowledges exactly what it received. Manual time, one step = one tick on both apps; the
//! UDP packets are real, so waits are bounded by a wall-clock deadline.

#![expect(
    clippy::unwrap_used,
    reason = "test harness outside #[test] functions: a failure must abort the test"
)]

use std::collections::{BTreeMap, BTreeSet};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::Duration;

use bevy::platform::time::Instant;
use bevy::prelude::*;
use bevy::time::TimeUpdateStrategy;
use game_bots::{BotInput, BotStats, bot_app, connect, dev_authentication, udp_transport};
use game_net::{DEV_PRIVATE_KEY, PROTOCOL_ID};
use game_protocol::{MoveInput, RefusalReason};
use game_server::streaming::ChunkStream;
use game_server::world::ChunkGenerator;
use game_server::{
    ChunkMessages, JoinLimits, ServerPlugin, ServerWorld, Sessions, SpawnPoint, chunk_data,
};
use game_sim::{SimPos, TICK_DURATION, VoxelWorld};
use game_voxel::SubBlockPos;
use game_voxel::{BlockId, BlockPos, BlockRegistry, ChunkPos, ChunkStorage, SUB_BLOCK_UNITS};
use lightyear::prelude::server::NetcodeConfig;

const DEADLINE: Duration = Duration::from_secs(60);

fn registry() -> BlockRegistry {
    game_content::load_core_pack(
        game_content::test_support::CORE_DIR,
        game_content::test_support::CORE_MANIFEST,
        game_content::test_support::CORE_BLOCK_FILES,
    )
    .unwrap()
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
        generator: ChunkGenerator::from_fn(move |pos| flat_chunk(stone, pos)),
        spawn_area,
        on_disk: Vec::new(),
    }
}

/// The server with these join limits, listening on a loopback UDP port the OS picked, and
/// that address.
fn server(now: Instant, join: JoinLimits) -> (App, SocketAddr) {
    let registry = registry();
    let stone = registry.id_of("core:stone").unwrap();
    let mut server = App::new();
    server.add_plugins((MinimalPlugins, ServerPlugin));
    // As `add_server_plugins` does: a failed bind is logged, never a panic.
    server.set_error_handler(bevy::ecs::error::warn);
    server.insert_resource(join);
    flat_world(stone).insert_into(&mut server);
    game_server::insert_world_registry(&mut server, registry).unwrap();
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
    let address = game_server::lan::open_lan(
        server.world_mut(),
        endpoint,
        SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0),
    )
    .unwrap();
    (server, address)
}

fn stats(bot: &App) -> BotStats {
    bot.world().resource::<BotStats>().clone()
}

/// Server: the only client's chunk stream.
fn stream(server: &mut App) -> ChunkStream {
    let world = server.world_mut();
    world.query::<&ChunkStream>().single(world).unwrap().clone()
}

/// A server and one bot connecting to it, stepped together.
struct Run {
    server: App,
    bot: App,
    now: Instant,
    deadline: std::time::Instant,
}

impl Run {
    fn new(join: JoinLimits) -> Self {
        let now = Instant::now();
        let (server, address) = server(now, join);
        let mut bot = bot_app();
        bot.world_mut()
            .resource_mut::<Time<Real>>()
            .update_with_instant(now);
        connect(
            bot.world_mut(),
            dev_authentication(address, 1),
            udp_transport(address),
        )
        .unwrap();
        Self {
            server,
            bot,
            now,
            deadline: std::time::Instant::now() + DEADLINE,
        }
    }

    /// One tick on both apps, the bot first.
    fn step(&mut self) {
        self.now += TICK_DURATION;
        for app in [&mut self.bot, &mut self.server] {
            app.insert_resource(TimeUpdateStrategy::ManualInstant(self.now));
            app.update();
        }
    }

    #[track_caller]
    fn step_until(&mut self, what: &str, mut done: impl FnMut(&mut Self) -> bool) {
        while !done(self) {
            assert!(
                std::time::Instant::now() < self.deadline,
                "{what}: {:?}",
                stats(&self.bot)
            );
            self.step();
        }
    }

    /// Server: the bot's player's position.
    fn server_player(&mut self) -> SimPos {
        let world = self.server.world_mut();
        *world.query::<&SimPos>().single(world).unwrap()
    }
}

#[test]
fn a_bot_plays_over_udp_and_acknowledges_exactly_what_it_received() {
    let mut run = Run::new(JoinLimits::default());
    run.step_until("the bot never played", |run| {
        stats(&run.bot).in_game && stats(&run.bot).chunks_received > 0
    });
    let seen = stats(&run.bot);
    assert!(
        seen.connected && seen.snapshot_received && seen.ready_sent,
        "{seen:?}"
    );
    assert_eq!(seen.refused, None);
    assert_eq!(run.server.world().resource::<Sessions>().online(), 1);

    // Until the server has sent everything the bot's interest holds and the bot has
    // acknowledged it all: nothing left in flight.
    run.step_until("chunks stayed in flight", |run| {
        stream(&mut run.server).chunks().in_flight_len() == 0
    });
    let on_server = stream(&mut run.server);
    let seen = stats(&run.bot);
    // Loopback loses nothing: every chunk sent was received, and acknowledged once.
    assert_eq!(seen.chunks_received, u64::from(on_server.sent), "{seen:?}");
    assert_eq!(seen.chunks_acked, seen.chunks_received);
    assert_eq!(on_server.excess_acks, 0);
}

/// The bot's input reaches the server, which simulates it: the player walks there, though
/// the bot itself never simulates (it has no `Blocks`).
#[test]
fn a_bots_input_moves_its_player_on_the_server() {
    let mut run = Run::new(JoinLimits::default());
    run.step_until("the bot never played", |run| stats(&run.bot).in_game);
    let before = run.server_player();
    run.bot.insert_resource(BotInput(MoveInput {
        yaw: 0,
        buttons: MoveInput::FORWARD,
        fly_speed: 0,
    }));
    run.step_until("the player never moved on the server", |run| {
        let now = run.server_player().0;
        now.x != before.0.x || now.z != before.0.z
    });
}

/// A refused bot disconnects itself, as the real client does: the server cannot disconnect
/// one client (lightyear #1812), so a refused link left connected would hold a netcode slot.
#[test]
fn a_refused_bot_disconnects_itself() {
    // A one-tick pre-game timeout: the snapshot round trip cannot fit in it.
    let mut run = Run::new(JoinLimits {
        pre_game_timeout_ticks: 1,
        ..JoinLimits::default()
    });
    run.step_until("the bot was never refused", |run| {
        stats(&run.bot).refused.is_some()
    });
    assert_eq!(stats(&run.bot).refused, Some(RefusalReason::Timeout));
    run.step_until("the refused bot stayed connected", |run| {
        !stats(&run.bot).connected
    });
    assert!(!stats(&run.bot).in_game);
}

/// A builder bot digs under its feet on the real server: its edits are accepted, one per
/// interval, from the position prediction gives it (the bot itself never simulates).
#[test]
fn a_builder_bot_digs_and_the_server_accepts_its_edits() {
    use game_bots::behaviour::{Behaviour, BotRng, Profile};

    let mut run = Run::new(JoinLimits::default());
    run.bot
        .insert_resource(Behaviour::new(Profile::Builder, BotRng::for_bot(1, 0), 10));
    run.step_until("the builder's edits were never accepted", |run| {
        stats(&run.bot).edits_accepted >= 3
    });
    let seen = stats(&run.bot);
    assert!(seen.edits_sent >= seen.edits_accepted, "{seen:?}");
}
