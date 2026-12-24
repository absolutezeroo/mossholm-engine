//! The client's network systems against a test server in one process: lightyear's in-memory
//! crossbeam transport, manual time, one `step()` = one tick on both apps, client first (the
//! harness of `crates/game_net/tests/client_server.rs`). No rendering: meshes are assets only.
//!
//! The server side is game_net's plugin plus hand-sent messages, so the tests can send what a
//! correct server never would (invalid chunks).

mod appearance;
mod conditions;
mod edits;
mod freeze;
mod harness;
mod inspector;
mod interest;
mod moving_edits;
mod players;
mod registry;
mod session;
mod streaming;

use bevy::platform::time::Instant;
use bevy::prelude::*;
use bevy::time::TimeUpdateStrategy;
use game_net::{NetServerPlugin, PreGameChannel, WorldChannel, replicated_player};
use game_protocol::{
    ChunkPayload, EncodedChunk, PreGameToClient, PreGameToServer, RegistrySnapshot,
    SnapshotPayload, WireContentHash, WorldToClient,
};
use game_sim::{
    Blocks, LocalTickPlugin, PlayerInput, PrevSimPos, SimPlugin, SimPos, TICK_DURATION, VoxelWorld,
    player_bundle,
};
use game_voxel::{BlockId, BlockPos, BlockRegistry, ChunkPos, ChunkRevision, SubBlockPos};
use lightyear::crossbeam::CrossbeamIo;
use lightyear::prelude::client::LocalTimelineSync;
use lightyear::prelude::server::Start;
use lightyear::prelude::{
    Connected, Link, LinkOf, Linked, MessageSender, NetworkTarget, PeerAddr, PeerId, Replicate,
    ReplicationSender,
};

use super::ClientPhase;
use super::view_distance::GrantedViewDistance;
use crate::AppState;
use crate::character::Character;
use crate::player::camera::CameraTarget;
use crate::player::control::LocalPlayer;
use crate::terrain::chunks::ChunkEntities;
use crate::terrain::meshing::{MeshQueue, MeshingSettings};
use harness::{MAX_STEPS, authentication, client_app, netcode_server, peer_addr};

const CLIENT_ID: u64 = 9;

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
        let mut net = Self::connected(extra);
        net.complete_handshake();
        net
    }

    /// Connected and synchronized, before the pre-game handshake: the client has no registry
    /// yet (step N8-5).
    fn connected(extra: impl FnOnce(&mut App)) -> Self {
        let now = Instant::now();
        let registry = crate::content::load_shipped_registry().expect("shipped content loads");

        let mut server = App::new();
        server
            .add_plugins((MinimalPlugins, NetServerPlugin))
            .add_plugins(SimPlugin.build().disable::<LocalTickPlugin>())
            .insert_resource(Blocks(registry.clone()));
        server.finish();
        server.cleanup();
        let server_entity = server.world_mut().spawn(netcode_server()).id();
        server
            .world_mut()
            .resource_mut::<Time<Real>>()
            .update_with_instant(now);
        server.world_mut().trigger(Start {
            entity: server_entity,
        });
        server.world_mut().flush();

        let mut client = client_app(extra);
        let (client_io, server_io) = CrossbeamIo::new_pair();
        let auth = authentication(CLIENT_ID);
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
                PeerAddr(peer_addr(6000)),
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

    /// The server's half of the pre-game handshake, by hand (this server is lightyear alone):
    /// it announces the registry's hash and sends its snapshot; the client requests it,
    /// verifies it, installs it and answers `Ready` (steps N8-5 and N8-6). Before that the
    /// client reads no world message.
    fn complete_handshake(&mut self) {
        let built = game_content::build_snapshot(&self.registry).unwrap();
        let content_hash = WireContentHash(built.hash.0);
        self.send_pre_game(PreGameToClient::Announce { content_hash });
        // Ordered channel: the snapshot arrives after the announcement, so after the
        // client's request (it ignores an unrequested one).
        self.send_pre_game(PreGameToClient::Snapshot(RegistrySnapshot {
            decompressed_len: built.preimage_len,
            payload: SnapshotPayload::try_from(built.compressed).unwrap(),
        }));
        self.step_until(|net| net.client.world().contains_resource::<Blocks>());
        assert_eq!(
            *net_phase(&self.client),
            ClientPhase::InGame,
            "installed once in game"
        );
    }

    /// Server: sends `message` to the client on the pre-game channel.
    fn send_pre_game(&mut self, message: PreGameToClient) {
        self.server
            .world_mut()
            .get_mut::<MessageSender<PreGameToClient>>(self.link)
            .unwrap()
            .send::<PreGameChannel>(message);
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

/// The client's top-level state.
fn app_state(client: &App) -> AppState {
    *client.world().resource::<State<AppState>>().get()
}

/// The client's phase with the server.
fn net_phase(client: &App) -> &ClientPhase {
    client.world().resource::<State<ClientPhase>>().get()
}

fn uniform(pos: ChunkPos, block: BlockId) -> WorldToClient {
    WorldToClient::ChunkData {
        pos,
        revision: ChunkRevision(0),
        payload: ChunkPayload::Uniform(block),
        parts: None,
        sky: game_protocol::SkyMask::Open,
        fluids: None,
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
        parts: None,
        sky: game_protocol::SkyMask::Open,
        fluids: None,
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
    let stone = net.block("mossholm_survival:stone");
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
    let marker = ChunkPos::new(3, 0, 0);
    net.send([
        uniform(ChunkPos::new(0, -10_000, 0), BlockId::AIR),
        WorldToClient::ChunkData {
            pos: ChunkPos::new(2, 0, 0),
            revision: ChunkRevision(0),
            payload: ChunkPayload::Encoded(EncodedChunk::try_from(vec![0xFF; 100]).unwrap()),
            parts: None,
            sky: game_protocol::SkyMask::Open,
            fluids: None,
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
    assert_eq!(
        transform.translation,
        crate::coords::sub_block_to_vec3(feet)
    );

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

/// Step N8-6b (ADR 0012, decision D11): the registry is the server's, so a block id outside
/// it, in a chunk, a block change or an edit refusal, is invalid server data: nothing of it is written, nothing
/// after it is applied, and the client disconnects itself.
#[test]
fn a_block_id_outside_the_registry_disconnects_the_client() {
    use lightyear::prelude::client::Disconnected;

    for case in [
        "chunk",
        "block change",
        "edit refusal",
        "cell change",
        "fluid change",
        "refusal's fluid",
        "refusal's second part",
    ] {
        let mut net = Net::new();
        let stone = net.block("mossholm_survival:stone");
        net.send(one_block_world(stone));
        net.step_until(|net| net.client_world().block(BlockPos::new(5, 5, 5)) == Some(stone));
        let unknown = BlockId(u16::try_from(net.registry.len()).unwrap());
        let after = ChunkPos::new(10, 0, 0);
        let invalid = match case {
            "chunk" => uniform(ChunkPos::new(9, 0, 0), unknown),
            "block change" => WorldToClient::BlockChanged {
                pos: BlockPos::new(5, 5, 5),
                block: unknown,
                revision: ChunkRevision(1),
            },
            "edit refusal" => WorldToClient::EditAck {
                seq: 0,
                result: game_protocol::EditResult::Rejected {
                    pos: BlockPos::new(5, 5, 5),
                    actual: unknown,
                    actual_second: BlockId::AIR,
                    actual_fluid: BlockId::AIR,
                },
            },
            // Step M4: a second part is checked like a block.
            "cell change" => WorldToClient::CellChanged {
                pos: BlockPos::new(5, 5, 5),
                first: stone,
                second: unknown,
                revision: ChunkRevision(1),
            },
            // Step W5: and a fluid.
            "fluid change" => WorldToClient::FluidsChanged {
                chunk: CENTER,
                revision: ChunkRevision(1),
                cells: fluid_cells(&[(BlockPos::new(1, 1, 1), unknown)]),
            },
            "refusal's fluid" => WorldToClient::EditAck {
                seq: 0,
                result: game_protocol::EditResult::Rejected {
                    pos: BlockPos::new(5, 5, 5),
                    actual: BlockId::AIR,
                    actual_second: BlockId::AIR,
                    actual_fluid: unknown,
                },
            },
            _ => WorldToClient::EditAck {
                seq: 0,
                result: game_protocol::EditResult::Rejected {
                    pos: BlockPos::new(5, 5, 5),
                    actual: stone,
                    actual_second: unknown,
                    actual_fluid: BlockId::AIR,
                },
            },
        };
        net.send([invalid, uniform(after, BlockId::AIR)]);
        net.step_until(|net| {
            net.client
                .world()
                .get::<Disconnected>(net.client_entity)
                .is_some()
        });
        // Checked in the frame of the disconnection, before the session's reset.
        let world = net.client_world();
        assert!(world.chunk(ChunkPos::new(9, 0, 0)).is_none());
        assert!(world.chunk(after).is_none(), "nothing after it is applied");
        assert_eq!(world.block(BlockPos::new(5, 5, 5)), Some(stone));
        // A lost connection ends the session (ADR 0028): back to the title, world reset.
        net.step_until(|net| app_state(&net.client) == AppState::Title);
        assert_eq!(net.client_world().len(), 0);
        // The cause the client found, not the disconnection it led to (the first wins).
        let notice = net.client.world().resource::<crate::MenuNotice>();
        assert!(
            notice.0.contains("invalid world data"),
            "{case}: {notice:?}"
        );
    }
}

/// A host that ignores the window is left, the player told why, before it takes all the memory
/// (audit A40). Failed before: the queue had no bound.
#[test]
fn a_server_that_floods_the_inbox_is_left() {
    let mut net = Net::new();
    net.client.insert_resource(MeshingSettings {
        max_inbox_mib: 1,
        arrival_budget_ms: 0.0,
        min_arrivals_per_frame: 1,
        ..MeshingSettings::default()
    });
    // Small on the wire; in memory each takes the room of the largest message, over 128 bytes.
    net.send((0..10_000).map(|x| WorldToClient::ChunkUnload {
        pos: ChunkPos::new(x, 0, 0),
    }));
    net.step_until(|net| app_state(&net.client) == AppState::Title);
    let notice = net.client.world().resource::<crate::MenuNotice>();
    assert!(notice.0.contains("more world data"), "{notice:?}");
}

/// The unloads wait for their turn, a few per frame: those of chunks never sent would pile up
/// without end (audit A40).
#[test]
fn an_unload_of_a_chunk_not_held_is_not_kept() {
    let mut net = Net::new();
    net.client.insert_resource(MeshingSettings {
        arrival_budget_ms: 100.0,
        min_arrivals_per_frame: 1,
        max_unloads_per_frame: 1,
        ..MeshingSettings::default()
    });
    net.send((0..100).map(|x| WorldToClient::ChunkUnload {
        pos: ChunkPos::new(x, 0, 0),
    }));
    net.send([uniform(CENTER, BlockId::AIR)]);
    net.step_until(|net| net.client_world().chunk_positions().count() == 1);
    let inbox = net
        .client
        .world()
        .resource::<super::world_sync::WorldInbox>();
    assert_eq!(inbox.pending_unloads(), 0);
}

/// A `FluidsChanged`'s cells.
fn fluid_cells(
    cells: &[(BlockPos, BlockId)],
) -> game_protocol::BoundedList<game_protocol::ChangedCell, { game_protocol::MAX_CHANGED_CELLS }> {
    let cells = cells
        .iter()
        .map(|&(pos, block)| game_protocol::ChangedCell {
            index: u16::try_from(pos.split().1.index()).unwrap(),
            block,
        });
    game_protocol::BoundedList::new(cells.collect()).unwrap()
}

/// Step W5 (ADR 0047): a chunk arrives with its fluids; a block change displaces the fluid of
/// its cell without a message for it, and a break leaves it; `FluidsChanged` writes the layer,
/// its cells each one revision; a fluid the cell cannot hold is dropped and the chunk stale.
#[test]
fn the_servers_fluids_are_applied() {
    let mut net = Net::new();
    let stone = net.block("mossholm_survival:stone");
    let source = net
        .registry
        .resolve_name("mossholm_survival:water")
        .and_then(|full| net.registry.id_of(&full))
        .unwrap();
    let mut messages = one_block_world(stone);
    let mut sea = uniform(CENTER, BlockId::AIR);
    if let WorldToClient::ChunkData { fluids, .. } = &mut sea {
        *fluids = Some(ChunkPayload::Uniform(source));
    }
    messages.push(sea);
    let (a, b, c) = (
        BlockPos::new(1, 1, 1),
        BlockPos::new(2, 1, 1),
        BlockPos::new(3, 1, 1),
    );
    let block = |pos, block, revision| WorldToClient::BlockChanged {
        pos,
        block,
        revision: ChunkRevision(revision),
    };
    messages.extend([
        block(a, stone, 1),
        block(b, stone, 2),
        block(b, BlockId::AIR, 3),
        WorldToClient::FluidsChanged {
            chunk: CENTER,
            revision: ChunkRevision(5),
            cells: fluid_cells(&[(b, source), (c, BlockId::AIR)]),
        },
    ]);
    net.send(messages);
    let revision = |net: &Net| {
        let revisions = net
            .client
            .world()
            .resource::<super::world_sync::ChunkRevisions>();
        revisions.get(CENTER)
    };
    net.step_until(|net| revision(net) == Some(ChunkRevision(5)));
    let world = net.client_world();
    assert_eq!(
        [a, b, c].map(|pos| world.fluid(pos)),
        [Some(BlockId::AIR), Some(source), Some(BlockId::AIR)]
    );
    assert_eq!(world.fluid(BlockPos::new(9, 9, 9)), Some(source));
    let stale = |net: &Net| {
        let revisions = net
            .client
            .world()
            .resource::<super::world_sync::ChunkRevisions>();
        revisions.stale().contains(&CENTER)
    };
    assert!(!stale(&net));

    // Into the stone at `a`, and a block that is no fluid at `c`: neither is written.
    for (pos, fluid) in [(a, source), (c, stone)] {
        net.send([WorldToClient::FluidsChanged {
            chunk: CENTER,
            revision: ChunkRevision(6),
            cells: fluid_cells(&[(pos, fluid)]),
        }]);
    }
    net.step_until(|net| stale(net));
    for _ in 0..5 {
        net.step();
    }
    let world = net.client_world();
    assert_eq!(
        [a, c].map(|pos| world.fluid(pos)),
        [Some(BlockId::AIR); 2],
        "nothing the cells cannot hold is written"
    );
}

/// Step M4: a `CellChanged` whose two known parts make no cell (two stone blocks) is
/// dropped: the cell keeps its block, the connection lives, and later messages apply.
#[test]
fn a_cell_change_with_parts_that_make_no_cell_is_dropped() {
    let mut net = Net::new();
    let stone = net.block("mossholm_survival:stone");
    net.send(one_block_world(stone));
    net.step_until(|net| net.client_world().block(BlockPos::new(5, 5, 5)) == Some(stone));
    let after = ChunkPos::new(10, 0, 0);
    net.send([
        WorldToClient::CellChanged {
            pos: BlockPos::new(5, 5, 5),
            first: stone,
            second: stone,
            revision: ChunkRevision(1),
        },
        uniform(after, BlockId::AIR),
    ]);
    net.step_until(|net| net.client_world().chunk(after).is_some());
    let world = net.client_world();
    assert_eq!(
        world.cell(BlockPos::new(5, 5, 5)),
        Some(game_voxel::Cell::single(stone))
    );
}

/// A client leaving a server after five seconds without its content or its player.
fn impatient(client: &mut App) {
    client.insert_resource(super::connection::ConnectionSettings {
        pre_game_timeout_ms: 5_000,
        ..Default::default()
    });
}

/// Step N8-5: connected to a server that never announces its content, the client runs with
/// no registry (nothing that reads it runs, nothing panics), waits in `AwaitingAnnounce`, and
/// leaves at its pre-game timeout.
#[test]
fn a_client_waits_for_the_announcement_then_leaves_a_silent_server() {
    use lightyear::prelude::client::Disconnected;

    let mut net = Net::connected(impatient);
    // Two seconds of a five-second timeout (connecting took fewer than 90 steps): still
    // waiting, so the timeout, not something else, ends it below.
    for _ in 0..60 {
        net.step();
    }
    assert_eq!(*net_phase(&net.client), ClientPhase::AwaitingAnnounce);
    assert!(!net.client.world().contains_resource::<Blocks>());
    net.step_until(|net| {
        net.client
            .world()
            .get::<Disconnected>(net.client_entity)
            .is_some()
    });
    net.step();
    net.step_until(|net| app_state(&net.client) == AppState::Title);
}

/// A server that takes the client's `Ready` and then neither creates its player nor says why
/// (this one never does): the client leaves at the same deadline, and the title says so. It
/// stayed on the loading screen for ever.
#[test]
fn a_client_whose_player_never_comes_leaves_at_its_deadline() {
    let mut net = Net::with_client(impatient);
    assert_eq!(*net_phase(&net.client), ClientPhase::InGame);
    net.step_until(|net| app_state(&net.client) == AppState::Title);
    let notice = net.client.world().resource::<crate::MenuNotice>();
    assert!(
        notice.0.contains("did not let you into the world"),
        "{notice:?}"
    );
}

/// The deadline ends when the player is there: a session is never cut by it later.
#[test]
fn the_entry_deadline_ends_once_the_player_is_there() {
    let mut net = Net::with_client(impatient);
    net.client.world_mut().spawn(LocalPlayer);
    // Ten seconds of a five-second deadline.
    for _ in 0..300 {
        net.step();
    }
    assert_eq!(app_state(&net.client), AppState::Session);
    assert_eq!(*net_phase(&net.client), ClientPhase::InGame);
}

/// Step N8-5: the handshake installs the registry; leaving the server removes it.
#[test]
fn the_registry_is_installed_in_game_and_removed_when_the_client_leaves() {
    use lightyear::prelude::client::Disconnect;

    let mut net = Net::new();
    assert_eq!(*net_phase(&net.client), ClientPhase::InGame);
    // The snapshot carries no types until step B1-5.
    assert_eq!(
        net.client.world().resource::<Blocks>().0,
        net.registry.without_aliases()
    );
    let entity = net.client_entity;
    net.client.world_mut().trigger(Disconnect { entity });
    net.step_until(|net| app_state(&net.client) == AppState::Title);
    net.step();
    assert!(!net.client.world().contains_resource::<Blocks>());
}

/// Server: the `Ready`s received.
#[derive(Resource, Default)]
struct ReadyCount(usize);

fn count_ready(
    mut links: Query<'_, '_, &mut lightyear::prelude::MessageReceiver<PreGameToServer>>,
    mut count: ResMut<'_, ReadyCount>,
) {
    for mut receiver in &mut links {
        count.0 += receiver
            .receive()
            .filter(|message| matches!(message, PreGameToServer::Ready { .. }))
            .count();
    }
}

/// Step N8-5, review: an announcement once the registry is installed is out of turn: the
/// client keeps its registry and answers no second `Ready`.
#[test]
fn a_second_announcement_is_ignored() {
    let mut net = Net::connected(|_| {});
    net.server
        .init_resource::<ReadyCount>()
        .add_systems(Update, count_ready);
    net.complete_handshake();
    net.step_until(|net| net.server.world().resource::<ReadyCount>().0 == 1);
    let content_hash = WireContentHash([7; 32]);
    net.server
        .world_mut()
        .get_mut::<MessageSender<PreGameToClient>>(net.link)
        .unwrap()
        .send::<PreGameChannel>(PreGameToClient::Announce { content_hash });
    for _ in 0..30 {
        net.step();
    }
    assert_eq!(net.server.world().resource::<ReadyCount>().0, 1);
    assert_eq!(*net_phase(&net.client), ClientPhase::InGame);
    // The snapshot carries no types until step B1-5.
    assert_eq!(
        net.client.world().resource::<Blocks>().0,
        net.registry.without_aliases()
    );
}

/// Step N8-6: a snapshot whose content is not the announced one (a well-formed snapshot of
/// another registry) is refused: the client installs nothing and disconnects itself.
#[test]
fn a_tampered_snapshot_disconnects_the_client() {
    use lightyear::prelude::client::Disconnected;

    let mut net = Net::connected(|_| {});
    let announced = game_content::content_hash(&net.registry);
    let air_only = BlockRegistry::new(vec![game_voxel::BlockDef {
        name: game_voxel::AIR_NAME.to_owned(),
        flags: game_voxel::BlockFlags::default(),
        color: [0; 3],
    }])
    .unwrap();
    let other = game_content::build_snapshot(&air_only).unwrap();
    net.send_pre_game(PreGameToClient::Announce {
        content_hash: WireContentHash(announced.0),
    });
    net.send_pre_game(PreGameToClient::Snapshot(RegistrySnapshot {
        decompressed_len: other.preimage_len,
        payload: SnapshotPayload::try_from(other.compressed).unwrap(),
    }));
    net.step_until(|net| {
        net.client
            .world()
            .get::<Disconnected>(net.client_entity)
            .is_some()
    });
    net.step();
    assert!(!net.client.world().contains_resource::<Blocks>());
    net.step_until(|net| app_state(&net.client) == AppState::Title);
}

/// The snapshot of a registry holding air alone: well formed, and never the core's.
fn air_only_snapshot() -> RegistrySnapshot {
    let air_only = BlockRegistry::new(vec![game_voxel::BlockDef {
        name: game_voxel::AIR_NAME.to_owned(),
        flags: game_voxel::BlockFlags::default(),
        color: [0; 3],
    }])
    .unwrap();
    let built = game_content::build_snapshot(&air_only).unwrap();
    RegistrySnapshot {
        decompressed_len: built.preimage_len,
        payload: SnapshotPayload::try_from(built.compressed).unwrap(),
    }
}

/// The shipped registry's announcement and snapshot.
fn shipped_handshake(registry: &BlockRegistry) -> (PreGameToClient, PreGameToClient) {
    let built = game_content::build_snapshot(registry).unwrap();
    (
        PreGameToClient::Announce {
            content_hash: WireContentHash(built.hash.0),
        },
        PreGameToClient::Snapshot(RegistrySnapshot {
            decompressed_len: built.preimage_len,
            payload: SnapshotPayload::try_from(built.compressed).unwrap(),
        }),
    )
}

/// Step N8-6, review: a snapshot nobody requested (no announcement before it) is ignored.
#[test]
fn an_unrequested_snapshot_is_ignored() {
    let mut net = Net::connected(|_| {});
    let (_, snapshot) = shipped_handshake(&net.registry.clone());
    net.send_pre_game(snapshot);
    for _ in 0..30 {
        net.step();
    }
    assert!(!net.client.world().contains_resource::<Blocks>());
    assert_eq!(*net_phase(&net.client), ClientPhase::AwaitingAnnounce);
}

/// Step N8-6, review: once installed, another snapshot changes nothing and gets no second
/// `Ready`.
#[test]
fn a_second_snapshot_after_the_installation_is_ignored() {
    let mut net = Net::connected(|_| {});
    net.server
        .init_resource::<ReadyCount>()
        .add_systems(Update, count_ready);
    net.complete_handshake();
    net.step_until(|net| net.server.world().resource::<ReadyCount>().0 == 1);
    net.send_pre_game(PreGameToClient::Snapshot(air_only_snapshot()));
    for _ in 0..30 {
        net.step();
    }
    assert_eq!(net.server.world().resource::<ReadyCount>().0, 1);
    // The snapshot carries no types until step B1-5.
    assert_eq!(
        net.client.world().resource::<Blocks>().0,
        net.registry.without_aliases()
    );
}

/// Step N8-6, review: after a refused snapshot nothing more is read from the connection, not
/// even a valid snapshot right behind it.
#[test]
fn a_valid_snapshot_after_a_refused_one_is_ignored() {
    use lightyear::prelude::client::Disconnected;

    let mut net = Net::connected(|_| {});
    net.server
        .init_resource::<ReadyCount>()
        .add_systems(Update, count_ready);
    let (announce, valid) = shipped_handshake(&net.registry.clone());
    net.send_pre_game(announce);
    net.send_pre_game(PreGameToClient::Snapshot(air_only_snapshot()));
    net.send_pre_game(valid);
    net.step_until(|net| {
        net.client
            .world()
            .get::<Disconnected>(net.client_entity)
            .is_some()
    });
    for _ in 0..10 {
        net.step();
    }
    assert!(!net.client.world().contains_resource::<Blocks>());
    net.step_until(|net| app_state(&net.client) == AppState::Title);
    assert_eq!(net.server.world().resource::<ReadyCount>().0, 0);
    // Nothing of the valid snapshot was used: its looks were never resolved.
    let appearances = net
        .client
        .world()
        .resource::<crate::terrain::chunks::Appearances>();
    assert_eq!(
        *appearances.0,
        game_voxel::BlockAppearances::default(),
        "the valid snapshot was installed"
    );
}

/// The server said that the world no longer saves: the client knows it for the rest of the session
/// (`menu::unsaved` shows it) and plays on; the next session starts without it.
#[test]
fn a_world_that_no_longer_saves_is_known_until_the_session_ends() {
    use crate::session::SavesStopped;

    let mut net = Net::new();
    let stone = net.block("mossholm_survival:stone");
    let told = |net: &Net| net.client.world().contains_resource::<SavesStopped>();
    assert!(!told(&net));
    let mut messages = vec![WorldToClient::SavesStopped];
    messages.extend(one_block_world(stone));
    net.send(messages);
    // What follows it is applied: the player can go on looking around.
    net.step_until(|net| net.client_world().block(BlockPos::new(5, 5, 5)) == Some(stone));
    assert!(told(&net));
    assert_eq!(app_state(&net.client), AppState::Session);
    net.client.world_mut().trigger(crate::LeaveSession);
    net.step_until(|net| app_state(&net.client) == AppState::Title);
    assert!(!told(&net));
}
