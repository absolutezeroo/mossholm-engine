//! The client's network systems against a test server in one process: lightyear's in-memory
//! crossbeam transport, manual time, one `step()` = one tick on both apps, client first (the
//! harness of `crates/game_net/tests/client_server.rs`). No rendering: meshes are assets only.
//!
//! The server side is game_net's plugin plus hand-sent messages, so the tests can send what a
//! correct server never would (invalid chunks).

mod edits;
mod streaming;

use std::net::{Ipv4Addr, SocketAddr};

use bevy::platform::time::Instant;
use bevy::prelude::*;
use bevy::time::TimeUpdateStrategy;
use game_net::{NetClientPlugin, NetServerPlugin, PROTOCOL_ID, WorldChannel, replicated_player};
use game_protocol::{ChunkPayload, EncodedChunk, WorldToClient};
use game_sim::{
    Blocks, LocalTickPlugin, PlayerInput, PrevSimPos, SimPlugin, SimPos, TICK_DURATION, VoxelWorld,
    player_bundle,
};
use game_voxel::{BlockId, BlockPos, BlockRegistry, ChunkPos, ChunkRevision, SubBlockPos};
use lightyear::crossbeam::CrossbeamIo;
use lightyear::prelude::client::LocalTimelineSync;
use lightyear::prelude::server::{NetcodeConfig, NetcodeServer, Start};
use lightyear::prelude::{
    Authentication, Connected, Link, LinkOf, Linked, MessageSender, NetworkTarget, PeerAddr,
    PeerId, Replicate, ReplicationSender,
};

use super::view_distance::GrantedViewDistance;
use crate::character::Character;
use crate::player::camera::CameraTarget;
use crate::player::control::LocalPlayer;
use crate::terrain::chunks::{self, ChunkEntities};
use crate::terrain::meshing::{self, MeshQueue, MeshingSettings};

const KEY: [u8; 32] = [3; 32];
const SERVER_ADDR: SocketAddr = SocketAddr::new(std::net::IpAddr::V4(Ipv4Addr::LOCALHOST), 5000);
const CLIENT_ID: u64 = 9;
const MAX_STEPS: usize = 600;

struct Net {
    server: App,
    client: App,
    client_entity: Entity,
    /// The client's link entity in `server`.
    link: Entity,
    now: Instant,
    registry: BlockRegistry,
}

impl Net {
    /// A started test server and the client app, connected and synchronized.
    fn new() -> Self {
        Self::with_client(|_| {})
    }

    /// Same, with `extra` plugins and resources in the client app (before it is finished).
    fn with_client(extra: impl FnOnce(&mut App)) -> Self {
        let now = Instant::now();
        let registry = crate::content::load_core_registry().expect("core content loads");
        let sim = || SimPlugin.build().disable::<LocalTickPlugin>();

        let mut server = App::new();
        server
            .add_plugins((MinimalPlugins, NetServerPlugin))
            .add_plugins(sim())
            .insert_resource(Blocks(registry.clone()));
        server.finish();
        server.cleanup();
        let server_entity = server
            .world_mut()
            .spawn(NetcodeServer::new(NetcodeConfig {
                protocol_id: PROTOCOL_ID,
                private_key: KEY,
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

        // The client as `main` builds it, minus window, rendering, input and camera.
        let mut client = App::new();
        client
            .add_plugins((MinimalPlugins, NetClientPlugin))
            .add_plugins(sim())
            .insert_resource(Blocks(registry.clone()))
            .init_resource::<Assets<Mesh>>()
            .add_plugins((super::plugin, chunks::plugin, meshing::plugin));
        extra(&mut client);
        client.finish();
        client.cleanup();
        let (client_io, server_io) = CrossbeamIo::new_pair();
        let auth = Authentication::Manual {
            server_addr: SERVER_ADDR,
            client_id: CLIENT_ID,
            private_key: KEY,
            protocol_id: PROTOCOL_ID,
        };
        // The same entry point as the UDP client, on another transport.
        let client_entity = {
            let world = client.world_mut();
            let mut commands = world.commands();
            let entity = super::connection::spawn_client(&mut commands, auth, client_io).unwrap();
            world.flush();
            entity
        };
        // What the server's UDP endpoint spawns for a new remote address.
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
                ReplicationSender,
            ))
            .id();
        client
            .world_mut()
            .resource_mut::<Time<Real>>()
            .update_with_instant(now);

        let mut net = Self {
            server,
            client,
            client_entity,
            link,
            now,
            registry,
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

    fn step_until(&mut self, mut done: impl FnMut(&mut Self) -> bool) {
        for _ in 0..MAX_STEPS {
            if done(&mut *self) {
                return;
            }
            self.step();
        }
        panic!("condition not reached after {MAX_STEPS} steps");
    }

    fn send(&mut self, messages: impl IntoIterator<Item = WorldToClient>) {
        let mut sender = self
            .server
            .world_mut()
            .get_mut::<MessageSender<WorldToClient>>(self.link)
            .unwrap();
        for message in messages {
            sender.send::<WorldChannel>(message);
        }
    }

    fn client_world(&self) -> &VoxelWorld {
        self.client.world().resource::<VoxelWorld>()
    }

    fn block(&self, name: &str) -> BlockId {
        self.registry.id_of(name).unwrap()
    }
}

fn uniform(pos: ChunkPos, block: BlockId) -> WorldToClient {
    WorldToClient::ChunkData {
        pos,
        revision: ChunkRevision(0),
        payload: ChunkPayload::Uniform(block),
    }
}

const CENTER: ChunkPos = ChunkPos::new(0, 0, 0);

/// `CENTER` holds one stone block (encoded), its 26 neighbours are air (uniform).
fn one_block_world(stone: BlockId) -> Vec<WorldToClient> {
    let mut chunk = game_voxel::ChunkStorage::default();
    chunk.set(BlockPos::new(5, 5, 5).split().1, stone);
    let mut messages = vec![WorldToClient::ChunkData {
        pos: CENTER,
        revision: ChunkRevision(0),
        payload: ChunkPayload::Encoded(
            EncodedChunk::try_from(chunk.encode_compressed().unwrap()).unwrap(),
        ),
    }];
    for dx in -1..=1 {
        for dy in -1..=1 {
            for dz in -1..=1 {
                if (dx, dy, dz) != (0, 0, 0) {
                    messages.push(uniform(ChunkPos::new(dx, dy, dz), BlockId::AIR));
                }
            }
        }
    }
    messages
}

#[test]
fn received_chunks_are_stored_meshed_and_unloaded() {
    let mut net = Net::new();
    let stone = net.block("core:stone");
    net.send(one_block_world(stone));
    net.step_until(|net| {
        net.client
            .world()
            .resource::<ChunkEntities>()
            .positions()
            .any(|pos| pos == CENTER)
    });
    assert_eq!(net.client_world().chunk_positions().count(), 27);
    assert_eq!(
        net.client_world().block(BlockPos::new(5, 5, 5)),
        Some(stone)
    );
    // The air chunks around it have no faces, hence no mesh; nothing is left to do.
    assert_eq!(net.client.world().resource::<ChunkEntities>().len(), 1);
    assert_eq!(
        net.client.world().resource::<MeshQueue>().counts(),
        (0, 0, 0)
    );

    net.send([WorldToClient::ChunkUnload { pos: CENTER }]);
    net.step_until(|net| net.client_world().chunk_positions().count() == 26);
    assert_eq!(net.client_world().block(BlockPos::new(5, 5, 5)), None);
    assert_eq!(net.client.world().resource::<ChunkEntities>().len(), 0);
    let meshes = net
        .client
        .world_mut()
        .query::<&Mesh3d>()
        .iter(net.client.world())
        .count();
    assert_eq!(meshes, 0, "the mesh entity is despawned");
}

/// Unloads are done a few per frame (never a crossing's hundreds at once), and a chunk sent
/// again after its unload (newer: same ordered channel) cancels the pending unload.
#[test]
fn unloads_are_paced_and_a_newer_chunk_cancels_its_unload() {
    let mut net = Net::new();
    net.client.insert_resource(MeshingSettings {
        min_arrivals_per_frame: 10,
        max_unloads_per_frame: 10,
        ..MeshingSettings::default()
    });
    let row: Vec<ChunkPos> = (0..100).map(|x| ChunkPos::new(x, 0, 0)).collect();
    net.send(row.iter().map(|&pos| uniform(pos, BlockId::AIR)));
    net.step_until(|net| net.client_world().chunk_positions().count() == row.len());
    let kept = row[50];
    net.send(row.iter().map(|&pos| WorldToClient::ChunkUnload { pos }));
    net.send([uniform(kept, BlockId::AIR)]);
    let mut counts = Vec::new();
    net.step_until(|net| {
        let count = net.client_world().chunk_positions().count();
        counts.push(count);
        count == 1
    });
    for pair in counts.windows(2) {
        assert!(pair[0].saturating_sub(pair[1]) <= 10, "{counts:?}");
    }
    let left: Vec<_> = net.client_world().chunk_positions().collect();
    assert_eq!(left, [kept]);
    assert_eq!(
        net.client
            .world()
            .resource::<super::world_sync::WorldInbox>()
            .pending_unloads(),
        0
    );
}

#[test]
fn invalid_chunks_are_dropped_and_the_stream_goes_on() {
    let mut net = Net::new();
    let unknown = BlockId(u16::try_from(net.registry.len()).unwrap());
    let marker = ChunkPos::new(3, 0, 0);
    net.send([
        uniform(ChunkPos::new(0, -10_000, 0), BlockId::AIR),
        uniform(ChunkPos::new(1, 0, 0), unknown),
        WorldToClient::ChunkData {
            pos: ChunkPos::new(2, 0, 0),
            revision: ChunkRevision(0),
            payload: ChunkPayload::Encoded(EncodedChunk::try_from(vec![0xFF; 100]).unwrap()),
        },
        // Unloading an unknown chunk is not an error (ADR 0014).
        WorldToClient::ChunkUnload {
            pos: ChunkPos::new(4, 0, 0),
        },
        // Same ordered channel: once it is stored, the ones before it were handled.
        uniform(marker, BlockId::AIR),
    ]);
    net.step_until(|net| net.client_world().chunk_positions().count() > 0);
    let stored: Vec<_> = net.client_world().chunk_positions().collect();
    assert_eq!(stored, [marker]);
}

/// The server's view distance answer becomes the granted view distance (the fog's), the
/// latest answer winning.
#[test]
fn the_view_distance_answer_is_recorded() {
    let mut net = Net::new();
    let granted = |net: &Net| net.client.world().resource::<GrantedViewDistance>().0;
    assert_eq!(granted(&net), None, "no answer from this test server yet");
    net.send([
        WorldToClient::ViewDistance { chunks: 5 },
        WorldToClient::ViewDistance { chunks: 12 },
    ]);
    net.step_until(|net| granted(net) == Some(12));
    net.step();
    assert_eq!(granted(&net), Some(12), "the latest answer stays");
}

#[test]
fn the_predicted_player_becomes_the_local_player() {
    let mut net = Net::new();
    let feet = SubBlockPos::new(100, 200, 300);
    let link = net.link;
    let server_world = net.server.world_mut();
    server_world.spawn((
        player_bundle(feet),
        replicated_player(link, PeerId::Netcode(CLIENT_ID)),
    ));
    // Another client's player: replicated to us, not predicted.
    server_world.spawn((
        player_bundle(SubBlockPos::new(0, 0, 0)),
        Replicate::to_clients(NetworkTarget::All),
    ));

    let players = |net: &mut Net| {
        net.client
            .world_mut()
            .query_filtered::<Entity, With<SimPos>>()
            .iter(net.client.world())
            .collect::<Vec<_>>()
    };
    net.step_until(|net| players(net).len() == 2);
    let world = net.client.world_mut();
    let mut local = world.query_filtered::<(Entity, &PrevSimPos, &Transform), (
        With<Character>,
        With<LocalPlayer>,
        With<CameraTarget>,
        With<PlayerInput>,
    )>();
    let (local_entity, prev, transform) = local.single(world).unwrap();
    assert_eq!(prev.0, feet, "drawn from where it is, not from the origin");
    assert_eq!(transform.translation, crate::coords::sub_block_to_vec3(feet));

    let remote = players(&mut net)
        .into_iter()
        .find(|&e| e != local_entity)
        .unwrap();
    let world = net.client.world();
    assert!(world.get::<Transform>(remote).is_some() && world.get::<Character>(remote).is_some());
    assert!(world.get::<LocalPlayer>(remote).is_none());
    assert!(
        world.get::<PlayerInput>(remote).is_none(),
        "only the local player is simulated on the client"
    );
}

/// Steps the apps and checks the client simulated exactly one tick: the input checks below
/// read the input of that tick.
fn one_tick(net: &mut Net) {
    let tick = |net: &Net| net.client.world().resource::<game_sim::Tick>().0;
    let before = tick(net);
    net.step();
    assert_eq!(tick(net), before.wrapping_add(1), "one tick per step");
}

/// The sampled input reaches the local player's networked input: a tap released before any
/// tick read the key (jump latch) jumps exactly once, a held jump is sent at every tick.
#[test]
fn input_is_written_for_the_local_player() {
    use game_net::{LocalInputMarker, MoveActionState};
    use game_protocol::MoveInput;

    use crate::player::camera::OrbitCamera;
    use crate::player::control::JumpLatch;

    let mut net = Net::with_client(|app| {
        app.init_resource::<ButtonInput<KeyCode>>()
            .init_resource::<ButtonInput<MouseButton>>()
            .init_resource::<crate::player::aim::TargetedBlock>()
            // Read by `scroll_fly_speed` (fly speed level, ADR 0026 amendment); Bevy's
            // `InputPlugin` would insert them.
            .init_resource::<bevy::input::mouse::AccumulatedMouseScroll>()
            .init_resource::<bevy::input::mouse::MouseScrollPixelsPerLine>()
            .add_plugins(crate::player::control::plugin);
        app.world_mut().spawn(OrbitCamera::default());
    });
    let link = net.link;
    net.server.world_mut().spawn((
        player_bundle(SubBlockPos::new(0, 0, 0)),
        replicated_player(link, PeerId::Netcode(CLIENT_ID)),
    ));
    let find = |net: &mut Net| {
        net.client
            .world_mut()
            .query_filtered::<Entity, With<LocalInputMarker>>()
            .iter(net.client.world())
            .next()
    };
    net.step_until(|net| find(net).is_some());
    let player = find(&mut net).unwrap();

    // Pressed and released between two ticks: only the latch remembers it.
    net.client.world_mut().resource_mut::<JumpLatch>().press();
    one_tick(&mut net);
    let buttons = |net: &Net| {
        net.client
            .world()
            .get::<MoveActionState>(player)
            .unwrap()
            .0
            .0
            .buttons
    };
    assert_eq!(buttons(&net) & MoveInput::JUMP, MoveInput::JUMP);
    one_tick(&mut net);
    assert_eq!(buttons(&net) & MoveInput::JUMP, 0, "a tap jumps once");

    // Held: sent at every tick.
    net.client
        .world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .press(KeyCode::Space);
    for _ in 0..3 {
        one_tick(&mut net);
        assert_eq!(buttons(&net) & MoveInput::JUMP, MoveInput::JUMP);
    }
}

/// F4 detaches the camera where the orbit camera is; while free, the movement keys move the
/// camera and the input is still sent each tick, with no button; F4 again puts the orbit
/// camera back.
#[test]
fn the_free_camera_takes_the_keys_and_gives_the_orbit_camera_back() {
    use bevy::camera_controller::free_camera::FreeCameraState;
    use bevy::input::mouse::{
        AccumulatedMouseMotion, AccumulatedMouseScroll, MouseScrollPixelsPerLine,
    };
    use bevy::input::touch::Touches;
    use game_net::{LocalInputMarker, MoveActionState};
    use game_protocol::MoveInput;

    use crate::player::camera::OrbitCamera;

    let mut net = Net::with_client(|app| {
        app.init_resource::<ButtonInput<KeyCode>>()
            .init_resource::<ButtonInput<MouseButton>>()
            .init_resource::<AccumulatedMouseMotion>()
            .init_resource::<AccumulatedMouseScroll>()
            .init_resource::<MouseScrollPixelsPerLine>()
            .init_resource::<Touches>()
            .init_resource::<crate::player::aim::TargetedBlock>()
            .add_plugins((
                crate::player::camera::plugin,
                crate::player::control::plugin,
                crate::debug::free_camera::plugin,
            ));
        app.world_mut()
            .spawn((Camera::default(), OrbitCamera::default()));
    });
    let link = net.link;
    net.server.world_mut().spawn((
        player_bundle(SubBlockPos::new(0, 0, 0)),
        replicated_player(link, PeerId::Netcode(CLIENT_ID)),
    ));
    let find = |net: &mut Net| {
        net.client
            .world_mut()
            .query_filtered::<Entity, With<LocalInputMarker>>()
            .iter(net.client.world())
            .next()
    };
    net.step_until(|net| find(net).is_some());
    let player = find(&mut net).unwrap();
    let camera = net
        .client
        .world_mut()
        .query_filtered::<Entity, With<OrbitCamera>>()
        .single(net.client.world())
        .unwrap();
    let buttons = |net: &Net| {
        net.client
            .world()
            .get::<MoveActionState>(player)
            .unwrap()
            .0
            .0
            .buttons
    };
    let transform = |net: &Net| *net.client.world().get::<Transform>(camera).unwrap();
    let free = |net: &Net| {
        net.client
            .world()
            .get::<FreeCameraState>(camera)
            .unwrap()
            .enabled
    };
    let tap = |net: &mut Net, key| {
        net.client
            .world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(key);
        one_tick(net);
        net.client
            .world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .reset(key);
    };

    // Attached: W walks.
    net.client
        .world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .press(KeyCode::KeyW);
    one_tick(&mut net);
    assert_eq!(buttons(&net), MoveInput::FORWARD);
    assert!(!free(&net));
    let orbit = transform(&net);
    assert_ne!(orbit, Transform::default(), "the orbit camera was placed");

    // F4 with W still held: the camera is free, the input empty, and W flies the camera.
    tap(&mut net, KeyCode::F4);
    assert!(free(&net));
    assert_eq!(buttons(&net), 0, "the player stands still");
    let state = net.client.world().get::<FreeCameraState>(camera).unwrap();
    let (yaw, pitch, _) = orbit.rotation.to_euler(EulerRot::YXZ);
    assert!((state.yaw - yaw).abs() < 1e-5 && (state.pitch - pitch).abs() < 1e-5);
    for _ in 0..3 {
        one_tick(&mut net);
        assert_eq!(buttons(&net), 0);
    }
    let flown = transform(&net);
    assert!(
        flown.translation.distance(orbit.translation) > 0.1,
        "the free camera moved: {flown:?}"
    );
    assert_eq!(flown.rotation, orbit.rotation, "no mouse, no turn");

    // F4 again: the orbit camera is back where it was (the player did not move), and W walks.
    tap(&mut net, KeyCode::F4);
    assert!(!free(&net));
    assert_eq!(buttons(&net), MoveInput::FORWARD);
    let back = transform(&net);
    assert!(
        back.translation.abs_diff_eq(orbit.translation, 1e-4),
        "{back:?} vs {orbit:?}"
    );
    assert!(back.rotation.abs_diff_eq(orbit.rotation, 1e-6));
}

/// A block change carrying an id outside the registry is never written (INV-16): the cell
/// keeps its block and the chunk is marked stale, since it differs from the server's now.
#[test]
fn a_block_change_with_an_unknown_id_marks_its_chunk_stale() {
    let mut net = Net::new();
    let stone = net.block("core:stone");
    net.send(one_block_world(stone));
    net.step_until(|net| net.client_world().block(BlockPos::new(5, 5, 5)) == Some(stone));
    let unknown = BlockId(u16::try_from(net.registry.len()).unwrap());
    net.send([WorldToClient::BlockChanged {
        pos: BlockPos::new(5, 5, 5),
        block: unknown,
        revision: ChunkRevision(1),
    }]);
    net.step_until(|net| {
        net.client
            .world()
            .resource::<crate::net::world_sync::ChunkRevisions>()
            .stale
            .contains(&CENTER)
    });
    assert_eq!(
        net.client_world().block(BlockPos::new(5, 5, 5)),
        Some(stone)
    );
}
