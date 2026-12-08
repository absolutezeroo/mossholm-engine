//! The real server plugin and a lightyear client in one process, over the in-memory crossbeam
//! transport with manual time: one `step()` = one `TICK_DURATION` on every app, clients first
//! (same harness as `crates/game_net/tests/client_server.rs`).

#![expect(
    clippy::unwrap_used,
    clippy::panic,
    reason = "test harness outside #[test] functions: a failure must abort the test"
)]

use std::net::{Ipv4Addr, SocketAddr};
use std::time::Duration;

use bevy::platform::time::Instant;
use bevy::prelude::*;
use bevy::time::TimeUpdateStrategy;
use game_net::{
    DEV_PRIVATE_KEY, LocalInputMarker, MoveAction, MoveActionState, NetClientPlugin, PROTOCOL_ID,
    WriteMoveInput,
};
use game_protocol::{ChunkPayload, MoveInput, WorldToClient};
use game_server::{ServerPlugin, ServerWorld, SpawnPoint};
use game_sim::{
    Blocks, LocalTickPlugin, PlayerInput, PrevSimPos, SimPlugin, SimPos, TICK_DURATION, VoxelWorld,
};
use game_voxel::{BlockRegistry, ChunkStorage, LocalPos};
use game_worldgen::WorldGenerator;
use lightyear::crossbeam::CrossbeamIo;
use lightyear::prelude::client::{Client, Connect, Disconnect, LocalTimelineSync, NetcodeClient};
use lightyear::prelude::server::{NetcodeConfig, NetcodeServer, Start};
use lightyear::prelude::{
    Authentication, Connected, Controlled, Link, LinkOf, Linked, MessageReceiver, MessageRegistry,
    PeerAddr, PingConfig, PingManager, Predicted, ReplicationReceiver,
};

const SERVER_ADDR: SocketAddr = SocketAddr::new(std::net::IpAddr::V4(Ipv4Addr::LOCALHOST), 5000);
const MAX_STEPS: usize = 600;
const RADIUS: i32 = 1;

fn worldgen(registry: &BlockRegistry) -> game_content::WorldgenSettings {
    game_content::load_worldgen(include_str!("../../../content/core/worldgen.ron"), registry)
        .unwrap()
}

fn registry() -> BlockRegistry {
    game_content::load_core_pack(
        game_content::test_support::CORE_DIR,
        game_content::test_support::CORE_MANIFEST,
        game_content::test_support::CORE_BLOCK_FILES,
    )
    .unwrap()
}

struct Net {
    server: App,
    client: App,
    /// The `Client` entity in `client`.
    client_entity: Entity,
    /// Its link entity in `server`.
    link: Entity,
    now: Instant,
}

impl Net {
    /// A started server with a small generated world and one connected, synchronized client.
    fn new() -> Self {
        let now = Instant::now();
        let registry = registry();

        let mut server = App::new();
        server.add_plugins((MinimalPlugins, ServerPlugin));
        let generator = WorldGenerator::new(7, &worldgen(&registry), &registry).unwrap();
        ServerWorld::generate(&generator, RADIUS)
            .unwrap()
            .insert_into(&mut server);
        server.insert_resource(Blocks(registry.clone()));
        server.finish();
        server.cleanup();
        let server_entity = server
            .world_mut()
            .spawn(NetcodeServer::new(NetcodeConfig {
                protocol_id: PROTOCOL_ID,
                private_key: DEV_PRIVATE_KEY,
                // Crossbeam has no socket address to check tokens against.
                server_addr_check: false,
                ..default()
            }))
            .id();
        server
            .world_mut()
            .resource_mut::<Time<Real>>()
            .update_with_instant(now);
        server.world_mut().trigger(Start {
            entity: server_entity,
        });
        server.world_mut().flush();

        let mut client = App::new();
        client
            .add_plugins((MinimalPlugins, NetClientPlugin))
            .add_plugins(SimPlugin.build().disable::<LocalTickPlugin>())
            .insert_resource(Blocks(registry))
            .init_resource::<Received>()
            .add_systems(Update, drain_world_messages);
        client.finish();
        client.cleanup();
        let (client_io, server_io) = CrossbeamIo::new_pair();
        let auth = Authentication::Manual {
            server_addr: SERVER_ADDR,
            client_id: 1,
            private_key: DEV_PRIVATE_KEY,
            protocol_id: PROTOCOL_ID,
        };
        let ping = || {
            // Ping every frame: the clock syncs in a few steps.
            PingManager::new(PingConfig {
                ping_interval: Duration::ZERO,
            })
        };
        let client_entity = client
            .world_mut()
            .spawn((
                Client,
                ping(),
                ReplicationReceiver,
                NetcodeClient::new(auth, default()).unwrap(),
                client_io,
            ))
            .id();
        // What the UDP endpoint spawns for a new remote address. No `ReplicationSender`: the
        // server's `Add<LinkOf>` observer must insert it.
        let link = server
            .world_mut()
            .spawn((
                LinkOf {
                    endpoint: server_entity,
                },
                Link::default(),
                PeerAddr(SocketAddr::new(
                    std::net::IpAddr::V4(Ipv4Addr::LOCALHOST),
                    6000,
                )),
                Linked,
                server_io,
                ping(),
            ))
            .id();
        client
            .world_mut()
            .resource_mut::<Time<Real>>()
            .update_with_instant(now);
        client.world_mut().trigger(Connect {
            entity: client_entity,
        });

        let mut net = Self {
            server,
            client,
            client_entity,
            link,
            now,
        };
        net.step_until(|net| {
            net.client
                .world()
                .get::<Connected>(net.client_entity)
                .is_some()
                && net.server.world().get::<Connected>(net.link).is_some()
                && net
                    .client
                    .world()
                    .resource::<LocalTimelineSync>()
                    .is_synced()
        });
        net
    }

    fn step(&mut self) {
        self.now += TICK_DURATION;
        for app in [&mut self.client, &mut self.server] {
            app.insert_resource(TimeUpdateStrategy::ManualInstant(self.now));
            app.update();
        }
    }

    fn steps(&mut self, n: usize) {
        for _ in 0..n {
            self.step();
        }
    }

    fn step_until(&mut self, mut done: impl FnMut(&mut Self) -> bool) {
        for _ in 0..MAX_STEPS {
            if done(&mut *self) {
                return;
            }
            self.step();
        }
        panic!("condition not reached after {MAX_STEPS} steps");
    }

    /// Server: the player entities (those with a simulated position).
    fn server_players(&mut self) -> Vec<(Entity, SimPos)> {
        self.server
            .world_mut()
            .query::<(Entity, &SimPos)>()
            .iter(self.server.world())
            .map(|(e, p)| (e, *p))
            .collect()
    }

    /// Client: waits for its own predicted player and gives it the simulation components the
    /// client crate adds.
    fn own_player(&mut self) -> Entity {
        let find = |net: &mut Self| {
            net.client
                .world_mut()
                .query_filtered::<Entity, (With<Controlled>, With<Predicted>, With<LocalInputMarker>)>()
                .iter(net.client.world())
                .next()
        };
        self.step_until(|net| find(net).is_some());
        let entity = find(self).unwrap();
        self.client
            .world_mut()
            .entity_mut(entity)
            .insert((PlayerInput::default(), PrevSimPos::default()));
        entity
    }
}

/// World messages received by the client so far.
#[derive(Resource, Default)]
struct Received(Vec<WorldToClient>);

/// lightyear clears unread messages in `Last`: read them during the frame.
fn drain_world_messages(
    mut receivers: Query<'_, '_, &mut MessageReceiver<WorldToClient>>,
    mut received: ResMut<'_, Received>,
) {
    for mut receiver in &mut receivers {
        received.0.extend(receiver.receive());
    }
}

#[test]
fn client_receives_every_chunk_and_its_own_player() {
    let mut net = Net::new();
    let expected: Vec<_> = net
        .server
        .world()
        .resource::<VoxelWorld>()
        .chunk_positions()
        .collect();
    net.step_until(|net| net.client.world().resource::<Received>().0.len() >= expected.len());

    let server_world = net.server.world().resource::<VoxelWorld>().clone();
    let received = &net.client.world().resource::<Received>().0;
    assert_eq!(received.len(), expected.len(), "one message per chunk");
    let mut positions = Vec::new();
    for message in received {
        let WorldToClient::ChunkData { pos, payload, .. } = message else {
            panic!("unexpected {message:?}");
        };
        let chunk = match payload {
            ChunkPayload::Uniform(block) => ChunkStorage::Uniform(*block),
            ChunkPayload::Encoded(bytes) => ChunkStorage::decode(bytes.as_bytes()).unwrap(),
        };
        assert!(
            LocalPos::all().all(|l| server_world.block(pos.block(l)) == Some(chunk.get(l))),
            "{pos:?} differs from the server's"
        );
        positions.push(*pos);
    }
    positions.sort();
    assert_eq!(positions, expected, "every chunk of the world, once");

    let player = net.own_player();
    let spawn = net.server.world().resource::<SpawnPoint>().0;
    let players = net.server_players();
    let [(_, pos)] = players.as_slice() else {
        panic!("one player expected: {players:?}");
    };
    // Spawned standing on the surface: without input, it stays there.
    assert_eq!(pos.0, spawn);
    assert_eq!(net.client.world().get::<SimPos>(player), Some(pos));
}

#[test]
fn forward_input_moves_the_player_on_the_server() {
    let mut net = Net::new();
    net.own_player();
    let spawn = net.server.world().resource::<SpawnPoint>().0;
    net.client.add_systems(
        FixedPreUpdate,
        (|mut inputs: Query<'_, '_, &mut MoveActionState, With<LocalInputMarker>>| {
            for mut action in &mut inputs {
                action.0 = MoveAction(MoveInput {
                    yaw: 0,
                    buttons: MoveInput::FORWARD,
                });
            }
        })
        .in_set(WriteMoveInput),
    );
    net.steps(30);

    let players = net.server_players();
    let [(_, pos)] = players.as_slice() else {
        panic!("one player expected: {players:?}");
    };
    // Forward at yaw 0 is -z. The input arrives after a few ticks of input delay; the
    // terrain ahead may stop the player (seed 7: a step up after 0.2 block), so this checks
    // the direction, not the distance. Nothing else moves the player horizontally.
    assert!(pos.0.z < spawn.z, "{pos:?} from {spawn:?}");
    assert_eq!(pos.0.x, spawn.x);
}

/// INV-18: the client never names a chunk. The client -> server messages are the inputs and
/// `ClientIntent` (edit requests: a targeted block, never a chunk to send); a new
/// registration must be reviewed (ChunkAck: bounded, rate limited).
#[test]
fn no_message_lets_a_client_ask_for_a_chunk() {
    let net = Net::new();
    let registry = net.server.world().resource::<MessageRegistry>();
    let names: Vec<_> = (0..)
        .map_while(|id| registry.kind_map.kind(id))
        .filter_map(|kind| registry.kind_map.name(kind))
        .collect();
    assert_eq!(
        names,
        [
            // lightyear's own: clock sync, protocol check, replication metadata.
            "lightyear_sync::ping::message::Ping",
            "lightyear_sync::ping::message::Pong",
            "lightyear::protocol::ProtocolCheck",
            "lightyear_replication::metadata::SenderMetadata",
            // Server -> client only (`NetworkDirection::ServerToClient`).
            "game_protocol::world::WorldToClient",
            // Client -> server: movement inputs, validated by `validate_inputs` and
            // `authorize_controlled_targets`.
            "lightyear_inputs::input_message::InputMessage<lightyear_inputs_native::input_message::NativeStateSequence<game_net::input::MoveAction>>",
            // Client -> server: edit intents, validated by `game_server::edit`.
            "game_protocol::edit::ClientIntent",
        ],
        "{names:#?}"
    );
}

#[test]
fn disconnect_despawns_the_player() {
    let mut net = Net::new();
    net.own_player();
    assert_eq!(net.server_players().len(), 1);
    let entity = net.client_entity;
    net.client.world_mut().trigger(Disconnect { entity });
    net.step_until(|net| net.server_players().is_empty());
    assert!(
        net.server.world().get_entity(net.link).is_err(),
        "the link is gone too"
    );
}
