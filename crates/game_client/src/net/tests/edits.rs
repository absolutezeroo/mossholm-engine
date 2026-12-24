//! End to end, in one process: the real server (`game_server::ServerPlugin`) and two real
//! clients over lightyear's in-memory transport, manual time, one `step()` = one tick on
//! every app (clients first). A predicted edit is accepted and seen by the other client, or
//! rejected and rolled back.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::RangeInclusive;
use std::time::Duration;

use bevy::ecs::system::RunSystemOnce;
use bevy::platform::time::Instant;
use bevy::prelude::*;
use bevy::time::TimeUpdateStrategy;
use game_protocol::Edit;
use game_server::edit::CollapseRules;
use game_server::streaming::{Interest, StreamingLimits};
use game_server::world::ChunkGenerator;
use game_server::{ChunkMessages, ServerPlugin, ServerWorld, SkyFacts, SpawnPoint, chunk_data};
use game_sim::{SimPos, TICK_DURATION, VoxelWorld};
use game_voxel::{BlockId, BlockPos, ChunkPos, ChunkRevision, ChunkStorage, SUB_BLOCK_UNITS};
use game_voxel::{BlockRegistry, Cell, Face, SubBlockPos};
use lightyear::crossbeam::CrossbeamIo;
use lightyear::prelude::client::LocalTimelineSync;
use lightyear::prelude::server::{NetcodeServer, Start};
use lightyear::prelude::{
    Connected, ControlledBy, Link, LinkConditionerConfig, LinkOf, Linked, PeerAddr, PeerId,
    PingConfig, PingManager, RecvLinkConditioner, RemoteId,
};

use super::harness::{MAX_STEPS, authentication, client_app, netcode_server, peer_addr};
use crate::net::edits::PredictedEdits;
use crate::net::world_sync::ChunkRevisions;
use crate::player::control::{LocalEditCooldown, predict_edit};
use crate::settings::ViewDistance;
use crate::terrain::fall::StructureFell;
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
        supports: Vec::new(),
        flow: Vec::new(),
        reverts: Vec::new(),
        answers: Vec::new(),
        timed: Vec::new(),
        bare: Vec::new(),
    }
}

pub(super) struct Game {
    pub(super) server: App,
    /// Each client app and its lightyear `Client` entity.
    pub(super) clients: [(App, Entity); 2],
    now: Instant,
    /// How far the server's clock is behind the clients' ([`Game::step_clients_only`]).
    server_behind: Duration,
    pub(super) stone: BlockId,
    /// Once the links are conditioned ([`Game::condition_links`]): the wall-clock start of the
    /// last step, so that each step lasts at least one tick of wall time.
    paced: Option<Instant>,
}

impl Game {
    /// The server and two connected, synchronized clients holding the spawn area (and the
    /// rest of a small interest cylinder).
    pub(super) fn new() -> Self {
        Self::with_registry(crate::content::load_shipped_registry().expect("shipped content loads"))
    }

    /// [`Game::new`] with the server playing `registry` (the clients get it with the pre-game
    /// handshake).
    pub(super) fn with_registry(registry: BlockRegistry) -> Self {
        let mut game = Self::start_with_registry(
            registry,
            |stone| flat_world(stone, SPAWN_AREA, SPAWN_AREA),
            StreamingLimits {
                interest: Interest::new(2, 1).unwrap(),
                ..StreamingLimits::default()
            },
            [ViewDistance::default(); 2],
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
        let registry = crate::content::load_shipped_registry().expect("shipped content loads");
        Self::start_with_registry(registry, world, limits, views)
    }

    /// Same, the server playing with `registry` (a world's own ids, ADR 0009); the clients
    /// receive it with the pre-game handshake.
    pub(super) fn start_with_registry(
        registry: BlockRegistry,
        world: impl FnOnce(BlockId) -> ServerWorld,
        limits: StreamingLimits,
        views: [ViewDistance; 2],
    ) -> Self {
        Self::start_with_rules(registry, |_| {}, world, limits, views)
    }

    /// Same, `rules` giving the server the content's before the world enters it, as both
    /// binaries do.
    fn start_with_rules(
        registry: BlockRegistry,
        rules: impl FnOnce(&mut App),
        world: impl FnOnce(BlockId) -> ServerWorld,
        limits: StreamingLimits,
        views: [ViewDistance; 2],
    ) -> Self {
        let now = Instant::now();
        let stone = registry.id_of("mossholm_survival:stone").unwrap();

        let mut server = App::new();
        server.add_plugins((MinimalPlugins, ServerPlugin));
        // The registry first: the world's sky reads its blockers from it.
        game_server::insert_world_registry(&mut server, registry.clone())
            .expect("the shipped registry's snapshot builds");
        rules(&mut server);
        world(stone).insert_into(&mut server);
        server.insert_resource(limits);
        // The game's player character, as both binaries load it: players spawn wearing its
        // default look and their declarations are resolved against it.
        let character =
            crate::content::load_player_character(&crate::content::default_content_dir())
                .expect("the shipped player character");
        server.insert_resource(game_server::appearance::PlayerLooks(character.def));
        server.finish();
        server.cleanup();
        let endpoint = server.world_mut().spawn(netcode_server()).id();
        server
            .world_mut()
            .resource_mut::<Time<Real>>()
            .update_with_instant(now);
        server.world_mut().trigger(Start { entity: endpoint });
        server.world_mut().flush();

        let [first, second] = views;
        let clients = [(1, first), (2, second)].map(|(id, view)| {
            let port = 6000 + u16::try_from(id).unwrap();
            let (app, entity, _) = client(&mut server, endpoint, (id, view), port, now);
            (app, entity)
        });
        let mut game = Self {
            server,
            clients,
            now,
            server_behind: Duration::ZERO,
            stone,
            paced: None,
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
        self.step_with(&mut []);
    }

    /// One step, with the `extra` client apps stepped after the game's two (and before the
    /// server, like them).
    pub(super) fn step_with(&mut self, extra: &mut [&mut App]) {
        if let Some(last) = self.paced {
            // lightyear's conditioner delays packets in wall-clock time (`conditions`): a
            // conditioned step lasts at least one tick of it, whatever the machine's speed.
            if let Some(rest) = TICK_DURATION.checked_sub(last.elapsed()) {
                std::thread::sleep(rest);
            }
            self.paced = Some(Instant::now());
        }
        self.now += TICK_DURATION;
        self.update_all(extra);
    }

    /// One update of every app with no time passing: what a frozen world does (`freeze`).
    pub(super) fn update_frozen(&mut self) {
        self.update_all(&mut []);
    }

    /// One step in which the server updates too, but with no time passing for it: its tick
    /// alone stands still. Its clock stays behind from then on.
    pub(super) fn step_clients_only(&mut self) {
        self.now += TICK_DURATION;
        self.server_behind += TICK_DURATION;
        self.update_all(&mut []);
    }

    /// One step in which the server does not update: it is late, and simulates that tick with the
    /// next one, in one update.
    pub(super) fn step_server_late(&mut self) {
        self.now += TICK_DURATION;
        self.update_clients(&mut []);
    }

    /// Every app reads the one instant `self.now`: the clients first, then `extra`, then the
    /// server.
    fn update_all(&mut self, extra: &mut [&mut App]) {
        self.update_clients(extra);
        let server_now = self.now - self.server_behind;
        self.server
            .insert_resource(TimeUpdateStrategy::ManualInstant(server_now));
        self.server.update();
    }

    fn update_clients(&mut self, extra: &mut [&mut App]) {
        for app in self
            .clients
            .iter_mut()
            .map(|(app, _)| app)
            .chain(extra.iter_mut().map(|app| &mut **app))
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

    pub(super) fn block(app: &App, pos: BlockPos) -> Option<BlockId> {
        app.world().resource::<VoxelWorld>().block(pos)
    }

    pub(super) fn cell(app: &App, pos: BlockPos) -> Option<game_voxel::Cell> {
        app.world().resource::<VoxelWorld>().cell(pos)
    }

    /// Client `i` predicts `edit` (what a click does) and sends it.
    pub(super) fn edit(&mut self, i: usize, edit: Edit) {
        self.clients[i]
            .0
            .world_mut()
            .run_system_once_with(predict_edit, Some(edit))
            .unwrap();
    }

    /// Server: the connected link of netcode client `client_id` (client `i` is `i + 1`).
    pub(super) fn server_link(&mut self, client_id: u64) -> Entity {
        let world = self.server.world_mut();
        world
            .query::<(Entity, &RemoteId)>()
            .iter(world)
            .find(|(_, remote)| remote.0 == PeerId::Netcode(client_id))
            .map(|(link, _)| link)
            .unwrap()
    }

    /// Server: the player entity of netcode client `client_id` (client `i` is `i + 1`).
    pub(super) fn server_player(&mut self, client_id: u64) -> Entity {
        let link = self.server_link(client_id);
        let world = self.server.world_mut();
        world
            .query::<(Entity, &ControlledBy)>()
            .iter(world)
            .find(|(_, owner)| owner.owner == link)
            .map(|(player, _)| player)
            .unwrap()
    }

    /// Server: moves the player of netcode client `client_id` (an admin teleport).
    pub(super) fn teleport(&mut self, client_id: u64, feet: SubBlockPos) {
        let player = self.server_player(client_id);
        let world = self.server.world_mut();
        world.get_mut::<SimPos>(player).unwrap().0 = feet;
    }

    /// From now on, every packet either side receives goes through lightyear's conditioner
    /// with `config`, and each step lasts at least one tick of wall time (`conditions`).
    /// lightyear conditions the receiving side: each client's link conditions what the server
    /// sends, the server's link of that client what the client sends.
    pub(super) fn condition_links(&mut self, config: &LinkConditionerConfig) {
        let conditioner = || Some(RecvLinkConditioner::new(config.clone()));
        for (app, client) in &mut self.clients {
            let mut link = app.world_mut().get_mut::<Link>(*client).unwrap();
            link.recv.conditioner = conditioner();
        }
        let world = self.server.world_mut();
        let mut links = world.query_filtered::<&mut Link, With<LinkOf>>();
        for mut link in links.iter_mut(world) {
            link.recv.conditioner = conditioner();
        }
        self.paced = Some(Instant::now());
    }

    /// A client app beyond the game's two, with netcode id `id` (another client's id is
    /// allowed: netcode then refuses it), connecting through a new in-memory link from `port`
    /// (distinct from every other link's); step it with [`Game::step_with`].
    /// Client `i` joins again (netcode id `id`) in its own app, after leaving: a new
    /// in-memory link from `port` and a new client entity, as a new session (ADR 0028).
    pub(super) fn rejoin(&mut self, i: usize, id: u64, port: u16) {
        let world = self.server.world_mut();
        let endpoint = world
            .query_filtered::<Entity, With<NetcodeServer>>()
            .single(world)
            .unwrap();
        let (client_io, server_io) = CrossbeamIo::new_pair();
        self.server.world_mut().spawn((
            LinkOf { endpoint },
            Link::default(),
            PeerAddr(peer_addr(port)),
            Linked,
            server_io,
            ping(),
        ));
        let (app, entity) = &mut self.clients[i];
        app.world_mut()
            .resource_mut::<NextState<crate::AppState>>()
            .set_if_different(crate::AppState::Session);
        let world = app.world_mut();
        let mut commands = world.commands();
        *entity = crate::net::connection::spawn_client(
            &mut commands,
            authentication(id),
            (client_io, ping()),
        )
        .unwrap();
        world.flush();
    }

    pub(super) fn extra_client(&mut self, id: u64, port: u16) -> ExtraClient {
        let world = self.server.world_mut();
        let endpoint = world
            .query_filtered::<Entity, With<NetcodeServer>>()
            .single(world)
            .unwrap();
        let view = ViewDistance::default();
        let (app, entity, link) = client(&mut self.server, endpoint, (id, view), port, self.now);
        ExtraClient {
            app,
            client: entity,
            link,
        }
    }

    pub(super) fn pending(&self, i: usize) -> usize {
        self.clients[i]
            .0
            .world()
            .resource::<PredictedEdits>()
            .pending()
    }
}

/// A client of [`Game::extra_client`].
pub(super) struct ExtraClient {
    pub(super) app: App,
    /// Its lightyear `Client` entity.
    pub(super) client: Entity,
    /// The server's link entity of its in-memory link.
    pub(super) link: Entity,
}

/// A client app as `main` builds it, minus window, rendering, input and camera, with netcode
/// id `id` and view distance `view`, connected to `server` through a new in-memory link from
/// `port`. Returns the app, its lightyear `Client` entity and the server's link entity.
fn client(
    server: &mut App,
    endpoint: Entity,
    (id, view): (u64, ViewDistance),
    port: u16,
    now: Instant,
) -> (App, Entity, Entity) {
    let mut client = client_app(|client| {
        client
            .insert_resource(view)
            .init_resource::<LocalEditCooldown>();
    });
    let (client_io, server_io) = CrossbeamIo::new_pair();
    let auth = authentication(id);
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
    let link = server
        .world_mut()
        .spawn((
            LinkOf { endpoint },
            Link::default(),
            PeerAddr(peer_addr(port)),
            Linked,
            server_io,
            ping(),
        ))
        .id();
    (client, entity, link)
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
        assert!(revisions.stale().is_empty());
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

/// ADR 0033's confirmation, step B1-9: on a real oriented block of the shipped packs, the state
/// the client predicts from its aim is the one the server places, and the other client sees it.
/// A log stood on the floor, then a second one placed against its east face lies along `x`.
#[test]
fn an_oriented_placement_is_predicted_exactly_as_the_server_places_it() {
    let mut game = Game::new();
    let registry = game.server.world().resource::<game_sim::Blocks>().0.clone();
    let log = |axis: &str| {
        registry
            .id_of(&format!("mossholm_survival:oak_log[axis={axis}]"))
            .unwrap()
    };
    let standing = BlockPos::new(2, 1, 0);
    let lying = BlockPos::new(3, 1, 0);
    let place = |against, face| Edit::Place {
        against,
        face,
        block: log("y"),
        aim: game_protocol::PlaceAim::at_face_centre(face),
    };
    for (edit, cell, expected) in [
        (place(NEAR, game_voxel::Face::PosY), standing, log("y")),
        (place(standing, game_voxel::Face::PosX), lying, log("x")),
    ] {
        game.edit(0, edit);
        // Predicted at once, before any network step.
        assert_eq!(Game::block(&game.clients[0].0, cell), Some(expected));
        game.step_until(|game| game.pending(0) == 0);
        for app in game
            .clients
            .iter()
            .map(|(app, _)| app)
            .chain([&game.server])
        {
            assert_eq!(Game::block(app, cell), Some(expected));
        }
        // Past the edit cooldown before the next one.
        for _ in 0..30 {
            game.step();
        }
    }
    game.step_until(|game| Game::block(&game.clients[1].0, lying) == Some(log("x")));
}

/// The shipped packs and a stone slab (the `half_cell` trait, a lower half: step B3-2b), for the
/// end-to-end placement tests until the pack ships a slab (it needs B3-4's meshing).
fn registry_with_a_slab() -> BlockRegistry {
    let mut files: Vec<(&str, &str)> = game_content::test_support::GAME_BLOCK_FILES.to_vec();
    files.push((
        "test_slab.ron",
        "(color: (1, 1, 1), components: [half_cell, shape(collision: boxes([(0, 0, 0, 16, 8, 16)]))])",
    ));
    files.sort();
    game_content::test_support::shipped_with(&files)
        .unwrap()
        .registry
}

/// ADR 0035's confirmation: a slab placed, then completed by a click on its top half, is
/// predicted exactly as the server resolves it, and the other client sees the double slab.
#[test]
fn a_completed_slab_is_predicted_exactly_as_the_server_resolves_it() {
    let registry = registry_with_a_slab();
    let slab = |half: &str| {
        registry
            .id_of(&format!("mossholm_survival:test_slab[half_cell={half}]"))
            .unwrap()
    };
    let mut game = Game::with_registry(registry.clone());
    let cell = Face::PosY.neighbor(NEAR);
    let place = |against, face, hit| Edit::Place {
        against,
        face,
        block: slab("bottom"),
        aim: game_protocol::PlaceAim {
            hit,
            yaw: 0,
            pitch: 0,
            sneak: false,
        },
    };
    for (edit, expected) in [
        (place(NEAR, Face::PosY, [128, 255, 128]), slab("bottom")),
        (place(cell, Face::PosY, [128, 128, 128]), slab("double")),
    ] {
        game.edit(0, edit);
        // Predicted at once, before any network step.
        assert_eq!(Game::block(&game.clients[0].0, cell), Some(expected));
        game.step_until(|game| game.pending(0) == 0);
        for app in game
            .clients
            .iter()
            .map(|(app, _)| app)
            .chain([&game.server])
        {
            assert_eq!(Game::block(app, cell), Some(expected));
        }
        // Past the edit cooldown before the next one.
        for _ in 0..30 {
            game.step();
        }
    }
    game.step_until(|game| Game::block(&game.clients[1].0, cell) == Some(slab("double")));
    assert_eq!(
        Game::block(&game.server, Face::PosY.neighbor(cell)),
        Some(BlockId::AIR),
        "nothing placed above"
    );
}

/// The study's test 5: two clients complete one slab in one frame. The server merges the
/// first; the second's click no longer lies on the slab's top (now a full block's): refused,
/// its prediction rolled back to the double slab, and nothing is placed above it.
#[test]
fn two_clients_completing_one_slab_make_one_double_and_nothing_above() {
    let registry = registry_with_a_slab();
    let slab = |half: &str| {
        registry
            .id_of(&format!("mossholm_survival:test_slab[half_cell={half}]"))
            .unwrap()
    };
    let mut game = Game::with_registry(registry.clone());
    let cell = Face::PosY.neighbor(NEAR);
    game.edit(
        0,
        Edit::Place {
            against: NEAR,
            face: Face::PosY,
            block: slab("bottom"),
            aim: game_protocol::PlaceAim::at_face_centre(Face::PosY),
        },
    );
    game.step_until(|game| {
        game.pending(0) == 0 && Game::block(&game.clients[1].0, cell) == Some(slab("bottom"))
    });
    let complete = Edit::Place {
        against: cell,
        face: Face::PosY,
        block: slab("bottom"),
        aim: game_protocol::PlaceAim {
            hit: [128, 128, 128],
            yaw: 0,
            pitch: 0,
            sneak: false,
        },
    };
    for _ in 0..30 {
        game.step();
    }
    game.edit(0, complete);
    game.edit(1, complete);
    game.step_until(|game| game.pending(0) == 0 && game.pending(1) == 0);
    for app in game
        .clients
        .iter()
        .map(|(app, _)| app)
        .chain([&game.server])
    {
        assert_eq!(Game::block(app, cell), Some(slab("double")));
        assert_eq!(
            Game::block(app, Face::PosY.neighbor(cell)),
            Some(BlockId::AIR),
            "never redirected above"
        );
    }
}

/// Step M6d (ADR 0036 amendment): a slab of another material placed in a slab's empty half
/// makes a mixed cell, predicted exactly as the server writes it, sent to the other client as
/// a `CellChanged`; breaking the top half (`BreakPart`, the hit names it) leaves the bottom
/// slab everywhere.
#[test]
fn a_mixed_slab_cell_is_made_and_broken_a_part_at_a_time_on_every_machine() {
    let registry = registry_with_a_slab();
    let id = |key: &str| registry.id_of(key).unwrap();
    let (cobble, test_slab) = (
        id("mossholm_survival:cobblestone_slab[half_cell=bottom]"),
        id("mossholm_survival:test_slab[half_cell=bottom]"),
    );
    let top = id("mossholm_survival:test_slab[half_cell=top]");
    let mut game = Game::with_registry(registry.clone());
    let cell = Face::PosY.neighbor(NEAR);
    let place = |against, block, hit| Edit::Place {
        against,
        face: Face::PosY,
        block,
        aim: game_protocol::PlaceAim {
            hit,
            yaw: 0,
            pitch: 0,
            sneak: false,
        },
    };
    let mixed = game_voxel::Cell {
        first: cobble,
        second: top,
    };
    for (edit, expected) in [
        (
            place(NEAR, cobble, [128, 255, 128]),
            game_voxel::Cell::single(cobble),
        ),
        (place(cell, test_slab, [128, 128, 128]), mixed),
        (
            Edit::BreakPart {
                block: cell,
                face: Face::PosY,
                hit: [128, 255, 128],
            },
            game_voxel::Cell::single(cobble),
        ),
    ] {
        game.edit(0, edit);
        // Predicted at once, before any network step.
        assert_eq!(
            Game::cell(&game.clients[0].0, cell),
            Some(expected),
            "{edit:?}"
        );
        game.step_until(|game| game.pending(0) == 0);
        assert_eq!(Game::cell(&game.server, cell), Some(expected), "{edit:?}");
        game.step_until(|game| Game::cell(&game.clients[1].0, cell) == Some(expected));
        assert_eq!(
            Game::cell(&game.clients[0].0, cell),
            Some(expected),
            "{edit:?}"
        );
        // Past the edit cooldown before the next one.
        for _ in 0..30 {
            game.step();
        }
    }
}

/// Step M6d (review): two clients fill one slab's empty half in one frame, one with another
/// material (a mixed cell), one with the same slab (its double). The server takes the first
/// it reads; the other's click no longer lies on a half's top, so it is refused and its
/// prediction rolled back to the server's cell, mixed or double: every machine ends alike.
#[test]
fn two_clients_filling_one_half_end_with_the_servers_cell() {
    let registry = registry_with_a_slab();
    let id = |key: &str| registry.id_of(key).unwrap();
    let cobble = id("mossholm_survival:cobblestone_slab[half_cell=bottom]");
    let other = id("mossholm_survival:test_slab[half_cell=bottom]");
    let mut game = Game::with_registry(registry.clone());
    let cell = Face::PosY.neighbor(NEAR);
    let place = |against, block, hit| Edit::Place {
        against,
        face: Face::PosY,
        block,
        aim: game_protocol::PlaceAim {
            hit,
            yaw: 0,
            pitch: 0,
            sneak: false,
        },
    };
    game.edit(0, place(NEAR, cobble, [128, 255, 128]));
    game.step_until(|game| {
        game.pending(0) == 0
            && Game::cell(&game.clients[1].0, cell) == Some(game_voxel::Cell::single(cobble))
    });
    for _ in 0..30 {
        game.step();
    }
    game.edit(0, place(cell, other, [128, 128, 128]));
    game.edit(1, place(cell, cobble, [128, 128, 128]));
    let (mixed, double) = (
        game_voxel::Cell {
            first: cobble,
            second: id("mossholm_survival:test_slab[half_cell=top]"),
        },
        game_voxel::Cell::single(id("mossholm_survival:cobblestone_slab[half_cell=double]")),
    );
    assert_eq!(
        Game::cell(&game.clients[0].0, cell),
        Some(mixed),
        "predicted"
    );
    assert_eq!(
        Game::cell(&game.clients[1].0, cell),
        Some(double),
        "predicted"
    );
    game.step_until(|game| game.pending(0) == 0 && game.pending(1) == 0);
    let server = Game::cell(&game.server, cell).unwrap();
    assert!(server == mixed || server == double, "{server:?}");
    game.step_until(|game| {
        game.clients
            .iter()
            .all(|(app, _)| Game::cell(app, cell) == Some(server))
    });
    assert_eq!(
        Game::block(&game.server, Face::PosY.neighbor(cell)),
        Some(BlockId::AIR),
        "never redirected above"
    );
}

/// ADR 0041: an interact with a gate is predicted exactly as the server decides it (the side
/// it opens toward, from each player's own position), and two clients interacting with it in
/// one frame end on the server's state: the first applies, the second is refused as stale and
/// rolled back, never undoing the first.
#[test]
fn a_gate_opens_once_for_two_clients_and_every_machine_agrees() {
    let registry = game_content::test_support::shipped_registry();
    let gate = registry
        .resolve_name("mossholm_survival:oak_planks_gate")
        .and_then(|name| registry.id_of(&name))
        .unwrap();
    let mut game = Game::with_registry(registry.clone());
    let cell = Face::PosY.neighbor(NEAR);
    game.edit(
        0,
        Edit::Place {
            against: NEAR,
            face: Face::PosY,
            block: gate,
            aim: game_protocol::PlaceAim::at_face_centre(Face::PosY),
        },
    );
    game.step_until(|game| {
        game.pending(0) == 0
            && Game::block(&game.clients[1].0, cell).is_some_and(|b| b != BlockId::AIR)
    });
    let closed = Game::block(&game.server, cell).unwrap();
    // The top of one of its posts, wherever its facing turned them.
    let hit = match registry.front_face(closed) {
        Some(Face::PosX | Face::NegX) => [128, 255, 8],
        _ => [8, 255, 128],
    };
    let interact = |expected| Edit::Interact {
        block: cell,
        face: Face::PosY,
        hit,
        expected,
    };
    for _ in 0..30 {
        game.step();
    }
    game.edit(0, interact(closed));
    game.step_until(|game| {
        game.pending(0) == 0 && Game::block(&game.clients[1].0, cell) != Some(closed)
    });
    let open = Game::block(&game.server, cell).unwrap();
    assert_ne!(open, closed, "the gate opened");
    for (app, _) in &game.clients {
        assert_eq!(
            Game::block(app, cell),
            Some(open),
            "the prediction is the server's"
        );
    }
    for _ in 0..30 {
        game.step();
    }
    // Both close it in one frame: one closing applies, the other is stale.
    game.edit(0, interact(open));
    game.edit(1, interact(open));
    game.step_until(|game| game.pending(0) == 0 && game.pending(1) == 0);
    let after = Game::block(&game.server, cell);
    assert_eq!(
        after,
        Some(closed),
        "closed once, never reopened by the second"
    );
    for (app, _) in &game.clients {
        assert_eq!(Game::block(app, cell), after);
    }
}

/// ADR 0042 step L4b-2: a lamp placed by one client lights the cells around it on every
/// client, the predicting one's and the other's (from the server's change) alike; broken,
/// its light goes everywhere.
#[test]
fn a_lamps_light_follows_it_on_every_client() {
    let mut files: Vec<(&str, &str)> = game_content::test_support::GAME_BLOCK_FILES.to_vec();
    files.push((
        "test_lamp.ron",
        "(color: (1, 1, 1), components: [light(level: 15, color: (255, 0, 0))])",
    ));
    files.sort();
    let registry = game_content::test_support::shipped_with(&files)
        .unwrap()
        .registry;
    let lamp = registry.id_of("mossholm_survival:test_lamp").unwrap();
    let mut game = Game::with_registry(registry.clone());
    let cell = Face::PosY.neighbor(NEAR);
    let above = Face::PosY.neighbor(cell);
    let light = |game: &Game, i: usize| {
        game.clients[i]
            .0
            .world()
            .resource::<crate::terrain::light::TerrainLight>()
            .light(above)
            // The block channels: the sky's is the stack's own (ADR 0042 step L5).
            .map(|light| [light[0], light[1], light[2]])
    };
    game.edit(
        0,
        Edit::Place {
            against: NEAR,
            face: Face::PosY,
            block: lamp,
            aim: game_protocol::PlaceAim::at_face_centre(Face::PosY),
        },
    );
    game.step_until(|game| {
        game.pending(0) == 0 && Game::block(&game.clients[1].0, cell) == Some(lamp)
    });
    // The opaque lamp sends its own light out of every face: 14 red one cell above.
    for i in 0..2 {
        assert_eq!(light(&game, i), Some([14, 0, 0]), "client {i}");
    }
    for _ in 0..30 {
        game.step();
    }
    game.edit(0, Edit::Break { block: cell });
    game.step_until(|game| {
        game.pending(0) == 0 && Game::block(&game.clients[1].0, cell) == Some(BlockId::AIR)
    });
    for i in 0..2 {
        assert_eq!(light(&game, i), Some([0; 3]), "client {i}");
    }
}

/// ADR 0041's amendment: a press on the shipped lamp puts it out on every machine, its light
/// with it; of two presses in one frame the second is stale, never lighting it again.
#[test]
fn a_pressed_lamp_goes_out_for_everyone() {
    let registry = game_content::test_support::shipped_registry();
    let id = |lit: bool| {
        registry
            .id_of(&format!("mossholm_survival:amber_lamp[lit={lit}]"))
            .unwrap()
    };
    let (lit, out) = (id(true), id(false));
    let mut game = Game::with_registry(registry.clone());
    let cell = Face::PosY.neighbor(NEAR);
    let above = Face::PosY.neighbor(cell);
    game.edit(
        0,
        Edit::Place {
            against: NEAR,
            face: Face::PosY,
            block: lit,
            aim: game_protocol::PlaceAim::at_face_centre(Face::PosY),
        },
    );
    game.step_until(|game| {
        game.pending(0) == 0 && Game::block(&game.clients[1].0, cell) == Some(lit)
    });
    for _ in 0..30 {
        game.step();
    }
    let press = Edit::Interact {
        block: cell,
        face: Face::PosY,
        hit: [128, 255, 128],
        expected: lit,
    };
    game.edit(0, press);
    game.edit(1, press);
    assert_eq!(
        Game::block(&game.clients[0].0, cell),
        Some(out),
        "predicted"
    );
    game.step_until(|game| game.pending(0) == 0 && game.pending(1) == 0);
    assert_eq!(Game::block(&game.server, cell), Some(out));
    for (app, _) in &game.clients {
        assert_eq!(Game::block(app, cell), Some(out));
        let light = app
            .world()
            .resource::<crate::terrain::light::TerrainLight>()
            .light(above);
        assert_eq!(
            light.map(|light| [light[0], light[1], light[2]]),
            Some([0; 3])
        );
    }
}

/// ADR 0045, step K12: blocks that lose what is under them, and one placed in the air, come down
/// on every client as on the server, at the same revisions; a client that draws has them come
/// down (step K13), one that does not keeps nothing of it.
#[test]
fn blocks_come_down_for_everyone() {
    use crate::terrain::chunks::ChunkMaterial;
    use crate::terrain::fall::columns::{Drops, Way};

    let packs = game_content::test_support::shipped();
    let registry = packs.registry;
    let sand = registry.id_of("mossholm_survival:sand").unwrap();
    let (prop, wall) = (BlockPos::new(1, 1, 3), BlockPos::new(3, 3, 1));
    let chunk = prop.chunk();
    let mut game = Game::start_with_registry(
        registry.clone(),
        |stone| {
            let mut world = flat_world(stone, SPAWN_AREA, SPAWN_AREA);
            world.voxels.set_block(prop, stone);
            for y in 2..5 {
                world.voxels.set_block(BlockPos { y, ..prop }, sand);
            }
            for y in 1..4 {
                world.voxels.set_block(BlockPos { y, ..wall }, stone);
            }
            let saved = chunk_data(chunk, world.voxels.chunk(chunk).unwrap()).unwrap();
            world.messages.0.insert(chunk, saved);
            world
        },
        StreamingLimits {
            interest: Interest::new(2, 1).unwrap(),
            ..StreamingLimits::default()
        },
        [ViewDistance::default(); 2],
    );
    game_server::insert_content_rules(
        &mut game.server,
        CollapseRules::default(),
        std::sync::Arc::default(),
        std::sync::Arc::default(),
        game_server::edit::FallRules::new(&packs.falls, &registry).into(),
        std::sync::Arc::default(),
        std::sync::Arc::default(),
        std::sync::Arc::default(),
        std::sync::Arc::default(),
    );
    game.clients[0]
        .0
        .insert_resource(ChunkMaterial(Handle::default()));
    game.step_until(|game| {
        let top = BlockPos { y: 4, ..prop };
        game.clients
            .iter()
            .all(|(app, _)| Game::block(app, top) == Some(sand))
    });
    for _ in 0..30 {
        game.step();
    }
    let column = |app: &App, foot: BlockPos| -> Vec<Option<BlockId>> {
        (1..6)
            .map(|y| Game::block(app, BlockPos { y, ..foot }))
            .collect()
    };
    let drops = |game: &Game, i: usize| {
        let drops = game.clients[i].0.world().resource::<Drops>();
        let pieces: Vec<_> = drops
            .pieces()
            .map(|piece| (piece.cells.len(), piece.trip.way))
            .collect();
        (drops.is_calm(), pieces)
    };
    let check = |game: &mut Game, foot: BlockPos, count: usize| {
        let mut expected = vec![Some(sand); count];
        expected.resize(5, Some(BlockId::AIR));
        game.step_until(|game| {
            game.pending(0) == 0
                && game
                    .clients
                    .iter()
                    .all(|(app, _)| column(app, foot) == expected)
        });
        assert_eq!(column(&game.server, foot), expected);
        let messages = game.server.world().resource::<ChunkMessages>();
        for (app, _) in &game.clients {
            let revisions = app.world().resource::<ChunkRevisions>();
            assert!(revisions.stale().is_empty(), "{:?}", revisions.stale());
            assert_eq!(revisions.get(chunk), messages.revision(chunk));
        }
    };

    game.edit(0, Edit::Break { block: prop });
    check(&mut game, prop, 3);
    let down = (3, Way::Down(1));
    assert_eq!(drops(&game, 0), (false, vec![down]), "on their way");
    assert_eq!(drops(&game, 1), (true, vec![]), "nothing to draw");
    for _ in 0..30 {
        game.step();
    }
    assert!(drops(&game, 0).0, "there");

    let foot = BlockPos::new(2, 1, 1);
    game.edit(
        0,
        Edit::Place {
            against: wall,
            face: Face::NegX,
            block: sand,
            aim: game_protocol::PlaceAim::at_face_centre(Face::NegX),
        },
    );
    check(&mut game, foot, 1);
    assert_eq!(drops(&game, 0), (false, vec![down, (1, Way::Down(2))]));
}

/// ADR 0057: a press sends a block's head out with the block before it, and another brings both back,
/// on every client as on the server, at the same revisions; a client that draws has them slide, one
/// that does not keeps nothing of it.
#[test]
fn a_push_is_the_same_for_everyone() {
    use crate::terrain::chunks::ChunkMaterial;
    use crate::terrain::fall::columns::{Drops, Way};

    let packs = game_content::test_support::shipped();
    let registry = packs.registry;
    let id = |key: String| registry.id_of(&key).unwrap();
    let mover = |extended: u8, on: bool| {
        id(format!(
            "mossholm_survival:sticky_piston[extended={extended},facing=east,on={on},powered=false]"
        ))
    };
    let head = id("mossholm_survival:sticky_piston_head[facing=east]".to_owned());
    let cell = BlockPos::new(1, 1, 3);
    let chunk = cell.chunk();
    let mut game = Game::start_with_registry(
        registry.clone(),
        |stone| {
            let mut world = flat_world(stone, SPAWN_AREA, SPAWN_AREA);
            world.voxels.set_block(cell, mover(0, false));
            world.voxels.set_block(Face::PosX.neighbor(cell), stone);
            let saved = chunk_data(chunk, world.voxels.chunk(chunk).unwrap()).unwrap();
            world.messages.0.insert(chunk, saved);
            world
        },
        StreamingLimits {
            interest: Interest::new(2, 1).unwrap(),
            ..StreamingLimits::default()
        },
        [ViewDistance::default(); 2],
    );
    game_server::insert_content_rules(
        &mut game.server,
        CollapseRules::default(),
        std::sync::Arc::default(),
        std::sync::Arc::default(),
        std::sync::Arc::default(),
        game_server::edit::PushRules::new(&packs.pushes, &registry).into(),
        std::sync::Arc::default(),
        std::sync::Arc::default(),
        std::sync::Arc::default(),
    );
    game.clients[0]
        .0
        .insert_resource(ChunkMaterial(Handle::default()));
    let line = |app: &App| -> Vec<Option<BlockId>> {
        (0..3)
            .map(|x| {
                let at = BlockPos {
                    x: cell.x + x,
                    ..cell
                };
                Game::block(app, at)
            })
            .collect()
    };
    let check = |game: &mut Game, expected: [BlockId; 3]| {
        let expected = expected.map(Some);
        game.step_until(|game| {
            game.pending(0) == 0 && game.clients.iter().all(|(app, _)| line(app) == expected)
        });
        assert_eq!(line(&game.server), expected);
        let messages = game.server.world().resource::<ChunkMessages>();
        for (app, _) in &game.clients {
            let revisions = app.world().resource::<ChunkRevisions>();
            assert!(revisions.stale().is_empty(), "{:?}", revisions.stale());
            assert_eq!(revisions.get(chunk), messages.revision(chunk));
        }
    };
    let slides = |game: &Game, i: usize| -> Vec<(usize, Way)> {
        let drops = game.clients[i].0.world().resource::<Drops>();
        drops
            .pieces()
            .map(|piece| (piece.cells.len(), piece.trip.way))
            .collect()
    };

    let (stone, air) = (game.stone, BlockId::AIR);
    let (within, without) = ([mover(0, false), stone, air], [mover(1, true), head, stone]);
    check(&mut game, within);
    let (out, back) = ((2, Way::Side(Face::PosX)), (2, Way::Side(Face::NegX)));
    for (before, after, slid) in [
        (within, without, vec![out]),
        (without, within, vec![back, out]),
    ] {
        for _ in 0..30 {
            game.step();
        }
        // Held there: the head stands on what holds it out.
        check(&mut game, before);
        game.edit(
            0,
            Edit::Interact {
                block: cell,
                face: Face::PosY,
                hit: [64, 255, 128],
                expected: before[0],
            },
        );
        check(&mut game, after);
        assert_eq!(slides(&game, 0), slid);
        assert!(slides(&game, 1).is_empty(), "nothing to draw");
    }
}

/// ADR 0056: a block of two cells is one edit for its player, both cells predicted and undone
/// together, and the same two cells for everyone: placed, opened, broken by its other part, and
/// gone with the floor it stood on.
#[test]
fn a_block_of_two_cells_is_one_for_everyone() {
    let registry = game_content::test_support::shipped_registry();
    let mut game = Game::with_registry(registry.clone());
    let door = registry
        .resolve_name("mossholm_survival:oak_door")
        .and_then(|key| registry.id_of(&key))
        .unwrap();
    let part = |open: bool, part: u8| {
        let key = format!(
            "mossholm_survival:oak_door[facing=south,open={open},part={part},powered=false]"
        );
        registry.id_of(&key).unwrap()
    };
    let cells = |floor| {
        let lower = Face::PosY.neighbor(floor);
        [lower, Face::PosY.neighbor(lower)]
    };
    let holds = |app: &App, floor: BlockPos, blocks: [BlockId; 2]| {
        cells(floor).map(|cell| Game::block(app, cell)) == blocks.map(Some)
    };
    let everywhere = |game: &Game, blocks| {
        let (clients, server) = (&game.clients, &game.server);
        clients.iter().all(|(app, _)| holds(app, NEAR, blocks)) && holds(server, NEAR, blocks)
    };
    // Client `i` edits, predicts `blocks` at once, and both machines end with them.
    let done = |game: &mut Game, i: usize, edit: Edit, blocks| {
        game.edit(i, edit);
        assert_eq!(game.pending(i), 1, "one edit: {edit:?}");
        assert!(holds(&game.clients[i].0, NEAR, blocks), "{edit:?}");
        game.step_until(|game| game.pending(i) == 0 && everywhere(game, blocks));
        // The edit's cooldown, and time for anything else to show.
        for _ in 0..30 {
            game.step();
        }
        assert!(everywhere(game, blocks), "{edit:?}");
    };
    let place = |against| Edit::Place {
        against,
        face: Face::PosY,
        block: door,
        aim: game_protocol::PlaceAim::at_face_centre(Face::PosY),
    };
    let (closed, open) = (
        [part(false, 0), part(false, 1)],
        [part(true, 0), part(true, 1)],
    );
    let gone = [BlockId::AIR; 2];
    let upper = cells(NEAR)[1];
    done(&mut game, 0, place(NEAR), closed);
    let press = Edit::Interact {
        block: upper,
        face: Face::PosZ,
        hit: [128, 128, 255],
        expected: closed[1],
    };
    done(&mut game, 1, press, open);
    done(&mut game, 0, Edit::Break { block: upper }, gone);

    // Refused by the server, out of reach: both cells come back.
    game.edit(0, place(FAR));
    assert!(holds(&game.clients[0].0, FAR, closed), "predicted");
    game.step_until(|game| game.pending(0) == 0);
    assert!(holds(&game.clients[0].0, FAR, gone), "rolled back");
    assert!(holds(&game.server, FAR, gone));
    for _ in 0..30 {
        game.step();
    }

    done(&mut game, 1, place(NEAR), closed);
    game.edit(0, Edit::Break { block: NEAR });
    game.step_until(|game| game.pending(0) == 0 && everywhere(game, gone));
}

/// ADR 0041: a button pressed by one player comes back by itself for both, once its time has
/// passed, and answers again; a press while it is in changes nothing.
#[test]
fn a_pressed_button_comes_back_for_everyone() {
    let packs = game_content::test_support::shipped();
    let registry = packs.registry;
    let id = |pressed: bool| {
        let key = format!("mossholm_survival:stone_button[facing=north,pressed={pressed}]");
        registry.id_of(&key).unwrap()
    };
    let (rest, pressed) = (id(false), id(true));
    let mut game = Game::with_registry(registry.clone());
    game_server::insert_content_rules(
        &mut game.server,
        CollapseRules::default(),
        std::sync::Arc::default(),
        game_server::edit::RevertRules::new(&packs.reverts, &registry).into(),
        std::sync::Arc::default(),
        std::sync::Arc::default(),
        std::sync::Arc::default(),
        std::sync::Arc::default(),
        std::sync::Arc::default(),
    );
    // A wall on the floor, the button on its north side.
    let wall = Face::PosY.neighbor(NEAR);
    let cell = Face::NegZ.neighbor(wall);
    let place = |against, face, block| Edit::Place {
        against,
        face,
        block,
        aim: game_protocol::PlaceAim::at_face_centre(face),
    };
    game.edit(0, place(NEAR, Face::PosY, game.stone));
    game.step_until(|game| game.pending(0) == 0);
    for _ in 0..30 {
        game.step();
    }
    game.edit(0, place(wall, Face::NegZ, rest));
    game.step_until(|game| {
        game.pending(0) == 0 && Game::block(&game.clients[1].0, cell) == Some(rest)
    });
    for _ in 0..30 {
        game.step();
    }
    let press = |expected| Edit::Interact {
        block: cell,
        face: Face::NegZ,
        hit: [128, 128, 224],
        expected,
    };
    for _ in 0..2 {
        game.edit(0, press(rest));
        assert_eq!(Game::block(&game.clients[0].0, cell), Some(pressed));
        game.step_until(|game| {
            game.pending(0) == 0 && Game::block(&game.clients[1].0, cell) == Some(pressed)
        });
        game.edit(1, press(pressed));
        assert_eq!(game.pending(1), 0, "nothing to predict nor to send");
        game.step_until(|game| {
            game.clients
                .iter()
                .all(|(app, _)| Game::block(app, cell) == Some(rest))
        });
        assert_eq!(Game::block(&game.server, cell), Some(rest));
        for _ in 0..10 {
            game.step();
        }
    }
}

/// ADR 0052: a block pressed when its world stopped comes back once players see it, its spawn
/// chunk telling so as it enters the server.
#[test]
fn a_block_left_pressed_comes_back_after_a_restart() {
    let packs = game_content::test_support::shipped();
    let registry = packs.registry;
    let id = |pressed: bool| {
        let key = format!("mossholm_survival:stone_button[facing=north,pressed={pressed}]");
        registry.id_of(&key).unwrap()
    };
    let (rest, pressed) = (id(false), id(true));
    let cell = BlockPos::new(3, 1, 3);
    let (chunk, local) = cell.split();
    let reverts = game_server::edit::RevertRules::new(&packs.reverts, &registry);
    let mut game = Game::start_with_rules(
        registry.clone(),
        |server| {
            game_server::insert_content_rules(
                server,
                CollapseRules::default(),
                std::sync::Arc::default(),
                reverts.into(),
                std::sync::Arc::default(),
                std::sync::Arc::default(),
                std::sync::Arc::default(),
                std::sync::Arc::default(),
                std::sync::Arc::default(),
            );
        },
        |stone| {
            let mut world = flat_world(stone, SPAWN_AREA, SPAWN_AREA);
            // Behind it, the wall it hangs on.
            world.voxels.set_block(Face::PosZ.neighbor(cell), stone);
            world.voxels.set_block(cell, pressed);
            let saved = chunk_data(chunk, world.voxels.chunk(chunk).unwrap()).unwrap();
            world.messages.0.insert(chunk, saved);
            world.reverts = vec![(chunk, vec![local])];
            world
        },
        StreamingLimits {
            interest: Interest::new(2, 1).unwrap(),
            ..StreamingLimits::default()
        },
        [ViewDistance::default(); 2],
    );
    game.step_until(|game| {
        game.clients
            .iter()
            .all(|(app, _)| Game::block(app, cell) == Some(rest))
    });
    assert_eq!(Game::block(&game.server, cell), Some(rest));
}

/// Review of L4b-2: a lamp the server refuses (placed out of reach) lights the predicting
/// client's cells while predicted, and its light goes with the rollback.
#[test]
fn a_refused_lamps_light_goes_with_its_rollback() {
    let mut files: Vec<(&str, &str)> = game_content::test_support::GAME_BLOCK_FILES.to_vec();
    files.push((
        "test_lamp.ron",
        "(color: (1, 1, 1), components: [light(level: 15, color: (0, 0, 255))])",
    ));
    files.sort();
    let registry = game_content::test_support::shipped_with(&files)
        .unwrap()
        .registry;
    let lamp = registry.id_of("mossholm_survival:test_lamp").unwrap();
    let mut game = Game::with_registry(registry.clone());
    let cell = Face::PosY.neighbor(FAR);
    let above = Face::PosY.neighbor(cell);
    let light = |game: &Game| {
        game.clients[0]
            .0
            .world()
            .resource::<crate::terrain::light::TerrainLight>()
            .light(above)
            // The block channels: the sky's is the stack's own (ADR 0042 step L5).
            .map(|light| [light[0], light[1], light[2]])
    };
    game.edit(
        0,
        Edit::Place {
            against: FAR,
            face: Face::PosY,
            block: lamp,
            aim: game_protocol::PlaceAim::at_face_centre(Face::PosY),
        },
    );
    assert_eq!(
        Game::block(&game.clients[0].0, cell),
        Some(lamp),
        "predicted"
    );
    // ADR 0042 amendment of 2026-12-21: the block shows at once, its light comes from the
    // light thread (inline in tests) when the frame applies the light's results.
    assert_eq!(light(&game), Some([0; 3]), "the light not yet published");
    game.clients[0]
        .0
        .world_mut()
        .run_system_once(crate::terrain::light::apply_light_results)
        .unwrap();
    assert_eq!(light(&game), Some([0, 0, 14]), "lit while predicted");
    game.step_until(|game| game.pending(0) == 0);
    assert_eq!(
        Game::block(&game.clients[0].0, cell),
        Some(BlockId::AIR),
        "rolled back"
    );
    assert_eq!(light(&game), Some([0; 3]), "its light went with it");
}

/// ADR 0042 step L5, end to end: a roof the clients do not hold (two layers above their
/// stack) closes the sky of every chunk below it on the server, which sends each holder a
/// `SkyChanged`; the clients' light under it goes dark, and comes back when it goes.
#[test]
fn a_roof_above_the_held_chunks_darkens_them_through_the_servers_sky() {
    let registry = game_content::test_support::shipped_registry();
    let stone = registry.id_of("mossholm_survival:stone").unwrap();
    let mut game = Game::with_registry(registry);
    // In the stack top the clients hold (layer 1), in the middle of the roofed columns.
    let cell = BlockPos::new(5, 40, 5);
    let sky = |game: &Game, i: usize| {
        game.clients[i]
            .0
            .world()
            .resource::<crate::terrain::light::TerrainLight>()
            .light(cell)
            .map(|light| light[3])
    };
    game.step_until(|game| (0..2).all(|i| sky(game, i).is_some()));
    for i in 0..2 {
        assert_eq!(sky(&game, i), Some(15), "client {i}: under the open sky");
    }
    let roofs: Vec<ChunkPos> = (-1..=1)
        .flat_map(|x| (-1..=1).map(move |z| ChunkPos::new(x, 2, z)))
        .collect();
    let set_roof = |game: &mut Game, block: BlockId| {
        let world = game.server.world_mut();
        world.resource_scope(|world, mut sky: Mut<'_, game_server::ServerSky>| {
            for &pos in &roofs {
                let chunk = ChunkStorage::Uniform(block);
                let message = chunk_data(pos, &chunk).unwrap();
                world.resource_mut::<ChunkMessages>().0.insert(pos, message);
                world.resource_mut::<VoxelWorld>().insert_chunk(pos, chunk);
                let blockers = if block == BlockId::AIR {
                    game_voxel::ColumnMask::EMPTY
                } else {
                    game_voxel::ColumnMask::FULL
                };
                let mut messages = world.resource_mut::<ChunkMessages>();
                sky.integrate(pos, blockers, SkyFacts::default(), &mut messages);
            }
        });
    };
    set_roof(&mut game, stone);
    game.step_until(|game| (0..2).all(|i| sky(game, i) == Some(0)));
    set_roof(&mut game, BlockId::AIR);
    game.step_until(|game| (0..2).all(|i| sky(game, i) == Some(15)));
}

/// ADR 0042 step L5: a player's edit that opens a column (the floor's only blocker there)
/// opens it in the mask of the loaded chunk below, in the server's cached message.
#[test]
fn breaking_a_columns_only_blocker_opens_it_below_on_the_server() {
    let mut game = Game::new();
    let below = ChunkPos::new(0, -1, 0);
    let cached = |game: &Game| match game
        .server
        .world()
        .resource::<ChunkMessages>()
        .0
        .get(&below)
    {
        Some(game_protocol::WorldToClient::ChunkData { sky, .. }) => *sky,
        other => panic!("no chunk data: {other:?}"),
    };
    assert_eq!(cached(&game), game_protocol::SkyMask::Closed);
    game.edit(0, Edit::Break { block: NEAR });
    game.step_until(|game| {
        game.pending(0) == 0 && Game::block(&game.clients[1].0, NEAR) == Some(BlockId::AIR)
    });
    let mut open = game_voxel::ColumnMask::EMPTY;
    open.insert(2, 0);
    assert_eq!(cached(&game), game_protocol::SkyMask::of(open));
}

/// ADR 0045, forests stage X1: a structure of the survival pack's branching wood standing on
/// the floor, its base cut by one client: the server brings down everything above in the same
/// frame (with the leaves its thin limb owns) as one event, and both clients end with the
/// server's blocks at the server's revisions, nothing stale: the batched changes count as many
/// revisions as cells.
#[test]
fn a_felled_structure_falls_on_every_client_in_one_event() {
    let loaded = game_content::test_support::shipped();
    let registry = loaded.registry.clone();
    let id = |key: &str| registry.id_of(key).unwrap();
    let (trunk, limb, leaf) = (
        id("mossholm_survival:oak_branch[radius=4]"),
        id("mossholm_survival:oak_branch[radius=1]"),
        id("mossholm_survival:oak_leaves[placed=false]"),
    );
    let base = BlockPos::new(3, 1, 3);
    let mut members = vec![];
    for y in 1..=4 {
        members.push((BlockPos::new(3, y, 3), trunk));
    }
    members.push((BlockPos::new(4, 4, 3), limb));
    members.push((BlockPos::new(5, 4, 3), limb));
    // Leaves around the limb, two of them across the chunk border at x = 6.. (chunk 0 holds
    // x 0 to 31: kept in one chunk; the event's cells all in chunk (0, 0, 0)).
    let leaves = [
        BlockPos::new(6, 4, 3),
        BlockPos::new(4, 4, 4),
        BlockPos::new(5, 4, 2),
        BlockPos::new(5, 5, 3),
    ];
    let placed: Vec<(BlockPos, BlockId)> = members
        .iter()
        .copied()
        .chain(leaves.iter().map(|&pos| (pos, leaf)))
        .collect();
    let mut game = Game::start_with_registry(
        registry.clone(),
        |stone| {
            let mut world = flat_world(stone, SPAWN_AREA, SPAWN_AREA);
            for &(pos, block) in &placed {
                world.voxels.set_block(pos, block);
            }
            let chunk = base.chunk();
            let storage = world.voxels.chunk(chunk).unwrap().clone();
            world
                .messages
                .0
                .insert(chunk, chunk_data(chunk, &storage).unwrap());
            world
        },
        StreamingLimits {
            interest: Interest::new(2, 1).unwrap(),
            ..StreamingLimits::default()
        },
        [ViewDistance::default(); 2],
    );
    game.server
        .insert_resource(CollapseRules::new(&loaded.collapse, &registry));
    game.step_until(|game| {
        game.clients
            .iter()
            .all(|(app, _)| Game::block(app, base) == Some(trunk))
    });
    for (app, _) in &mut game.clients {
        app.init_resource::<Fell>()
            .add_systems(Update, collect_falls);
    }
    for _ in 0..30 {
        game.step();
    }
    game.edit(0, Edit::Break { block: base });
    game.step_until(|game| {
        game.pending(0) == 0
            && game.clients.iter().all(|(app, _)| {
                placed
                    .iter()
                    .all(|&(pos, _)| Game::block(app, pos) == Some(BlockId::AIR))
            })
    });
    let rules = game.server.world().resource::<CollapseRules>();
    assert_eq!(
        (rules.made, rules.cells),
        (1, 9),
        "five members and four leaves"
    );
    for &(pos, _) in &placed {
        assert_eq!(
            Game::block(&game.server, pos),
            Some(BlockId::AIR),
            "{pos:?}"
        );
    }
    let chunk = base.chunk();
    let server_revision = game
        .server
        .world()
        .resource::<ChunkMessages>()
        .revision(chunk);
    for (app, _) in &game.clients {
        let revisions = app.world().resource::<ChunkRevisions>();
        assert!(revisions.stale().is_empty(), "{:?}", revisions.stale());
        assert_eq!(revisions.get(chunk), server_revision);
    }
    // The floor under the cut stays.
    assert_eq!(
        Game::block(&game.server, BlockPos::new(3, 0, 3)),
        Some(game.stone)
    );
    // Stage X2: each client copied what fell, as it was, once (the cut is its own change);
    // read by the collector in a later frame than its writing.
    for _ in 0..3 {
        game.step();
    }
    let mut expected: Vec<(BlockPos, Cell)> = placed
        .iter()
        .filter(|&&(pos, _)| pos != base)
        .map(|&(pos, block)| (pos, Cell::single(block)))
        .collect();
    expected.sort();
    for (app, _) in &game.clients {
        let fell = &app.world().resource::<Fell>().0;
        assert_eq!(fell.len(), 1, "{fell:?}");
        let mut cells = fell[0].cells.clone();
        cells.sort();
        assert_eq!((fell[0].cut, &cells), (base, &expected));
    }
}

/// The falls a client's `world_sync` copied (stage X2).
#[derive(Resource, Default)]
struct Fell(Vec<StructureFell>);

fn collect_falls(mut reader: MessageReader<'_, '_, StructureFell>, mut fell: ResMut<'_, Fell>) {
    fell.0.extend(reader.read().cloned());
}

/// Water flows on every client as on the server (ADR 0047), edits and a felled neighbour among
/// it, and stops: the same cells, the same revisions, nothing refused.
#[test]
fn a_flow_is_the_same_on_every_client() {
    let mut game = Game::new();
    let packs = game_content::test_support::shipped();
    let rules = game_server::edit::FlowRules::new(&packs.fluids, &packs.floodable, &packs.registry);
    game_server::insert_content_rules(
        &mut game.server,
        CollapseRules::default(),
        rules.into(),
        std::sync::Arc::default(),
        std::sync::Arc::default(),
        std::sync::Arc::default(),
        std::sync::Arc::default(),
        std::sync::Arc::default(),
        std::sync::Arc::default(),
    );
    let id = |name: &str| {
        let key = packs.registry.resolve_name(name).unwrap();
        packs.registry.id_of(&key).unwrap()
    };
    let (water, lava) = (id("mossholm_survival:water"), id("mossholm_survival:lava"));
    let pour = |game: &mut Game, pos, fluid| {
        let mut updates = game
            .server
            .world_mut()
            .resource_mut::<game_server::edit::BlockUpdates>();
        updates.flow.write(pos, fluid);
    };
    // Across two chunk borders, with lava to turn into stone.
    pour(&mut game, BlockPos::new(-2, 1, 3), water);
    pour(&mut game, BlockPos::new(5, 1, 3), lava);
    for step in 0..400 {
        if step == 20 {
            game.edit(0, Edit::Break { block: NEAR });
        }
        if step == 200 {
            pour(&mut game, BlockPos::new(-2, 1, 3), BlockId::AIR);
        }
        game.step();
    }
    let fluids = |app: &App| {
        let world = app.world().resource::<VoxelWorld>();
        let axis = || SPAWN_AREA.clone();
        axis()
            .flat_map(|x| axis().map(move |z| ChunkPos::new(x, 0, z)))
            .flat_map(|chunk| game_voxel::LocalPos::all().map(move |at| chunk.block(at)))
            .map(|pos| (world.fluid(pos), world.cell(pos)))
            .collect::<Vec<_>>()
    };
    let server = fluids(&game.server);
    let made = Some(Cell::single(id("mossholm_survival:cobblestone")));
    assert!(server.iter().any(|&(_, cell)| cell == made), "they met");
    let kinds: BTreeSet<_> = server.iter().filter_map(|&(fluid, _)| fluid).collect();
    assert!(!kinds.contains(&water), "drained");
    assert!(kinds.len() > 1, "the lava is still there");
    for (client, _) in &game.clients {
        assert!(fluids(client) == server);
        let revisions = client.world().resource::<ChunkRevisions>();
        let chunk = ChunkPos::new(0, 0, 0);
        assert!(revisions.stale().is_empty());
        assert_eq!(
            revisions.get(chunk),
            game.server
                .world()
                .resource::<ChunkMessages>()
                .revision(chunk)
        );
    }
}
