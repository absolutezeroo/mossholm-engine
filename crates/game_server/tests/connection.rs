//! The real server plugin and a lightyear client in one process, over the in-memory crossbeam
//! transport with manual time: one `step()` = one `TICK_DURATION` on every app, clients first
//! (same harness as `crates/game_net/tests/client_server.rs`).

#![expect(
    clippy::unwrap_used,
    clippy::panic,
    reason = "test harness outside #[test] functions: a failure must abort the test"
)]

use std::collections::BTreeSet;
use std::net::{Ipv4Addr, SocketAddr};
use std::time::Duration;

use bevy::platform::time::Instant;
use bevy::prelude::*;
use bevy::time::TimeUpdateStrategy;
use game_net::{
    DEV_PRIVATE_KEY, IntentChannel, LocalInputMarker, MoveAction, MoveActionState, NetClientPlugin,
    PROTOCOL_ID, WriteMoveInput,
};
use game_protocol::{ChunkPayload, ClientIntent, MoveInput, WorldToClient};
use game_server::streaming::{ChunkStream, Interest, StreamingLimits, message_cost};
use game_server::{ChunkMessages, ServerPlugin, ServerWorld, SpawnPoint};
use game_sim::{
    Blocks, LocalTickPlugin, PlayerInput, PrevSimPos, SimPlugin, SimPos, TICK_DURATION, VoxelWorld,
};
use game_voxel::{BlockRegistry, ChunkPos, ChunkStorage, LocalPos, SUB_BLOCK_UNITS, SubBlockPos};
use game_worldgen::WorldGenerator;
use lightyear::crossbeam::CrossbeamIo;
use lightyear::prelude::client::{Client, Connect, Disconnect, LocalTimelineSync, NetcodeClient};
use lightyear::prelude::server::{NetcodeConfig, NetcodeServer, Start};
use lightyear::prelude::{
    Authentication, Connected, Controlled, ControlledBy, Link, LinkOf, Linked, MessageReceiver,
    MessageRegistry, MessageSender, PeerAddr, PingConfig, PingManager, Predicted,
    ReplicationReceiver,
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
    /// A started server with a small generated world and one connected, synchronized client
    /// that acknowledges every chunk it receives.
    fn new() -> Self {
        Self::with(StreamingLimits::default(), true)
    }

    /// Same, with the server's streaming `limits`, the client acknowledging chunks if
    /// `auto_ack`.
    fn with(limits: StreamingLimits, auto_ack: bool) -> Self {
        let now = Instant::now();
        let registry = registry();

        let mut server = App::new();
        server.add_plugins((MinimalPlugins, ServerPlugin));
        let generator = WorldGenerator::new(7, &worldgen(&registry), &registry).unwrap();
        ServerWorld::generate(&generator, RADIUS)
            .unwrap()
            .insert_into(&mut server);
        server
            .insert_resource(Blocks(registry.clone()))
            .insert_resource(limits);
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
            .insert_resource(Received {
                auto_ack,
                ..default()
            })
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

    /// Server: the chunk of the spawn point.
    fn spawn_chunk(&self) -> ChunkPos {
        self.server
            .world()
            .resource::<SpawnPoint>()
            .0
            .block()
            .chunk()
    }

    /// Server: its world's chunks in the cylinder `interest` around `centre`.
    fn wanted(&self, interest: Interest, centre: ChunkPos) -> BTreeSet<ChunkPos> {
        let world = self.server.world().resource::<VoxelWorld>();
        interest
            .wanted(centre)
            .into_iter()
            .filter(|&pos| world.chunk(pos).is_some())
            .collect()
    }

    /// Server: the client's chunk stream.
    fn stream(&self) -> ChunkStream {
        self.server
            .world()
            .get::<ChunkStream>(self.link)
            .unwrap()
            .clone()
    }

    /// Client: what it holds (received and not unloaded) and how many `ChunkData` it got.
    fn received(&self) -> (BTreeSet<ChunkPos>, usize) {
        let received = self.client.world().resource::<Received>();
        (received.held(), received.chunk_data())
    }

    /// Client: sends `ChunkAck`s with these counts, in one frame.
    fn ack(&mut self, counts: &[u16]) {
        let mut sender = self
            .client
            .world_mut()
            .get_mut::<MessageSender<ClientIntent>>(self.client_entity)
            .unwrap();
        for &count in counts {
            sender.send::<IntentChannel>(ClientIntent::ChunkAck { count });
        }
    }

    /// Server: moves the client's player to `feet` (an admin teleport).
    fn teleport(&mut self, feet: SubBlockPos) {
        let link = self.link;
        let world = self.server.world_mut();
        let player = world
            .query::<(Entity, &ControlledBy)>()
            .iter(world)
            .find(|(_, owner)| owner.owner == link)
            .map(|(player, _)| player)
            .unwrap();
        world.get_mut::<SimPos>(player).unwrap().0 = feet;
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
struct Received {
    messages: Vec<WorldToClient>,
    /// Acknowledge the chunks of each frame, as the real client does.
    auto_ack: bool,
    /// A modified client: every frame, acknowledge this many chunks, received or not.
    flood_ack: Option<u16>,
}

impl Received {
    /// The chunks the client holds: received and not unloaded since.
    fn held(&self) -> BTreeSet<ChunkPos> {
        let mut held = BTreeSet::new();
        for message in &self.messages {
            match message {
                WorldToClient::ChunkData { pos, .. } => {
                    held.insert(*pos);
                }
                WorldToClient::ChunkUnload { pos } => {
                    held.remove(pos);
                }
                _ => {}
            }
        }
        held
    }

    fn chunk_data(&self) -> usize {
        self.messages
            .iter()
            .filter(|m| matches!(m, WorldToClient::ChunkData { .. }))
            .count()
    }

    fn unloads(&self) -> usize {
        self.messages
            .iter()
            .filter(|m| matches!(m, WorldToClient::ChunkUnload { .. }))
            .count()
    }
}

/// lightyear clears unread messages in `Last`: read them during the frame.
fn drain_world_messages(
    mut receivers: Query<
        '_,
        '_,
        (
            &mut MessageReceiver<WorldToClient>,
            &mut MessageSender<ClientIntent>,
        ),
    >,
    mut received: ResMut<'_, Received>,
) {
    for (mut receiver, mut sender) in &mut receivers {
        let before = received.chunk_data();
        received.messages.extend(receiver.receive());
        let count = u16::try_from(received.chunk_data() - before).unwrap();
        if received.auto_ack && count > 0 {
            sender.send::<IntentChannel>(ClientIntent::ChunkAck { count });
        }
        if let Some(count) = received.flood_ack {
            sender.send::<IntentChannel>(ClientIntent::ChunkAck { count });
        }
    }
}

#[test]
fn client_receives_its_chunks_nearest_first_and_its_own_player() {
    let mut net = Net::new();
    let centre = net.spawn_chunk();
    let expected: Vec<_> = net.wanted(Interest::DEFAULT, centre).into_iter().collect();
    net.step_until(|net| {
        net.client.world().resource::<Received>().messages.len() >= expected.len()
    });

    let server_world = net.server.world().resource::<VoxelWorld>().clone();
    let received = &net.client.world().resource::<Received>().messages;
    assert_eq!(received.len(), expected.len(), "one message per chunk");
    let mut positions: Vec<ChunkPos> = Vec::new();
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
    let distance = |pos: &ChunkPos| game_server::streaming::distance_squared(centre, *pos);
    assert!(
        positions.is_sorted_by_key(distance),
        "nearest first: {positions:?}"
    );
    positions.sort();
    assert_eq!(
        positions, expected,
        "every chunk of the world in the cylinder, once"
    );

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

/// ADR 0014, step S2: the window is never exceeded, an ack frees at most the chunks in flight
/// (the excess is counted and ignored), and a flood of acks in one frame is bounded.
#[test]
fn window_is_never_exceeded_and_excess_acks_are_ignored() {
    let limits = StreamingLimits {
        window: 4,
        // Counted, not throttled: this test is about the window.
        ack_abuse_threshold: 65_536,
        ..StreamingLimits::default()
    };
    let mut net = Net::with(limits, false);
    net.steps(20);
    assert_eq!(net.received().1, 4, "4 chunks, then nothing without an ack");
    assert_eq!(net.stream().chunks().in_flight_len(), 4);

    net.ack(&[2]);
    net.steps(20);
    assert_eq!(net.received().1, 6, "2 slots freed, 2 more chunks");
    assert_eq!(net.stream().chunks().in_flight_len(), 4);

    // 4 in flight: 996 of this ack are excess. It cannot open the window wider.
    net.ack(&[1000]);
    net.steps(20);
    let stream = net.stream();
    assert_eq!(stream.excess_acks, 996);
    assert_eq!(stream.acked, 6);
    assert_eq!(net.received().1, 10);
    assert_eq!(stream.chunks().in_flight_len(), 4);

    // A flood of acks: at most a window of them is read per frame, every ack past the
    // chunks in flight is wasted, and the window still holds.
    net.ack(&[1; 50]);
    net.steps(20);
    let flooded = net.stream();
    assert_eq!(flooded.acked, 10);
    assert_eq!(
        (flooded.excess_acks - stream.excess_acks) + flooded.dropped_acks,
        46
    );
    assert!(flooded.dropped_acks > 0, "per-frame cap");
    assert_eq!(flooded.chunks().in_flight_len(), 4);
    assert_eq!(net.received().1, 14);
}

/// ADR 0014, step S2: leaving the spawn chunk unloads what leaves the retained cylinder
/// (R + 2) and keeps the rest (hysteresis); coming back streams the unloaded chunks again.
#[test]
fn crossing_chunks_streams_and_unloads_with_hysteresis() {
    let interest = Interest::new(2, 1).unwrap();
    let mut net = Net::with(
        StreamingLimits {
            interest,
            window: 8,
            ..StreamingLimits::default()
        },
        true,
    );
    let spawn = net.server.world().resource::<SpawnPoint>().0;
    let home = net.spawn_chunk();
    let first = net.wanted(interest, home);
    assert!(first.len() > 8, "several windows");
    net.step_until(|net| net.received().0 == first);

    // Four chunks east, out of the generated world (x <= 1): the player freezes there, no
    // chunk exists to send, the far side of the island is unloaded, the near side is kept.
    let east = ChunkPos::new(home.x + 4, home.y, home.z);
    let block = SUB_BLOCK_UNITS * 32;
    net.teleport(SubBlockPos::new(spawn.x + 4 * block, spawn.y, spawn.z));
    let retained = interest.retained();
    let kept: BTreeSet<_> = first
        .iter()
        .copied()
        .filter(|&pos| retained.contains(east, pos))
        .collect();
    assert!(!kept.is_empty() && kept.len() < first.len());
    assert!(
        kept.iter().all(|&pos| !interest.contains(east, pos)),
        "kept only by the hysteresis"
    );
    let unloaded = first.len() - kept.len();
    net.step_until(|net| net.received().0 == kept);
    assert_eq!(
        net.client.world().resource::<Received>().unloads(),
        unloaded
    );
    net.steps(10);
    assert_eq!(net.received().0, kept, "nothing more");

    // Back home: the unloaded chunks are queued and sent again, nearest first.
    let sent = net.received().1;
    net.teleport(spawn);
    net.step_until(|net| net.received().0 == first);
    assert_eq!(net.received().1, sent + unloaded);
    let stream = net.stream();
    assert_eq!((stream.excess_acks, stream.dropped_acks), (0, 0));
}

/// A modified client acknowledges a full window every frame without reading anything: the
/// window no longer limits it, the server-side byte budget does (each tick sends at most the
/// budget plus one chunk of overdraft, and some ticks stop on the budget with room left in the
/// window), and its excess acks throttle the link to an eighth of the budget.
#[test]
fn a_client_acking_everything_instantly_gets_the_byte_budget_then_is_throttled() {
    let (window, rate) = (8_u16, 4096_u64);
    let mut net = Net::with(
        StreamingLimits {
            interest: Interest::DEFAULT,
            window: usize::from(window),
            bytes_per_tick: 4096,
            burst_bytes: 4096,
            ack_abuse_threshold: 40,
        },
        // No ack while connecting: at most a window is sent before the flood starts.
        false,
    );
    let costs: Vec<u64> = net
        .server
        .world()
        .resource::<ChunkMessages>()
        .0
        .values()
        .map(|m| message_cost(m) as u64)
        .collect();
    let largest = *costs.iter().max().unwrap();
    assert!(
        costs.iter().sum::<u64>() > 10 * rate,
        "the world outlasts the budget"
    );
    net.client.world_mut().resource_mut::<Received>().flood_ack = Some(window);
    let mut before = net.stream();
    assert!(!before.throttled());
    let (mut budget_bound, mut throttled_bytes) = (0, 0);
    for _ in 0..120 {
        net.step();
        let after = net.stream();
        let sent = after.sent_bytes - before.sent_bytes;
        let budget = if before.throttled() { rate / 8 } else { rate };
        // At most the budget of one tick, plus one chunk of overdraft (never split).
        assert!(sent <= budget + largest, "{sent} > {budget} + {largest}");
        let chunks = after.chunks();
        assert!(chunks.in_flight_len() <= usize::from(window));
        // Stopped by the budget: chunks left to send and room in the window.
        if !after.throttled()
            && chunks.queued_len() > 0
            && chunks.in_flight_len() < usize::from(window)
        {
            budget_bound += 1;
        }
        if before.throttled() {
            throttled_bytes += sent;
        }
        before = after;
    }
    assert!(
        budget_bound > 0,
        "the budget, not the window, bounded a tick"
    );
    assert!(before.throttled(), "excess acks past the threshold");
    assert!(before.excess_acks + before.dropped_acks >= 40);
    assert!(
        throttled_bytes > 0,
        "a throttled link is slowed, not stopped"
    );
}
