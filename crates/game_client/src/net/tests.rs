//! The client's network systems against a test server in one process: lightyear's in-memory
//! crossbeam transport, manual time, one `step()` = one tick on both apps, client first (the
//! harness of `crates/game_net/tests/client_server.rs`). No rendering: meshes are assets only.
//!
//! The server side is game_net's plugin plus hand-sent messages, so the tests can send what a
//! correct server never would (invalid chunks).

mod appearance;
mod bodies;
mod conditions;
mod edits;
mod freeze;
mod handshake;
mod harness;
mod input;
mod inspector;
mod interest;
mod moving_edits;
mod players;
mod registry;
mod server_files;
mod session;
mod silence;
mod streaming;
mod unanswered_edits;
mod world;

use bevy::platform::time::Instant;
use bevy::prelude::*;
use bevy::time::TimeUpdateStrategy;
use game_net::{NetServerPlugin, PreGameChannel, WorldChannel};
use game_protocol::{
    BoundedText, ChunkPayload, EncodedChunk, PreGameToClient, RegistrySnapshot, SnapshotPayload,
    WireContentHash, WorldPackIds, WorldToClient,
};
use game_sim::{Blocks, LocalTickPlugin, SimPlugin, TICK_DURATION, VoxelWorld};
use game_voxel::{BlockId, BlockPos, BlockRegistry, ChunkPos, ChunkRevision};
use lightyear::crossbeam::CrossbeamIo;
use lightyear::prelude::client::LocalTimelineSync;
use lightyear::prelude::server::Start;
use lightyear::prelude::{
    Connected, Link, LinkOf, Linked, MessageSender, PeerAddr, ReplicationSender,
};

use super::ClientPhase;
use crate::AppState;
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
    items: game_content::items::ItemRegistry,
    bodies: game_content::bodies::PackBodies,
    screens: game_content::screens::ScreenDefs,
    skies: game_content::skies::PackSkies,
}

/// The packs an announcement names.
fn told(ids: &[&str]) -> WorldPackIds {
    WorldPackIds::new(ids.iter().map(|id| BoundedText::new(id).unwrap()).collect()).unwrap()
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
    /// yet.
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

        let shipped = game_content::test_support::shipped();
        let mut net = Self {
            server,
            client,
            client_entity,
            link,
            now,
            registry,
            items: shipped.items,
            bodies: shipped.bodies,
            screens: shipped.screens,
            skies: shipped.skies,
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
    /// verifies it, installs it and answers `Ready`. Before that the
    /// client reads no world message.
    fn complete_handshake(&mut self) {
        let built = game_content::snapshot::build_snapshot(
            &self.registry,
            &self.items,
            &self.bodies,
            &self.screens,
            &self.skies,
            &game_content::gauges::GaugeTable::default(),
            &Default::default(),
            &game_content::modes::ModeTable::default(),
        )
        .unwrap();
        let content_hash = WireContentHash(built.hash.0);
        self.send_pre_game(PreGameToClient::Announce {
            content_hash,
            packs: told(&["mossholm", "somewhere"]),
            assets: None,
        });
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
        biomes: game_protocol::ChunkBiomes::default(),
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
        biomes: game_protocol::ChunkBiomes::default(),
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
