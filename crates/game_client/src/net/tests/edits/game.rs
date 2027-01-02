//! The harness: a server and two clients linked in memory, stepped together.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::RangeInclusive;
use std::time::Duration;

use bevy::ecs::system::RunSystemOnce;
use bevy::platform::time::Instant;
use bevy::prelude::*;
use bevy::time::TimeUpdateStrategy;
use game_net::IntentChannel;
use game_protocol::{ClientIntent, Edit};
use game_server::{
    ChunkGenerator, ChunkMessages, EditLimits, Interest, MainState as _, RealmBlocks, ServerPlugin,
    ServerWorld, SkyFacts, SpawnPoint, StreamingLimits, chunk_data,
};
use game_sim::{SimPos, TICK_DURATION, Tick, VoxelWorld};
use game_voxel::{
    BlockId, BlockPos, BlockRegistry, ChunkPos, ChunkStorage, ItemTypeId, SUB_BLOCK_UNITS,
    SubBlockPos,
};
use lightyear::crossbeam::CrossbeamIo;
use lightyear::prelude::client::LocalTimelineSync;
use lightyear::prelude::server::{NetcodeServer, Start};
use lightyear::prelude::{
    Connected, ControlledBy, Link, LinkConditionerConfig, LinkOf, Linked, MessageSender, PeerAddr,
    PeerId, PingConfig, PingManager, RecvLinkConditioner, RemoteId,
};

use crate::net::edits::PredictedEdits;
use crate::net::tests::harness::{
    MAX_STEPS, authentication, client_app, netcode_server, peer_addr,
};
use crate::player::control::{LocalEditCooldown, predict_edit};
use crate::video_options::view_distance::ViewDistance;

/// The spawn area: chunks x and z in -1..=1, y in -1..=1: stone below y = 1, air above.
pub(super) const SPAWN_AREA: RangeInclusive<i32> = -1..=1;
/// In the spawn chunk, about 2 blocks from the spawn eye.
pub(super) const NEAR: BlockPos = BlockPos::new(2, 0, 0);
/// In the spawn chunk too, but 20 blocks away: the client's rules accept breaking it (reach is
/// the aiming's job), the server refuses it (out of reach).
pub(super) const FAR: BlockPos = BlockPos::new(20, 0, 0);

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
pub(in crate::net::tests) fn flat_world(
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
        owes: Vec::new(),
        data: Vec::new(),
    }
}

pub(in crate::net::tests) struct Game {
    pub(in crate::net::tests) server: App,
    /// Each client app and its lightyear `Client` entity.
    pub(in crate::net::tests) clients: [(App, Entity); 2],
    now: Instant,
    /// How far the server's clock is behind the clients' ([`Game::step_clients_only`]).
    server_behind: Duration,
    pub(in crate::net::tests) stone: BlockId,
    /// Once the links are conditioned ([`Game::condition_links`]): the wall-clock start of the
    /// last step, so that each step lasts at least one tick of wall time.
    paced: Option<Instant>,
}

/// The blocks of `app`: those of its main realm for the server, its only world for a client.
pub(in crate::net::tests) fn blocks_of(app: &App) -> &VoxelWorld {
    match app.main_state::<RealmBlocks>() {
        Some(realm) => realm,
        None => app.world().resource::<VoxelWorld>(),
    }
}

/// `pos` set to `block` in [`blocks_of`] `app`, with nobody told.
pub(in crate::net::tests) fn set_block(app: &mut App, pos: BlockPos, block: BlockId) {
    if let Some(mut realm) = app.main_state_mut::<RealmBlocks>() {
        realm.set_block(pos, block);
    } else {
        let mut world = app.world_mut().resource_mut::<VoxelWorld>();
        world.set_block(pos, block);
    }
}

impl Game {
    /// The server and two connected, synchronized clients holding the spawn area (and the
    /// rest of a small interest cylinder).
    pub(in crate::net::tests) fn new() -> Self {
        Self::with_registry(crate::content::load_shipped_registry().expect("shipped content loads"))
    }

    /// [`Game::new`] with the server playing `registry` (the clients get it with the pre-game
    /// handshake).
    pub(in crate::net::tests) fn with_registry(registry: BlockRegistry) -> Self {
        Self::with_rules(registry, |_| {})
    }

    /// [`Game::with_registry`], `rules` changing the server's before the world enters it.
    pub(super) fn with_rules(registry: BlockRegistry, rules: impl FnOnce(&mut App)) -> Self {
        let mut game = Self::start_with_rules(
            registry,
            rules,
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
    pub(in crate::net::tests) fn start(
        world: impl FnOnce(BlockId) -> ServerWorld,
        limits: StreamingLimits,
    ) -> Self {
        Self::start_with_views(world, limits, [ViewDistance::default(); 2])
    }

    /// Same, client `i` requesting `views[i]` from its connection on.
    pub(in crate::net::tests) fn start_with_views(
        world: impl FnOnce(BlockId) -> ServerWorld,
        limits: StreamingLimits,
        views: [ViewDistance; 2],
    ) -> Self {
        let registry = crate::content::load_shipped_registry().expect("shipped content loads");
        Self::start_with_registry(registry, world, limits, views)
    }

    /// Same, the server playing with `registry` (a world's own ids, ADR 0009); the clients
    /// receive it with the pre-game handshake.
    pub(in crate::net::tests) fn start_with_registry(
        registry: BlockRegistry,
        world: impl FnOnce(BlockId) -> ServerWorld,
        limits: StreamingLimits,
        views: [ViewDistance; 2],
    ) -> Self {
        Self::start_with_rules(registry, |_| {}, world, limits, views)
    }

    /// Same, `rules` giving the server the content's before the world enters it, as both
    /// binaries do.
    pub(super) fn start_with_rules(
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
        // Its registry of items is empty: nobody holds a block to place.
        server.init_resource::<game_server::AsksNoInventory>();
        // The registry first: the world's sky reads its blockers from it.
        game_server::insert_world_registry(
            &mut server,
            registry.clone(),
            Default::default(),
            &Default::default(),
            Default::default(),
            Default::default(),
            &Default::default(),
            Default::default(),
            Default::default(),
            &[],
        )
        .expect("the shipped registry's snapshot builds");
        // Breaks come at once, mined or not: what is tested here is not the time (`mining`).
        server.insert_resource(EditLimits {
            mining_tolerance_ticks: u32::MAX,
            ..EditLimits::default()
        });
        rules(&mut server);
        world(stone).insert_into(&mut server);
        server.insert_resource(limits);
        // The game's player character, as both binaries load it: players spawn wearing its
        // default look and their declarations are resolved against it.
        let character =
            crate::content::load_player_characters(&crate::content::default_content_dir())
                .expect("the shipped player character");
        server.insert_resource(game_server::PlayerLooks(character.first.def));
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

    pub(in crate::net::tests) fn step(&mut self) {
        self.step_with(&mut []);
    }

    /// One step, with the `extra` client apps stepped after the game's two (and before the
    /// server, like them).
    pub(in crate::net::tests) fn step_with(&mut self, extra: &mut [&mut App]) {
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
    pub(in crate::net::tests) fn update_frozen(&mut self) {
        self.update_all(&mut []);
    }

    /// One step in which the server updates too, but with no time passing for it: its tick
    /// alone stands still. Its clock stays behind from then on.
    pub(in crate::net::tests) fn step_clients_only(&mut self) {
        self.now += TICK_DURATION;
        self.server_behind += TICK_DURATION;
        self.update_all(&mut []);
    }

    /// One step in which the server does not update: it is late, and simulates that tick with the
    /// next one, in one update.
    pub(in crate::net::tests) fn step_server_late(&mut self) {
        self.now += TICK_DURATION;
        self.update_clients(&mut []);
    }

    /// One step during which the clients draw `frames` frames, evenly spaced, and the server
    /// updates once, at the last; `after` runs after each frame.
    pub(in crate::net::tests) fn step_in_frames(
        &mut self,
        frames: u32,
        mut after: impl FnMut(&mut Self),
    ) {
        let start = self.now;
        for frame in 1..=frames {
            self.now = start + TICK_DURATION * frame / frames;
            if frame == frames {
                self.update_all(&mut []);
            } else {
                self.update_clients(&mut []);
            }
            after(self);
        }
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

    pub(in crate::net::tests) fn step_until(&mut self, mut done: impl FnMut(&Self) -> bool) {
        for _ in 0..MAX_STEPS {
            if done(self) {
                return;
            }
            self.step();
        }
        panic!("condition not reached after {MAX_STEPS} steps");
    }

    pub(in crate::net::tests) fn block(app: &App, pos: BlockPos) -> Option<BlockId> {
        blocks_of(app).block(pos)
    }

    pub(in crate::net::tests) fn cell(app: &App, pos: BlockPos) -> Option<game_voxel::Cell> {
        blocks_of(app).cell(pos)
    }

    /// Client `i` predicts `edit` (what a click does) and sends it.
    pub(in crate::net::tests) fn edit(&mut self, i: usize, edit: Edit) {
        self.clients[i]
            .0
            .world_mut()
            .run_system_once_with(predict_edit, Some(edit))
            .unwrap();
    }

    /// Client `i` tells the server it starts mining `block` with `item`, as holding the button
    /// does.
    pub(super) fn mine(&mut self, i: usize, block: BlockPos, item: Option<ItemTypeId>) {
        self.tell(i, |tick| ClientIntent::Mine { tick, block, item });
    }

    /// Client `i` tells the server what `intent` says, at its own tick.
    pub(super) fn tell(&mut self, i: usize, intent: impl FnOnce(u32) -> ClientIntent) {
        let (app, entity) = &mut self.clients[i];
        let tick = app.world().resource::<Tick>().0;
        app.world_mut()
            .get_mut::<MessageSender<ClientIntent>>(*entity)
            .unwrap()
            .send::<IntentChannel>(intent(tick));
    }

    /// Server: the connected link of netcode client `client_id` (client `i` is `i + 1`).
    pub(in crate::net::tests) fn server_link(&mut self, client_id: u64) -> Entity {
        let world = self.server.world_mut();
        world
            .query::<(Entity, &RemoteId)>()
            .iter(world)
            .find(|(_, remote)| remote.0 == PeerId::Netcode(client_id))
            .map(|(link, _)| link)
            .unwrap()
    }

    /// Server: the player entity of netcode client `client_id` (client `i` is `i + 1`).
    pub(in crate::net::tests) fn server_player(&mut self, client_id: u64) -> Entity {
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
    pub(in crate::net::tests) fn teleport(&mut self, client_id: u64, feet: SubBlockPos) {
        let player = self.server_player(client_id);
        let world = self.server.world_mut();
        world.get_mut::<SimPos>(player).unwrap().0 = feet;
    }

    /// From now on, every packet either side receives goes through lightyear's conditioner
    /// with `config`, and each step lasts at least one tick of wall time (`conditions`).
    /// lightyear conditions the receiving side: each client's link conditions what the server
    /// sends, the server's link of that client what the client sends.
    pub(in crate::net::tests) fn condition_links(&mut self, config: &LinkConditionerConfig) {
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
    pub(in crate::net::tests) fn rejoin(&mut self, i: usize, id: u64, port: u16) {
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

    pub(in crate::net::tests) fn extra_client(&mut self, id: u64, port: u16) -> ExtraClient {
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

    pub(in crate::net::tests) fn pending(&self, i: usize) -> usize {
        self.clients[i]
            .0
            .world()
            .resource::<PredictedEdits>()
            .pending()
    }
}

/// A client of [`Game::extra_client`].
pub(in crate::net::tests) struct ExtraClient {
    pub(in crate::net::tests) app: App,
    /// Its lightyear `Client` entity.
    pub(in crate::net::tests) client: Entity,
    /// The server's link entity of its in-memory link.
    pub(in crate::net::tests) link: Entity,
}

/// A client app as `main` builds it, minus window, rendering, input and camera, with netcode
/// id `id` and view distance `view`, connected to `server` through a new in-memory link from
/// `port`. Returns the app, its lightyear `Client` entity and the server's link entity.
pub(super) fn client(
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
