//! End to end, in one process: the real server (`game_server::ServerPlugin`) and two real
//! clients over lightyear's in-memory transport, manual time, one `step()` = one tick on
//! every app (clients first). A predicted edit is accepted and seen by the other client, or
//! rejected and rolled back.

use std::collections::{BTreeMap, BTreeSet};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::ops::RangeInclusive;
use std::time::Duration;

use bevy::ecs::system::RunSystemOnce;
use bevy::platform::time::Instant;
use bevy::prelude::*;
use bevy::time::TimeUpdateStrategy;
use game_net::PROTOCOL_ID;
use game_protocol::Edit;
use game_server::streaming::{Interest, StreamingLimits};
use game_server::world::ChunkGenerator;
use game_server::{ChunkMessages, ServerPlugin, ServerWorld, SpawnPoint, chunk_data};
use game_sim::{Blocks, LocalTickPlugin, SimPlugin, SimPos, TICK_DURATION, VoxelWorld};
use game_voxel::{BlockId, BlockPos, ChunkPos, ChunkRevision, ChunkStorage, SUB_BLOCK_UNITS};
use game_voxel::{BlockRegistry, SubBlockPos};
use lightyear::crossbeam::CrossbeamIo;
use lightyear::prelude::client::LocalTimelineSync;
use lightyear::prelude::server::{NetcodeConfig, NetcodeServer, Start};
use lightyear::prelude::{
    Authentication, Connected, ControlledBy, Link, LinkOf, Linked, PeerAddr, PeerId, PingConfig,
    PingManager, RemoteId,
};

use crate::net::edits::PredictedEdits;
use crate::net::world_sync::ChunkRevisions;
use crate::player::control::{LocalEditCooldown, predict_edit};
use crate::settings::view::ViewDistance;
use crate::terrain::{chunks, meshing};

const KEY: [u8; 32] = [5; 32];
const SERVER_ADDR: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 5000);
const MAX_STEPS: usize = 600;
/// The spawn area: chunks x and z in -1..=1, y in -1..=1: stone below y = 1, air above.
const SPAWN_AREA: RangeInclusive<i32> = -1..=1;
/// In the spawn chunk, about 2 blocks from the spawn eye.
const NEAR: BlockPos = BlockPos::new(2, 0, 0);
/// In the spawn chunk too, but 20 blocks away: the client's rules accept breaking it (reach is
/// the aiming's job), the server refuses it (out of reach).
const FAR: BlockPos = BlockPos::new(20, 0, 0);

fn ping() -> PingManager {
    // Ping every frame: the clock syncs in a few steps.
    PingManager::new(PingConfig {
        ping_interval: Duration::ZERO,
    })
}

/// Chunk `pos` of an endless flat world: uniform stone below y = 0, a one-block stone floor at
/// block y = 0 in the y = 0 chunks, uniform air above.
fn flat_chunk(stone: BlockId, pos: ChunkPos) -> ChunkStorage {
    match pos.y {
        ..0 => ChunkStorage::Uniform(stone),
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

/// An endless flat world ([`flat_chunk`]), generated on demand by the server, whose chunk
/// columns `xs` × `zs`, layers -1 to 1, are its spawn area (generated at startup). Players
/// spawn on the floor at (0.5, 1, 0.5).
pub(super) fn flat_world(
    stone: BlockId,
    xs: RangeInclusive<i32>,
    zs: RangeInclusive<i32>,
) -> ServerWorld {
    let mut voxels = VoxelWorld::default();
    let mut messages = BTreeMap::new();
    let mut spawn_area = BTreeSet::new();
    for x in xs {
        for z in zs.clone() {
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

pub(super) struct Game {
    pub(super) server: App,
    /// Each client app and its lightyear `Client` entity.
    pub(super) clients: [(App, Entity); 2],
    now: Instant,
    stone: BlockId,
}

impl Game {
    /// The server and two connected, synchronized clients holding the spawn area (and the
    /// rest of a small interest cylinder).
    fn new() -> Self {
        let mut game = Self::start(
            |stone| flat_world(stone, SPAWN_AREA, SPAWN_AREA),
            StreamingLimits {
                interest: Interest::new(2, 1).unwrap(),
                ..StreamingLimits::default()
            },
        );
        game.step_until(|game| {
            game.clients.iter().all(|(app, _)| {
                let world = app.world().resource::<VoxelWorld>();
                let axis = || SPAWN_AREA.clone();
                axis().all(|x| {
                    axis().all(|y| axis().all(|z| world.chunk(ChunkPos::new(x, y, z)).is_some()))
                })
            })
        });
        game
    }

    /// The server with the world `world(stone)` and streaming `limits`, and two connected,
    /// synchronized clients requesting the default view distance.
    pub(super) fn start(
        world: impl FnOnce(BlockId) -> ServerWorld,
        limits: StreamingLimits,
    ) -> Self {
        Self::start_with_views(world, limits, [ViewDistance::default(); 2])
    }

    /// Same, client `i` requesting `views[i]` from its connection on.
    pub(super) fn start_with_views(
        world: impl FnOnce(BlockId) -> ServerWorld,
        limits: StreamingLimits,
        views: [ViewDistance; 2],
    ) -> Self {
        let now = Instant::now();
        let registry = crate::content::load_core_registry().expect("core content loads");
        let stone = registry.id_of("core:stone").unwrap();

        let mut server = App::new();
        server.add_plugins((MinimalPlugins, ServerPlugin));
        world(stone).insert_into(&mut server);
        server
            .insert_resource(Blocks(registry.clone()))
            .insert_resource(limits);
        server.finish();
        server.cleanup();
        let endpoint = server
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
        server.world_mut().trigger(Start { entity: endpoint });
        server.world_mut().flush();

        let [first, second] = views;
        let clients = [(1, first), (2, second)]
            .map(|(id, view)| client(&mut server, endpoint, (id, view), &registry, now));
        let mut game = Self {
            server,
            clients,
            now,
            stone,
        };
        game.step_until(|game| {
            game.clients.iter().all(|(app, entity)| {
                let world = app.world();
                world.get::<Connected>(*entity).is_some()
                    && world.resource::<LocalTimelineSync>().is_synced()
            })
        });
        game
    }

    pub(super) fn step(&mut self) {
        self.now += TICK_DURATION;
        for app in self
            .clients
            .iter_mut()
            .map(|(app, _)| app)
            .chain([&mut self.server])
        {
            app.insert_resource(TimeUpdateStrategy::ManualInstant(self.now));
            app.update();
        }
    }

    pub(super) fn step_until(&mut self, mut done: impl FnMut(&Self) -> bool) {
        for _ in 0..MAX_STEPS {
            if done(self) {
                return;
            }
            self.step();
        }
        panic!("condition not reached after {MAX_STEPS} steps");
    }

    fn block(app: &App, pos: BlockPos) -> Option<BlockId> {
        app.world().resource::<VoxelWorld>().block(pos)
    }

    /// Client `i` predicts `edit` (what a click does) and sends it.
    fn edit(&mut self, i: usize, edit: Edit) {
        self.clients[i]
            .0
            .world_mut()
            .run_system_once_with(predict_edit, Some(edit))
            .unwrap();
    }

    /// Server: moves the player of netcode client `client_id` (an admin teleport).
    pub(super) fn teleport(&mut self, client_id: u64, feet: SubBlockPos) {
        let world = self.server.world_mut();
        let link = world
            .query::<(Entity, &RemoteId)>()
            .iter(world)
            .find(|(_, remote)| remote.0 == PeerId::Netcode(client_id))
            .map(|(link, _)| link)
            .unwrap();
        let player = world
            .query::<(Entity, &ControlledBy)>()
            .iter(world)
            .find(|(_, owner)| owner.owner == link)
            .map(|(player, _)| player)
            .unwrap();
        world.get_mut::<SimPos>(player).unwrap().0 = feet;
    }

    fn pending(&self, i: usize) -> usize {
        self.clients[i]
            .0
            .world()
            .resource::<PredictedEdits>()
            .pending()
    }
}

/// A client app as `main` builds it, minus window, rendering, input and camera, with netcode
/// id `id` and view distance `view`, connected to `server` through a new in-memory link.
fn client(
    server: &mut App,
    endpoint: Entity,
    (id, view): (u64, ViewDistance),
    registry: &BlockRegistry,
    now: Instant,
) -> (App, Entity) {
    let mut client = App::new();
    client
        .add_plugins((MinimalPlugins, game_net::NetClientPlugin))
        .add_plugins(SimPlugin.build().disable::<LocalTickPlugin>())
        .insert_resource(Blocks(registry.clone()))
        .insert_resource(view)
        .init_resource::<Assets<Mesh>>()
        .init_resource::<LocalEditCooldown>()
        .add_plugins((crate::net::plugin, chunks::plugin, meshing::plugin));
    client.finish();
    client.cleanup();
    let (client_io, server_io) = CrossbeamIo::new_pair();
    let auth = Authentication::Manual {
        server_addr: SERVER_ADDR,
        client_id: id,
        private_key: KEY,
        protocol_id: PROTOCOL_ID,
    };
    let entity = {
        let world = client.world_mut();
        let mut commands = world.commands();
        let entity =
            crate::net::connection::spawn_client(&mut commands, auth, (client_io, ping())).unwrap();
        world.flush();
        entity
    };
    client
        .world_mut()
        .resource_mut::<Time<Real>>()
        .update_with_instant(now);
    // What the server's UDP endpoint spawns for a new remote address (the server adds the
    // rest when the link appears).
    let port = 6000 + u16::try_from(id).unwrap();
    server.world_mut().spawn((
        LinkOf { endpoint },
        Link::default(),
        PeerAddr(SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port)),
        Linked,
        server_io,
        ping(),
    ));
    (client, entity)
}

#[test]
fn an_accepted_edit_is_seen_by_the_other_client() {
    let mut game = Game::new();
    let stone = game.stone;
    for app in game
        .clients
        .iter()
        .map(|(app, _)| app)
        .chain([&game.server])
    {
        assert_eq!(Game::block(app, NEAR), Some(stone));
    }

    game.edit(0, Edit::Break { block: NEAR });
    // Predicted: client 0 shows it at once, before any network step.
    assert_eq!(Game::block(&game.clients[0].0, NEAR), Some(BlockId::AIR));
    assert_eq!(game.pending(0), 1);

    game.step_until(|game| Game::block(&game.clients[1].0, NEAR) == Some(BlockId::AIR));
    game.step_until(|game| game.pending(0) == 0);
    for app in game
        .clients
        .iter()
        .map(|(app, _)| app)
        .chain([&game.server])
    {
        assert_eq!(
            Game::block(app, NEAR),
            Some(BlockId::AIR),
            "same world everywhere"
        );
    }
    // Both clients followed the chunk to revision 1; so did the server's cached message,
    // which a client connecting now would get.
    let chunk = NEAR.chunk();
    for (client, _) in &game.clients {
        let revisions = client.world().resource::<ChunkRevisions>();
        assert_eq!(revisions.get(chunk), Some(ChunkRevision(1)));
        assert!(revisions.stale.is_empty());
    }
    let cached = game
        .server
        .world()
        .resource::<ChunkMessages>()
        .revision(chunk);
    assert_eq!(cached, Some(ChunkRevision(1)));
}

#[test]
fn a_rejected_edit_is_rolled_back() {
    let mut game = Game::new();
    let stone = game.stone;
    game.edit(0, Edit::Break { block: FAR });
    assert_eq!(
        Game::block(&game.clients[0].0, FAR),
        Some(BlockId::AIR),
        "predicted"
    );

    game.step_until(|game| game.pending(0) == 0);
    assert_eq!(
        Game::block(&game.clients[0].0, FAR),
        Some(stone),
        "the server's block is back"
    );
    assert_eq!(Game::block(&game.server, FAR), Some(stone));
    assert_eq!(Game::block(&game.clients[1].0, FAR), Some(stone));
    let revisions = game.clients[0].0.world().resource::<ChunkRevisions>();
    assert_eq!(
        revisions.get(FAR.chunk()),
        Some(ChunkRevision(0)),
        "nothing changed"
    );
}

/// Two clients edit the same cell in the same server frame: client 0's edit is refused (out
/// of reach), client 1's accepted. Whatever order the server reads them in, both clients end
/// with the server's block. (The server's link order decides which comes first; the
/// refused-then-accepted order is pinned by `game_server`'s
/// `a_refusal_ack_carries_the_block_after_the_whole_frame`.)
#[test]
fn a_refusal_carries_the_block_after_the_whole_frame() {
    let mut game = Game::new();
    let u = SUB_BLOCK_UNITS;
    // Client 1 stands next to FAR; client 0 stays at the spawn, out of reach.
    game.teleport(2, SubBlockPos::new((FAR.x - 1) * u + u / 2, u, u / 2));
    game.edit(0, Edit::Break { block: FAR });
    game.edit(1, Edit::Break { block: FAR });
    game.step_until(|game| game.pending(0) == 0 && game.pending(1) == 0);
    for app in game
        .clients
        .iter()
        .map(|(app, _)| app)
        .chain([&game.server])
    {
        assert_eq!(
            Game::block(app, FAR),
            Some(BlockId::AIR),
            "same world everywhere"
        );
    }
}
