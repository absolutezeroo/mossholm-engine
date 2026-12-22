//! The real server plugin and a lightyear client in one process, over the in-memory crossbeam
//! transport with manual time: one `step()` = one `TICK_DURATION` on every app, clients first
//! (same harness as `crates/game_net/tests/client_server.rs`). The world is generated on
//! demand on the server's generation threads, in real time: waits are bounded by a wall-clock
//! deadline, not a step count. A test picks the server's settings with [`NetOptions`].

#![expect(
    clippy::unwrap_used,
    reason = "test harness outside #[test] functions: a failure must abort the test"
)]

use std::collections::{BTreeMap, BTreeSet};
use std::net::{Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::time::Duration;

use bevy::platform::time::Instant;
use bevy::prelude::*;
use bevy::time::TimeUpdateStrategy;
use game_net::{
    DEV_PRIVATE_KEY, IntentChannel, LocalInputMarker, MoveAction, MoveActionState, NetClientPlugin,
    PROTOCOL_ID, PreGameChannel, WriteMoveInput,
};
use game_persistence::IdentityKey;
use game_protocol::{
    ChunkPayload, ClientIntent, FarToClient, MoveInput, PreGameToClient, PreGameToServer,
    RefusalReason, WireContentHash, WorldToClient,
};
use game_server::commands::ServerRights;
use game_server::far::{FarLimits, ServerSurface, TileGenerator, TileStream};
use game_server::roles::DefaultRoleFlight;
use game_server::streaming::{ChunkStream, Interest, StreamingLimits, message_cost};
use game_server::world::{ChunkGeneration, ChunkResidency};
use game_server::{
    ChunkMessages, ContentSnapshot, HostLink, LinkIdentity, LinkPhase, PlayerIds,
    PreGameViolations, ServerPlugin, ServerWorld, SessionPlayer, Sessions, SpawnPoint, WorldLimits,
};
use game_sim::{
    Blocks, FLY_MOMENTUM, FLY_SPEED_MAX, FLY_VERTICAL_ACCEL, LocalTickPlugin, MoveAbilities,
    MoveState, PlayerInput, PrevSimPos, SimPlugin, SimPos, SimVel, TICK_DURATION, VoxelWorld,
};
use game_voxel::{
    BlockRegistry, ChunkPos, ChunkStorage, LocalPos, SubBlockPos, SurfaceTile, TileKey,
};
use game_worldgen::WorldGenerator;
use lightyear::crossbeam::CrossbeamIo;
use lightyear::prelude::client::{Client, Connect, Disconnect, LocalTimelineSync, NetcodeClient};
use lightyear::prelude::server::NetcodeConfig;
use lightyear::prelude::{
    Authentication, Connected, Controlled, ControlledBy, Link, LinkOf, Linked, MessageReceiver,
    MessageRegistry, MessageSender, NetworkTarget, PeerAddr, PingConfig, PingManager, Predicted,
    Replicate, ReplicationReceiver,
};

const SERVER_ADDR: SocketAddr = SocketAddr::new(std::net::IpAddr::V4(Ipv4Addr::LOCALHOST), 5000);
/// Generous: generation runs unoptimized in test builds.
const DEADLINE: Duration = Duration::from_secs(60);
/// Spawn area: every chunk within distance² 2 of the spawn chunk is generated at startup, so
/// the first windows of chunks never wait for generation.
const PREGEN_RADIUS: i32 = 2;

fn worldgen(registry: &BlockRegistry) -> game_content::WorldgenSettings {
    game_content::load_worldgen(
        include_str!("../../../content/mossholm_survival/worldgen.ron"),
        registry,
    )
    .unwrap()
}

fn registry() -> BlockRegistry {
    game_content::test_support::shipped_registry()
}

struct Net {
    server: App,
    client: App,
    /// The `Client` entity in `client`.
    client_entity: Entity,
    /// Its link entity in `server`.
    link: Entity,
    now: Instant,
    /// Server: the client's player is put back here before every step (a held position, so
    /// that gravity never moves it to another chunk).
    hold: Option<SubBlockPos>,
    /// A second sender of the server-to-client channel, so that the channel stays open when
    /// the server drops its end of the link: a stopping server can then tell the client only
    /// through its disconnect packets, as over UDP.
    _keep_open: Box<dyn std::any::Any>,
}

/// The server's settings of a test, and how its client acknowledges chunks.
struct NetOptions {
    limits: StreamingLimits,
    world: WorldLimits,
    /// The default role's flight (`allow_flight`, `max_fly_speed`), as `add_server_plugins`
    /// applies it (step D5-5d).
    flight: DefaultRoleFlight,
    /// The world allows cheats (its `world.ron`, as `insert_world_rules` applies it): flying
    /// is one, so nobody flies without it.
    allow_cheats: bool,
    /// The server-side link is marked [`HostLink`], as the `game` binary marks its own.
    host_link: bool,
    /// How long a join may wait (step S4c-5b), set before the client connects.
    join: game_server::JoinLimits,
    /// The client acknowledges every chunk it receives, as the real client does.
    auto_ack: bool,
    /// The client's netcode id: its identity is `dev_client(client_id)` (step S4c-9).
    client_id: u64,
    /// How the client answers the server's content announcement (step N8-3).
    handshake: Handshake,
    /// The client connects with a connect token carrying this user data (step LAN-2), instead
    /// of building its own from the key.
    user_data: Option<[u8; 256]>,
    /// The client connects with this connect token as it is (one the host's token service
    /// handed out, step LAN-2b); it wins over `user_data` and `client_id`.
    token: Option<lightyear::netcode::ConnectToken>,
    /// The server resolves LAN guests from their token's user data, as the `game` binary's
    /// integrated server does (`LanIdentities`, step LAN-2).
    lan_identities: bool,
    /// The far view's settings (ADR 0046).
    far: FarLimits,
    /// The far view's tile builds; `None`: the world's generator (seed 7), as the binaries
    /// build it.
    tiles: Option<TileGenerator>,
}

/// How the test client answers the server's `Announce` (step N8-3).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Handshake {
    /// `Ready` with the announced hash: a client with the server's content.
    Ready,
    /// Nothing: the test drives the handshake itself.
    Silent,
    /// `Ready` with another hash: a client with other content.
    OtherContent,
}

/// Client: the pre-game messages received, and how to answer `Announce`.
#[derive(Resource)]
struct PreGame {
    handshake: Handshake,
    received: Vec<PreGameToClient>,
}

/// Client: records the server's pre-game messages and answers `Announce` as [`PreGame`] says,
/// with a `Ready` straight away (the real client requests and verifies the snapshot first).
fn answer_pre_game(
    mut clients: Query<
        '_,
        '_,
        (
            &mut MessageReceiver<PreGameToClient>,
            &mut MessageSender<PreGameToServer>,
        ),
    >,
    mut pre_game: ResMut<'_, PreGame>,
) {
    for (mut receiver, mut sender) in &mut clients {
        for message in receiver.receive() {
            if let PreGameToClient::Announce { content_hash } = message {
                let answer = match pre_game.handshake {
                    Handshake::Ready => Some(content_hash),
                    Handshake::OtherContent => Some(WireContentHash([0xee; 32])),
                    Handshake::Silent => None,
                };
                if let Some(content_hash) = answer {
                    sender.send::<PreGameChannel>(PreGameToServer::Ready { content_hash });
                }
            }
            pre_game.received.push(message);
        }
    }
}

impl Default for NetOptions {
    fn default() -> Self {
        Self {
            limits: StreamingLimits::default(),
            world: WorldLimits::default(),
            flight: DefaultRoleFlight::default(),
            allow_cheats: false,
            host_link: false,
            join: game_server::JoinLimits::default(),
            auto_ack: true,
            client_id: 1,
            handshake: Handshake::Ready,
            user_data: None,
            token: None,
            lan_identities: false,
            far: FarLimits::default(),
            tiles: None,
        }
    }
}

impl Net {
    /// A started server with a small generated world and one connected, synchronized client
    /// that acknowledges every chunk it receives.
    fn new() -> Self {
        Self::with(NetOptions::default())
    }

    /// Same, with these `options`.
    fn with(options: NetOptions) -> Self {
        Self::build(options, None, None)
    }

    /// Same, without a world database but with player loads the test answers by hand
    /// (step S4c-5b): the client connects, and its join waits for the answer.
    fn with_manual_player_loads(
        options: NetOptions,
    ) -> (Self, game_persistence::ManualPlayerLoads) {
        let (loads, manual) = game_persistence::manual_player_loads(16);
        (Self::build(options, None, Some(loads)), manual)
    }

    /// Same, on the world database `db` (step S4b-5c): the spawn area and every chunk
    /// acquired later are loaded from it first; edits are saved in it.
    fn with_database(
        db: game_persistence::WorldDb,
        options: NetOptions,
    ) -> (Self, game_persistence::WriterThread) {
        let game_persistence::WorldDb {
            client,
            loads,
            player_loads,
            writer,
            info,
        } = db;
        let players = (player_loads, PlayerIds::starting_at(info.next_player));
        (
            Self::build(options, Some((client, loads, players)), None),
            writer,
        )
    }

    fn build(
        options: NetOptions,
        database: Option<(
            game_persistence::DbClient,
            game_persistence::ChunkLoads,
            (game_persistence::PlayerLoads, PlayerIds),
        )>,
        manual_player_loads: Option<game_persistence::PlayerLoads>,
    ) -> Self {
        let NetOptions {
            limits,
            world,
            flight,
            allow_cheats,
            host_link,
            join,
            auto_ack,
            client_id,
            handshake,
            user_data,
            token,
            lan_identities,
            far,
            tiles,
        } = options;
        let now = Instant::now();
        let registry = registry();

        let mut server = App::new();
        server.add_plugins((MinimalPlugins, ServerPlugin));
        server.insert_resource(join);
        // The registry first: the spawn area's sky reads its blockers from it.
        game_server::insert_world_registry(&mut server, registry.clone()).unwrap();
        let generator = WorldGenerator::new(7, &worldgen(&registry), &registry).unwrap();
        match database {
            Some((client, loads, (player_loads, player_ids))) => {
                let saved =
                    game_server::world::SavedBlocks::of(std::sync::Arc::new(registry.clone()));
                ServerWorld::open(generator, PREGEN_RADIUS, &loads, &saved)
                    .unwrap()
                    .insert_into(&mut server);
                server
                    .insert_resource(game_server::world::WorldDatabase(client))
                    .insert_resource(game_server::world::WorldLoads(loads))
                    .insert_resource(game_server::world::WorldPlayerLoads(player_loads))
                    .insert_resource(player_ids);
            }
            None => {
                ServerWorld::new(generator, PREGEN_RADIUS)
                    .unwrap()
                    .insert_into(&mut server);
                if let Some(loads) = manual_player_loads {
                    server
                        .insert_resource(game_server::world::WorldPlayerLoads(loads))
                        .insert_resource(PlayerIds::default());
                }
            }
        }
        if lan_identities {
            server.insert_resource(game_server::LanIdentities);
        }
        server.insert_resource(limits).insert_resource(world);
        // The far view as `generate_world` wires it: a tile generator of its own.
        let tiles = tiles.unwrap_or_else(|| {
            let registry = server.world().resource::<Blocks>().0.clone();
            let generator = WorldGenerator::new(7, &worldgen(&registry), &registry).unwrap();
            TileGenerator::new(std::sync::Arc::new(generator))
        });
        server.insert_resource(far).insert_resource(tiles);
        game_server::insert_default_role_flight(&mut server, flight);
        server
            .world_mut()
            .resource_mut::<ServerRights>()
            .cheats_allowed = allow_cheats;
        server.finish();
        server.cleanup();
        server
            .world_mut()
            .resource_mut::<Time<Real>>()
            .update_with_instant(now);
        // As the binaries start it; no transport: the link below is spawned by hand.
        let server_entity = game_server::start_netcode(
            &mut server,
            NetcodeConfig {
                protocol_id: PROTOCOL_ID,
                private_key: DEV_PRIVATE_KEY,
                // Crossbeam has no socket address to check tokens against.
                server_addr_check: false,
                ..default()
            },
            (),
        );

        let mut client = App::new();
        client
            .add_plugins((MinimalPlugins, NetClientPlugin))
            .add_plugins(SimPlugin.build().disable::<LocalTickPlugin>())
            .insert_resource(Blocks(registry))
            .insert_resource(Received {
                auto_ack,
                ..default()
            })
            .insert_resource(PreGame {
                handshake,
                received: Vec::new(),
            })
            .insert_resource(FarReceived {
                auto_ack: true,
                ..default()
            })
            .add_systems(
                Update,
                (drain_world_messages, answer_pre_game, drain_far_messages),
            );
        client.finish();
        client.cleanup();
        // `CrossbeamIo::new_pair`, with a spare sender to the client (`_keep_open`).
        let (to_client, client_rx) = crossbeam_channel::unbounded();
        let (to_server, server_rx) = crossbeam_channel::unbounded();
        let keep_open = to_client.clone();
        let client_io = CrossbeamIo::new(to_server, client_rx);
        let server_io = CrossbeamIo::new(to_client, server_rx);
        let auth = match (token, user_data) {
            (Some(token), _) => Authentication::Token(token),
            (None, None) => Authentication::Manual {
                server_addr: SERVER_ADDR,
                client_id,
                private_key: DEV_PRIVATE_KEY,
                protocol_id: PROTOCOL_ID,
            },
            // As the host's token service mints them (step LAN-2).
            (None, Some(data)) => Authentication::Token(
                lightyear::netcode::ConnectToken::build(
                    SERVER_ADDR,
                    PROTOCOL_ID,
                    client_id,
                    DEV_PRIVATE_KEY,
                )
                .user_data(data)
                .generate()
                .unwrap(),
            ),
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
        if host_link {
            server.world_mut().entity_mut(link).insert(HostLink);
        }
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
            hold: None,
            _keep_open: Box::new(keep_open),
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
        if let Some(feet) = self.hold {
            self.teleport(feet);
        }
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

    #[track_caller]
    fn step_until(&mut self, done: impl FnMut(&mut Self) -> bool) {
        self.step_until_or(done, |_| String::new());
    }

    /// `step_until`, and on the deadline the panic tells what `describe` says of the state
    /// (to diagnose a wait that never ends instead of guessing).
    #[track_caller]
    fn step_until_or(
        &mut self,
        mut done: impl FnMut(&mut Self) -> bool,
        describe: impl Fn(&Self) -> String,
    ) {
        let deadline = std::time::Instant::now() + DEADLINE;
        while !done(&mut *self) {
            assert!(
                std::time::Instant::now() < deadline,
                "condition not reached after {DEADLINE:?}: {}",
                describe(self)
            );
            self.step();
        }
    }

    /// Server: holds the client's player in the middle of chunk `pos` (see `hold`).
    fn hold_in(&mut self, pos: ChunkPos) {
        let block = pos.block(LocalPos::new(16, 16, 16).unwrap());
        self.hold = Some(SubBlockPos::from_block(block));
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

    /// The cylinder `interest` around `centre`.
    fn wanted(interest: Interest, centre: ChunkPos) -> BTreeSet<ChunkPos> {
        interest.wanted(centre).into_iter().collect()
    }

    /// Server: whether chunk `pos` is loaded.
    fn server_has(&self, pos: ChunkPos) -> bool {
        self.server
            .world()
            .resource::<VoxelWorld>()
            .chunk(pos)
            .is_some()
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
        (received.held.clone(), received.chunk_data)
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

    /// Client: sends `SetViewDistance` requests with these radii, in one frame.
    fn view(&mut self, radii: &[u8]) {
        let mut sender = self
            .client
            .world_mut()
            .get_mut::<MessageSender<ClientIntent>>(self.client_entity)
            .unwrap();
        for &chunks in radii {
            sender.send::<IntentChannel>(ClientIntent::SetViewDistance { chunks });
        }
    }

    /// Client: the `ViewDistance` answers received so far, in order.
    fn view_answers(&self) -> Vec<u8> {
        let received = self.client.world().resource::<Received>();
        received
            .messages
            .iter()
            .filter_map(|message| match message {
                WorldToClient::ViewDistance { chunks } => Some(*chunks),
                _ => None,
            })
            .collect()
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
    #[track_caller]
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
    /// The chunks the client holds: received and not unloaded since.
    held: BTreeSet<ChunkPos>,
    /// `ChunkData` messages received.
    chunk_data: usize,
    /// `ChunkUnload` messages received.
    unloads: usize,
    /// Acknowledge the chunks of each frame, as the real client does.
    auto_ack: bool,
    /// A modified client: every frame, acknowledge this many chunks, received or not.
    flood_ack: Option<u16>,
}

impl Received {
    /// Keeps `message`, counted as it arrives (never by scanning the history again).
    fn record(&mut self, message: WorldToClient) {
        match &message {
            WorldToClient::ChunkData { pos, .. } => {
                self.held.insert(*pos);
                self.chunk_data += 1;
            }
            WorldToClient::ChunkUnload { pos } => {
                self.held.remove(pos);
                self.unloads += 1;
            }
            _ => {}
        }
        self.messages.push(message);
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
        let before = received.chunk_data;
        for message in receiver.receive() {
            received.record(message);
        }
        let count = u16::try_from(received.chunk_data - before).unwrap();
        if received.auto_ack && count > 0 {
            sender.send::<IntentChannel>(ClientIntent::ChunkAck { count });
        }
        if let Some(count) = received.flood_ack {
            sender.send::<IntentChannel>(ClientIntent::ChunkAck { count });
        }
    }
}

/// A temporary folder, removed when dropped (a failed test included). Integration tests do
/// not see the crate's `cfg(test)` helpers.
struct TempDir(PathBuf);

impl TempDir {
    /// An empty folder `voxel-connection-<name>-<process id>` in the system's temporary folder.
    fn new(name: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("voxel-connection-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Every chunk of the cylinder, generated on demand beyond the spawn area, arrives once,
/// strictly nearest first (no view bonus: the plain order; the view-aware order is tested in
/// `streaming/order.rs` and `streaming/client_state.rs`), equal to the server's.
#[test]
fn client_receives_its_chunks_nearest_first_and_its_own_player() {
    let interest = Interest::new(4, 2).unwrap();
    let mut net = Net::with(NetOptions {
        limits: StreamingLimits {
            interest,
            view_bonus: 0,
            // The symmetric cylinder these expectations are written for: the reach toward
            // the ground has its own test, `a_player_high_above_the_ground_receives_it`.
            ground_layers: 0,
            ..StreamingLimits::default()
        },
        ..NetOptions::default()
    });
    let centre = net.spawn_chunk();
    let expected: Vec<_> = Net::wanted(interest, centre).into_iter().collect();
    assert!(expected.len() > 13 * 5, "more than the spawn area");
    // The world messages but the list of commands the player may run (step D5-10).
    let world_messages = |net: &Net| -> Vec<WorldToClient> {
        net.client
            .world()
            .resource::<Received>()
            .messages
            .iter()
            .filter(|message| !matches!(message, WorldToClient::CommandNames { .. }))
            .cloned()
            .collect()
    };
    net.step_until(|net| world_messages(net).len() >= expected.len());

    let server_world = net.server.world().resource::<VoxelWorld>().clone();
    let received = &world_messages(&net);
    assert_eq!(received.len(), expected.len(), "one message per chunk");
    let mut positions: Vec<ChunkPos> = Vec::new();
    for message in received {
        let WorldToClient::ChunkData { pos, payload, .. } = message else {
            panic!("unexpected {message:?}");
        };
        let chunk = match payload {
            ChunkPayload::Uniform(block) => ChunkStorage::Uniform(*block),
            ChunkPayload::Encoded(bytes) => {
                ChunkStorage::decode_compressed(bytes.as_bytes()).unwrap()
            }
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
    assert_eq!(positions, expected, "every chunk of the cylinder, once");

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
    hold_buttons(&mut net, MoveInput::FORWARD);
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

/// Client: sends `buttons` (yaw 0, base fly speed level) at every tick from now on.
fn hold_buttons(net: &mut Net, buttons: u8) {
    hold_input(net, buttons, 0);
}

/// Client: sends `buttons` (yaw 0) requesting the fly speed level `fly_speed` at every tick
/// from now on.
fn hold_input(net: &mut Net, buttons: u8, fly_speed: i8) {
    hold_move(
        net,
        MoveInput {
            yaw: 0,
            buttons,
            fly_speed,
            modes: 0,
        },
    );
}

/// Client: sends `input` at every tick from now on.
fn hold_move(net: &mut Net, input: MoveInput) {
    net.client.add_systems(
        FixedPreUpdate,
        (move |mut inputs: Query<'_, '_, &mut MoveActionState, With<LocalInputMarker>>| {
            for mut action in &mut inputs {
                action.0 = MoveAction(input);
            }
        })
        .in_set(WriteMoveInput),
    );
}

/// Server: the single player's position, movement state and abilities.
fn server_player(net: &mut Net) -> (SimPos, MoveState, MoveAbilities) {
    let world = net.server.world_mut();
    let players: Vec<_> = world
        .query::<(&SimPos, &MoveState, &MoveAbilities)>()
        .iter(world)
        .map(|(pos, state, abilities)| (*pos, *state, *abilities))
        .collect();
    // A helper, not a `#[test]`: `assert!` rather than `panic!` (clippy::panic).
    assert_eq!(players.len(), 1, "one player expected: {players:?}");
    players[0]
}

/// ADR 0026: a client holding FLY without the server's permission does not fly: the server
/// simulates a plain jump (once, held JUMP never jumps again) and the player lands back.
#[test]
fn fly_bit_without_the_capability_does_not_fly() {
    let mut net = Net::new();
    let player = net.own_player();
    let spawn = net.server.world().resource::<SpawnPoint>().0;
    hold_buttons(&mut net, MoveInput::FLY | MoveInput::JUMP);
    net.steps(90);

    let (pos, state, abilities) = server_player(&mut net);
    assert!(!abilities.fly, "not granted by default");
    assert!(!state.flying());
    assert_eq!(pos.0, spawn, "jumped once and landed back on the spawn");
    // The client's prediction agrees: it never had the capability either.
    assert_eq!(
        net.client.world().get::<MoveAbilities>(player),
        Some(&MoveAbilities::default())
    );
}

/// ADR 0026: with the server's permission, the same input flies up on the server, and the
/// capability is replicated to the client's predicted player.
#[test]
fn fly_bit_with_the_capability_flies_on_the_server() {
    let mut net = Net::with(NetOptions {
        flight: DefaultRoleFlight {
            fly: true,
            max_fly_speed: 0,
        },
        allow_cheats: true,
        ..NetOptions::default()
    });
    let player = net.own_player();
    let spawn = net.server.world().resource::<SpawnPoint>().0;
    assert_eq!(
        net.client.world().get::<MoveAbilities>(player),
        Some(&MoveAbilities {
            fly: true,
            max_fly_speed: 0,
            noclip: false,
        }),
        "replicated with the player"
    );
    hold_buttons(&mut net, MoveInput::FLY | MoveInput::JUMP);
    net.steps(90);

    let (pos, state, abilities) = server_player(&mut net);
    assert!(abilities.fly);
    assert!(state.flying());
    // ≈ 7.5 blocks/s up for most of 3 s, minus the input delay: well above a jump.
    assert!(
        pos.0.y > spawn.y + 10 * game_voxel::SUB_BLOCK_UNITS,
        "{pos:?} from {spawn:?}"
    );
    assert_eq!((pos.0.x, pos.0.z), (spawn.x, spawn.z), "straight up");
}

/// ADR 0031 (step D5-8b): the owner of a world that allows cheats holds `mossholm.noclip` and
/// flies down through the ground on the server; a player that may fly but not noclip, sending
/// the same input (the noclip bit included), lands on it.
#[test]
fn noclip_goes_through_the_ground_on_the_server_with_its_capability_only() {
    for host_link in [true, false] {
        let mut net = Net::with(NetOptions {
            flight: DefaultRoleFlight {
                fly: true,
                max_fly_speed: 0,
            },
            allow_cheats: true,
            host_link,
            ..NetOptions::default()
        });
        let _ = net.own_player();
        let spawn = net.server.world().resource::<SpawnPoint>().0;
        hold_move(
            &mut net,
            MoveInput {
                yaw: 0,
                buttons: MoveInput::FLY | MoveInput::SNEAK,
                fly_speed: 0,
                modes: MoveInput::NOCLIP,
            },
        );
        net.steps(90);
        let (pos, state, abilities) = server_player(&mut net);
        let u = game_voxel::SUB_BLOCK_UNITS;
        assert_eq!(abilities.noclip, host_link, "replicated grant");
        if host_link {
            assert!(state.noclipping());
            assert!(pos.0.y < spawn.y - 3 * u, "{pos:?} from {spawn:?}");
        } else {
            assert!(!state.noclipping());
            assert!(pos.0.y > spawn.y - u, "{pos:?} from {spawn:?}");
        }
    }
}

/// ADR 0031 (step D5-8b, trap 2 of the research): the owner noclips down into the ground,
/// then loses noclip (its link's rights replaced by a guest's, as a `/role` would): the server
/// moves it out of the blocks at once, and it never ends a tick inside them again while it
/// flies on with the same input.
#[test]
fn a_noclipper_losing_noclip_underground_is_moved_out_on_the_server() {
    let mut net = Net::with(NetOptions {
        flight: DefaultRoleFlight {
            fly: true,
            max_fly_speed: 0,
        },
        allow_cheats: true,
        host_link: true,
        ..NetOptions::default()
    });
    let _ = net.own_player();
    let spawn = net.server.world().resource::<SpawnPoint>().0;
    hold_move(
        &mut net,
        MoveInput {
            yaw: 0,
            buttons: MoveInput::FLY | MoveInput::SNEAK,
            fly_speed: 0,
            modes: MoveInput::NOCLIP,
        },
    );
    let inside = |net: &mut Net| {
        let (pos, _, _) = server_player(net);
        let world = net.server.world();
        game_sim::overlaps_solid(
            world.resource::<game_sim::VoxelWorld>(),
            &world.resource::<game_sim::Blocks>().0,
            game_sim::player_aabb(pos.0),
        )
    };
    net.step_until(|net| {
        let (pos, _, _) = server_player(net);
        pos.0.y < spawn.y - 4 * game_voxel::SUB_BLOCK_UNITS && inside(net)
    });
    let guest = net
        .server
        .world()
        .resource::<ServerRights>()
        .rights_of(game_persistence::IdentityProvider::DevClient);
    net.server.world_mut().entity_mut(net.link).insert(guest);
    net.steps(1);
    assert!(!inside(&mut net), "moved out in the tick of the change");
    for _ in 0..30 {
        net.steps(1);
        assert!(!inside(&mut net));
    }
    let (_, state, abilities) = server_player(&mut net);
    assert!(!abilities.noclip && !state.noclipping());
}

/// ADR 0026, integrated server, steps S4c-4 and D5-5d: the link marked [`HostLink`] only,
/// resolved to the `local_host` identity, is the owner, which holds `mossholm.fly` at every speed
/// level without `allow_flight`, in a world that allows cheats only (flying is one). The test
/// client's netcode id is 1, what the host used to be recognised by: without the marker it is
/// a development client of the default role and does not fly.
#[test]
fn the_host_alone_may_fly() {
    for (host_link, allow_cheats, granted) in [
        (true, true, true),
        (false, true, false),
        (true, false, false),
    ] {
        let mut net = Net::with(NetOptions {
            allow_cheats,
            host_link,
            ..NetOptions::default()
        });
        let player = net.own_player();
        let identity = net.server.world().get::<LinkIdentity>(net.link).cloned();
        let expected = if host_link {
            IdentityKey::local_host()
        } else {
            IdentityKey::dev_client(1)
        };
        assert_eq!(
            identity,
            Some(LinkIdentity(expected)),
            "host link {host_link}"
        );
        let (_, _, abilities) = server_player(&mut net);
        let case = format!("host link {host_link}, cheats {allow_cheats}");
        assert_eq!(abilities.fly, granted, "{case}");
        // The host may fly at every speed level; the others keep the default abilities.
        let max = if granted { FLY_SPEED_MAX } else { 0 };
        assert_eq!(abilities.max_fly_speed, max, "{case}");
        assert_eq!(
            net.client.world().get::<MoveAbilities>(player),
            Some(&abilities),
            "replicated"
        );
    }
}

/// Holds FLY + JUMP requesting the fastest fly speed level for `ticks` ticks, and returns
/// the highest upward speed the **server** simulated for the player, and its final state.
fn fastest_climb(net: &mut Net, ticks: usize) -> (i32, MoveState) {
    hold_input(net, MoveInput::FLY | MoveInput::JUMP, i8::MAX);
    let mut fastest = 0;
    for _ in 0..ticks {
        net.steps(1);
        let world = net.server.world_mut();
        let speeds: Vec<i32> = world
            .query::<&SimVel>()
            .iter(world)
            .map(|vel| vel.0.y)
            .collect();
        fastest = speeds.into_iter().fold(fastest, i32::max);
    }
    let (_, state, _) = server_player(net);
    (fastest, state)
}

/// The base fly speed level's vertical top speed, the fixed point of the fly drag:
/// `a / (1 − momentum)`, in units per tick.
fn base_fly_top_speed() -> i32 {
    FLY_VERTICAL_ACCEL * (1 << 16) / ((1 << 16) - FLY_MOMENTUM)
}

/// ADR 0026 amendment (fly speed levels): a client requesting a level above its grant flies
/// on the server at the granted maximum only. Here the grant is the base level, so the upward
/// speed never exceeds the base vertical top speed (≈ 1025 units/tick), although the input
/// asks for 8 times that.
#[test]
fn a_fly_speed_above_the_grant_flies_at_the_grant_only() {
    let mut net = Net::with(NetOptions {
        flight: DefaultRoleFlight {
            fly: true,
            max_fly_speed: 0,
        },
        allow_cheats: true,
        ..NetOptions::default()
    });
    net.own_player();
    let (fastest, state) = fastest_climb(&mut net, 60);
    assert!(state.flying());
    let base_top = base_fly_top_speed();
    assert!(
        fastest > base_top * 9 / 10 && fastest <= base_top,
        "{fastest} against the base top speed {base_top}"
    );
}

/// The same request with the fastest level granted is honoured: the cap above is the grant,
/// not a lower ceiling elsewhere.
#[test]
fn a_granted_fly_speed_is_honoured_on_the_server() {
    let mut net = Net::with(NetOptions {
        flight: DefaultRoleFlight {
            fly: true,
            max_fly_speed: FLY_SPEED_MAX,
        },
        allow_cheats: true,
        ..NetOptions::default()
    });
    let player = net.own_player();
    assert_eq!(
        net.client
            .world()
            .get::<MoveAbilities>(player)
            .map(|abilities| abilities.max_fly_speed),
        Some(FLY_SPEED_MAX),
        "replicated with the player"
    );
    // A few ticks of the fastest climb (≈ 2 blocks per tick at its top) already exceed
    // twice the base top speed; few enough to stay in the generated spawn area.
    let (fastest, _) = fastest_climb(&mut net, 20);
    assert!(fastest > 2 * base_fly_top_speed(), "{fastest}");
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
            // Server -> client only: the pre-game handshake (protocol v9).
            "game_protocol::pre_game::PreGameToClient",
            // Client -> server: `RequestSnapshot` asks for the registry, once per session,
            // never for a chunk; `Ready` names a content hash. Both fixed-size (N8-2).
            "game_protocol::pre_game::PreGameToServer",
            // Server -> client only: the far view's tiles (ADR 0046), which the server alone
            // chooses; the client sends only a radius and acks (`ClientIntent`).
            "game_protocol::far::FarToClient",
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

/// Step S4b-7b: a stopping server triggers lightyear's `Stop` inside a frame, so its client
/// is told by the disconnect packets themselves (the harness keeps the channel to the client
/// open, as UDP would) within a few frames, not by netcode's 3 s timeout; and while stopping,
/// an edit is not applied (the world being saved stops changing). A `Stop` triggered between
/// frames would despawn the link before the packets leave, and this test would time out.
#[test]
fn a_stopping_server_tells_its_clients_and_applies_no_more_edits() {
    use game_voxel::{BlockId, BlockPos};
    use lightyear::prelude::client::{Disconnected, DisconnectedReason};

    let mut net = Net::new();
    net.own_player();
    let (_, feet) = net.server_players()[0];
    let below = feet.0.block();
    // Control: while running, breaking the block under the feet is applied.
    let first = BlockPos::new(below.x, below.y - 1, below.z);
    assert_ne!(server_block(&net, first), Some(BlockId::AIR));
    send_break(&mut net, 0, first);
    net.step_until(|net| server_block(net, first) == Some(BlockId::AIR));
    // Past the edit cooldown and the rate limiter: only `Stopping` can refuse the next one.
    net.steps(30);
    // Stopping: the next one, sent in the same frame, is not.
    let second = BlockPos::new(first.x, first.y - 1, first.z);
    let before = server_block(&net, second);
    assert_ne!(before, Some(BlockId::AIR));
    net.server.insert_resource(game_server::Stopping);
    send_break(&mut net, 1, second);
    let mut frames = 0;
    let mut reason = None;
    net.step_until(|net| {
        frames += 1;
        reason = net
            .client
            .world()
            .get::<Disconnected>(net.client_entity)
            .map(|disconnected| disconnected.reason.clone());
        reason.is_some()
    });
    assert!(
        matches!(reason, Some(DisconnectedReason::ByPeer(_))),
        "{reason:?}"
    );
    // A few frames at 30 Hz, far below the 3 s (90 frames) timeout.
    assert!(frames <= 5, "told after {frames} frames");
    assert_eq!(
        server_block(&net, second),
        before,
        "an edit applied while stopping"
    );
    assert!(
        net.server_players().is_empty(),
        "the player went with its link"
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
    let mut net = Net::with(NetOptions {
        limits,
        auto_ack: false,
        ..NetOptions::default()
    });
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

/// ADR 0014, steps S2 and S3: moving away from the spawn streams the chunks generated on
/// demand around the new chunk and unloads what leaves the retained cylinder (R + 2), keeping
/// the rest (hysteresis); coming back streams the unloaded chunks again.
#[test]
fn crossing_chunks_streams_generated_chunks_and_unloads_with_hysteresis() {
    let interest = Interest::new(2, 1).unwrap();
    let mut net = Net::with(NetOptions {
        limits: StreamingLimits {
            interest,
            window: 8,
            // The symmetric cylinder these expectations are written for: the reach toward
            // the ground has its own test, `a_player_high_above_the_ground_receives_it`.
            ground_layers: 0,
            ..StreamingLimits::default()
        },
        ..NetOptions::default()
    });
    let home = net.spawn_chunk();
    net.hold_in(home);
    let first = Net::wanted(interest, home);
    assert!(first.len() > 8, "several windows");
    net.step_until(|net| net.received().0 == first);

    // Four chunks east, beyond the spawn area: generated on demand and sent, the far side of
    // the old cylinder is unloaded, the near side is kept.
    let east = home.offset(4, 0, 0);
    assert!(!net.server_has(east), "not generated yet");
    net.hold_in(east);
    let retained = interest.retained();
    let kept: BTreeSet<_> = first
        .iter()
        .copied()
        .filter(|&pos| retained.contains(east, pos))
        .collect();
    assert!(!kept.is_empty() && kept.len() < first.len());
    assert!(
        kept.iter().any(|&pos| !interest.contains(east, pos)),
        "some kept only by the hysteresis"
    );
    let now_held: BTreeSet<_> = Net::wanted(interest, east).union(&kept).copied().collect();
    let unloaded = first.len() - kept.len();
    net.step_until(|net| net.received().0 == now_held);
    assert_eq!(net.client.world().resource::<Received>().unloads, unloaded);
    net.steps(10);
    assert_eq!(net.received().0, now_held, "nothing more");

    // Back home: the unloaded chunks are queued and sent again; the east side beyond the
    // retained cylinder is unloaded.
    let sent = net.received().1;
    net.hold_in(home);
    let back: BTreeSet<_> = first
        .union(
            &Net::wanted(interest, east)
                .into_iter()
                .filter(|&pos| retained.contains(home, pos))
                .collect(),
        )
        .copied()
        .collect();
    net.step_until(|net| net.received().0 == back);
    assert_eq!(net.received().1, sent + unloaded);
    let stream = net.stream();
    assert_eq!((stream.excess_acks, stream.dropped_acks), (0, 0));
}

/// ADR 0014 amendment of 2026-12-20 (the owner's report: the sea floor missing under a
/// flight): a player held far above the generated ground has its cylinder reach down to it,
/// through the server's real `stream_chunks`, sky and generator, and receives the ground's
/// chunk under it.
#[test]
fn a_player_high_above_the_ground_receives_it() {
    let interest = Interest::new(2, 1).unwrap();
    let mut net = Net::with(NetOptions {
        limits: StreamingLimits {
            interest,
            window: 64,
            ..StreamingLimits::default()
        },
        ..NetOptions::default()
    });
    // Eight chunk columns east, far from everything sent at the spawn: first high up, until
    // the server knows the ground there.
    let far = net.spawn_chunk().offset(8, 0, 0);
    let ground_near = |net: &Net| {
        net.server
            .world()
            .resource::<game_server::world::ServerSky>()
            .ground_near(far.x, far.z)
    };
    net.hold_in(far.offset(0, 10, 0));
    net.step_until(|net| ground_near(net).is_some());
    let ground = ground_near(&net).unwrap();
    // Six layers above that ground: a half-height of 1 draws only the player's layer.
    let high = ChunkPos::new(far.x, ground + 6, far.z);
    let floor = ChunkPos::new(far.x, ground, far.z);
    assert!(!interest.drawn().contains(high, floor));
    assert!(!net.received().0.contains(&floor), "not sent before");
    net.hold_in(high);
    net.step_until_or(
        |net| {
            let stream = net.stream();
            stream.chunks().centre() == Some(high)
                && stream.chunks().interest().below() == 8
                && net.received().0.contains(&floor)
        },
        |net| {
            let stream = net.stream();
            format!(
                "centre {:?}, below {}, queue {:?}",
                stream.chunks().centre(),
                stream.chunks().interest().below(),
                stream.chunks().queue_cursor()
            )
        },
    );
    assert!(
        net.stream()
            .chunks()
            .interest()
            .drawn()
            .contains(high, floor)
    );
}

/// Step S3: a player walking east, chunk after chunk, receives the chunks generated ahead of
/// it, nearest first; the server drops the unmodified chunks no player wants after the delay
/// (never those the client still holds, nor the pinned spawn area).
#[test]
fn walking_away_generates_ahead_and_unloads_behind() {
    let interest = Interest::new(2, 1).unwrap();
    let delay = 15;
    let mut net = Net::with(NetOptions {
        limits: StreamingLimits {
            interest,
            // The symmetric cylinder these expectations are written for: the reach toward
            // the ground has its own test, `a_player_high_above_the_ground_receives_it`.
            ground_layers: 0,
            ..StreamingLimits::default()
        },
        world: WorldLimits {
            unload_delay_ticks: delay,
            ..WorldLimits::default()
        },
        ..NetOptions::default()
    });
    let home = net.spawn_chunk();
    let retained = interest.retained();
    let mut held = BTreeSet::new();
    for step in 0..=10 {
        let here = home.offset(step, 0, 0);
        net.hold_in(here);
        let wanted = Net::wanted(interest, here);
        net.step_until(|net| wanted.is_subset(&net.received().0));
        held = net.received().0;
        assert!(
            held.iter().all(|&pos| retained.contains(here, pos)),
            "the client holds only its retained cylinder"
        );
    }
    let generated = net.server.world().resource::<ChunkGeneration>().generated;
    assert!(
        generated >= 10 * 3 * 3,
        "a new slice of chunks per step: {generated}"
    );

    // Behind the player, beyond its retained cylinder and the spawn area: dropped once idle.
    let end = home.offset(10, 0, 0);
    let behind: Vec<_> = Net::wanted(interest, home)
        .into_iter()
        .filter(|&pos| !retained.contains(end, pos))
        .filter(|&pos| {
            !net.server
                .world()
                .resource::<ChunkResidency>()
                .is_pinned(pos)
        })
        .chain((3..6).map(|x| home.offset(x, 0, 0)))
        .collect();
    net.step_until(|net| behind.iter().all(|&pos| !net.server_has(pos)));
    assert!(
        held.iter().all(|&pos| net.server_has(pos)),
        "what the client holds stays loaded"
    );
    assert!(net.server_has(home), "the spawn area is pinned");
    assert!(net.server.world().resource::<ChunkResidency>().unloaded > 0);
}

/// A modified client acknowledges a full window every frame without reading anything: the
/// window no longer limits it, the server-side byte budget does (each tick sends at most the
/// budget plus one chunk of overdraft, and some ticks stop on the budget with room left in the
/// window), and its excess acks throttle the link to an eighth of the budget.
#[test]
fn a_client_acking_everything_instantly_gets_the_byte_budget_then_is_throttled() {
    // A small budget: compressed chunks (protocol v8) are a few hundred bytes each, and the
    // test world must outlast ten ticks of it.
    let (window, rate) = (8_u16, 1024_u64);
    let mut net = Net::with(NetOptions {
        limits: StreamingLimits {
            interest: Interest::DEFAULT,
            window: usize::from(window),
            bytes_per_tick: 1024,
            burst_bytes: 1024,
            ack_abuse_threshold: 40,
            ..StreamingLimits::default()
        },
        // No ack while connecting: at most a window is sent before the flood starts.
        auto_ack: false,
        ..NetOptions::default()
    });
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
        // Stopped by the budget: the next chunk is generated, and there is room in the
        // window.
        let next_ready = chunks.next_queued().is_some_and(|pos| {
            net.server
                .world()
                .resource::<ChunkMessages>()
                .revision(pos)
                .is_some()
        });
        if !after.throttled() && next_ready && chunks.in_flight_len() < usize::from(window) {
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

/// ADR 0014, amendment of 2026-12-10: a view distance request is capped by the server's
/// maximum and answered with the granted radius, then the link's cylinder follows it (generated
/// on demand); a request below the protocol's range is clamped, and shrinking unloads only
/// what leaves the new retained cylinder.
#[test]
fn a_view_distance_request_is_capped_clamped_answered_and_streamed() {
    let interest = Interest::new(2, 1).unwrap();
    let mut net = Net::with(NetOptions {
        limits: StreamingLimits {
            interest,
            max_view_radius: Some(5),
            view_cooldown_ticks: 1,
            // The symmetric cylinder these expectations are written for: the reach toward
            // the ground has its own test, `a_player_high_above_the_ground_receives_it`.
            ground_layers: 0,
            ..StreamingLimits::default()
        },
        ..NetOptions::default()
    });
    let home = net.spawn_chunk();
    net.hold_in(home);
    let first = Net::wanted(interest, home);
    net.step_until(|net| net.received().0 == first);
    assert_eq!(
        net.stream().view_radius(),
        2,
        "no request yet: streaming_radius"
    );

    // Asks for 9: the server's cap, 5, is granted and streamed.
    net.view(&[9]);
    net.step_until(|net| !net.view_answers().is_empty());
    assert_eq!(net.view_answers(), [5]);
    let large = Interest::new(5, 1).unwrap();
    let wide = Net::wanted(large, home);
    net.step_until(|net| net.received().0 == wide);
    assert_eq!(net.stream().clamped_view_requests, 0);

    // Asks for 0: clamped to 2. Only the chunks outside the new retained cylinder (R + 2)
    // are unloaded, before the answer on the same ordered channel.
    let unloads = net.client.world().resource::<Received>().unloads;
    net.view(&[0]);
    net.step_until(|net| net.view_answers().len() == 2);
    assert_eq!(net.view_answers(), [5, 2]);
    let kept: BTreeSet<_> = wide
        .iter()
        .copied()
        .filter(|&pos| interest.retained().contains(home, pos))
        .collect();
    assert!(kept.len() < wide.len());
    assert_eq!(net.received().0, kept, "unloads arrive before the answer");
    assert_eq!(
        net.client.world().resource::<Received>().unloads - unloads,
        wide.len() - kept.len()
    );
    let stream = net.stream();
    assert_eq!((stream.view_radius(), stream.clamped_view_requests), (2, 1));
    net.steps(10);
    assert_eq!(net.received().0, kept, "nothing more is sent");
}

/// A flood of view distance requests: the server applies one per cooldown, the latest pending
/// one, answers each applied request once, and counts the requests it replaced.
#[test]
fn view_distance_requests_are_rate_limited_and_the_latest_wins() {
    let cooldown = 10;
    let mut net = Net::with(NetOptions {
        limits: StreamingLimits {
            interest: Interest::new(2, 1).unwrap(),
            max_view_radius: Some(4),
            view_cooldown_ticks: cooldown,
            ..StreamingLimits::default()
        },
        ..NetOptions::default()
    });
    // One frame: four requests, read together; the last one wins.
    net.view(&[3, 4, 2, 3]);
    net.step_until(|net| !net.view_answers().is_empty());
    net.steps(2);
    assert_eq!(net.view_answers(), [3]);
    let stream = net.stream();
    assert_eq!(
        (stream.view_requests, stream.superseded_view_requests),
        (4, 3)
    );
    // The next request waits for the cooldown: not applied in the next few ticks.
    net.view(&[4]);
    net.steps(5);
    assert_eq!(net.view_answers(), [3], "still cooling down");
    net.step_until(|net| net.view_answers().len() == 2);
    assert_eq!(net.view_answers(), [3, 4]);
    assert_eq!(net.stream().view_radius(), 4);
}

/// Step S4b-4, end to end: a client breaks a block, and the server journals it in its world
/// database (with the chunk's first checkpoint in one transaction, unless the checkpoint
/// scheduler saved the explored chunk before); read back, the chunk has the block broken at
/// the revision the client was told.
#[test]
fn a_client_edit_is_saved_in_the_world_database() {
    use game_persistence::{ChunkKey, DbSettings, WorldDb};
    use game_server::world::ChunkSaves;
    use game_voxel::{BlockId, BlockPos};

    let dir = TempDir::new("save");
    let path = dir.path().join("world.sqlite");
    // The server as the binaries wire it: the world database with its loads (a database
    // without loads acquires nothing).
    let db = WorldDb::open(&path, DbSettings::default()).unwrap();
    // A handle on the loads, to read back what the server saved.
    let loads = db.loads.clone();
    let (mut net, writer) = Net::with_database(db, NetOptions::default());
    net.own_player();
    let (_, feet) = net.server_players()[0];
    let below = feet.0.block();
    let cell = BlockPos::new(below.x, below.y - 1, below.z);
    send_break(&mut net, 0, cell);
    let chunk = cell.chunk();
    net.step_until(|net| server_block(net, cell) == Some(BlockId::AIR));
    net.step_until(|net| {
        !net.server
            .world()
            .resource::<ChunkSaves>()
            .is_unconfirmed(chunk)
    });
    assert!(net.server.world().resource::<ChunkSaves>().accepts_edits());

    let stored = loads
        .load_blocking(ChunkKey::of(chunk).unwrap())
        .unwrap()
        .unwrap();
    let storage = stored.blob.decode().unwrap();
    // Since step S4b-6a the spawn chunks are explored: the checkpoint scheduler may have
    // given this one its first save before the edit, which is then a journal row; otherwise
    // the edit's tick carried the chunk's first checkpoint, with the edit in it.
    let (block, revision) = match stored.edits.as_slice() {
        [] => (storage.get(cell.split().1), stored.revision),
        [row] => {
            assert_eq!(row.local, cell.split().1);
            (row.block, row.revision)
        }
        rows => panic!("one edit, {} journal rows", rows.len()),
    };
    assert_eq!(block, BlockId::AIR, "the edit is saved");
    assert_eq!(
        Some(revision),
        net.server
            .world()
            .resource::<ChunkMessages>()
            .revision(chunk)
    );
    drop(net);
    writer.shutdown().unwrap();
}

/// Client: sends `EditRequest { seq, Break { block } }`.
fn send_break(net: &mut Net, seq: u32, block: game_voxel::BlockPos) {
    net.client
        .world_mut()
        .get_mut::<MessageSender<ClientIntent>>(net.client_entity)
        .unwrap()
        .send::<IntentChannel>(ClientIntent::EditRequest {
            seq,
            edit: game_protocol::Edit::Break { block },
        });
}

/// Server: the block at `pos`, if its chunk is loaded.
fn server_block(net: &Net, pos: game_voxel::BlockPos) -> Option<game_voxel::BlockId> {
    net.server.world().resource::<VoxelWorld>().block(pos)
}

/// Breaks `block` from the client and waits until the server applied it and the world
/// database confirmed everything of its chunk (its journal row and any checkpoint:
/// `ChunkSaves::is_unconfirmed`).
#[track_caller]
fn break_and_save(net: &mut Net, seq: u32, block: game_voxel::BlockPos) {
    use game_protocol::EditResult;
    use game_server::world::ChunkSaves;
    use game_voxel::BlockId;

    assert!(
        server_block(net, block).is_some_and(|b| b != BlockId::AIR),
        "{block:?} must be a loaded, solid block"
    );
    // The player's edit cooldown (a game rule: `game_sim::EDIT_COOLDOWN_TICKS` between two
    // accepted edits) has passed since any earlier edit of this test. Without it, a test that
    // edits twice in a row raced the rule: when the writer answered fast, fewer ticks passed
    // and the second edit was refused (the flaky timeout of 2026-12-11).
    net.steps(game_sim::EDIT_COOLDOWN_TICKS as usize);
    send_break(net, seq, block);
    // The server's answer first: a refusal fails at once, with its block, never a silent wait.
    let ack = |net: &Net| {
        net.client
            .world()
            .resource::<Received>()
            .messages
            .iter()
            .find_map(|m| match m {
                WorldToClient::EditAck { seq: s, result } if *s == seq => Some(*result),
                _ => None,
            })
    };
    net.step_until(|net| ack(net).is_some());
    assert_eq!(
        ack(net),
        Some(EditResult::Accepted),
        "edit {seq} of {block:?}"
    );
    assert_eq!(server_block(net, block), Some(BlockId::AIR));
    let chunk = block.chunk();
    net.step_until_or(
        |net| {
            !net.server
                .world()
                .resource::<ChunkSaves>()
                .is_unconfirmed(chunk)
        },
        |net| {
            let saves = net.server.world().resource::<ChunkSaves>();
            format!(
                "saves halted {}, accepting edits {}",
                saves.halted(),
                saves.accepts_edits()
            )
        },
    );
    net.steps(2);
    assert!(net.server.world().resource::<ChunkSaves>().accepts_edits());
}

/// Step S4b-5c, failed before (the server regenerated every chunk at each start, so an edit
/// was lost at the restart): edits in the spawn area and in a chunk acquired on demand survive
/// a restart, read back from the world database (never generated over), and a reloaded chunk
/// edited again survives the next restart (its revision was restored, so its journal replays).
#[test]
fn edits_survive_restarts_in_the_spawn_area_and_beyond() {
    use game_persistence::{DbSettings, WorldDb};
    use game_server::world::ChunkGeneration;
    use game_voxel::{BlockId, BlockPos};

    let dir = TempDir::new("restart");
    let path = dir.path().join("world.sqlite");
    let open = || {
        Net::with_database(
            WorldDb::open(&path, DbSettings::default()).unwrap(),
            NetOptions::default(),
        )
    };

    // Session 1: one edit in the spawn area, one in a chunk out of it (acquired on demand).
    let (mut net, writer) = open();
    net.own_player();
    let (_, feet) = net.server_players()[0];
    let below = feet.0.block();
    let near = BlockPos::new(below.x, below.y - 1, below.z);
    break_and_save(&mut net, 0, near);
    let far_chunk = {
        let spawn = net.spawn_chunk();
        spawn.offset(4, -1, 0)
    };
    let far = far_chunk.block(LocalPos::new(16, 14, 16).unwrap());
    net.hold_in(far_chunk);
    net.step_until(|net| server_block(net, far).is_some());
    break_and_save(&mut net, 1, far);
    drop(net);
    writer.shutdown().unwrap();

    // Session 2: both read back, not generated; then the far chunk is edited again.
    let (mut net, writer) = open();
    assert_eq!(
        server_block(&net, near),
        Some(BlockId::AIR),
        "spawn area edit lost"
    );
    net.own_player();
    net.hold_in(far_chunk);
    net.step_until(|net| server_block(net, far).is_some());
    assert_eq!(
        server_block(&net, far),
        Some(BlockId::AIR),
        "on-demand chunk edit lost"
    );
    assert!(net.server.world().resource::<ChunkGeneration>().loaded > 0);
    let again = far_chunk.block(LocalPos::new(16, 13, 16).unwrap());
    send_break(&mut net, 0, again);
    net.step_until(|net| server_block(net, again) == Some(BlockId::AIR));
    // A checkpoint would have reset its journal to 0 rows.
    assert!(
        net.server
            .world()
            .resource::<game_server::world::ChunkSaves>()
            .journal_rows(far_chunk)
            > 0,
        "a chunk read back from disk needs no new checkpoint for its next edit"
    );
    drop(net);
    writer.shutdown().unwrap();

    // Session 3: the second edit of the reloaded chunk replays on its restored revision.
    let (mut net, writer) = open();
    net.own_player();
    net.hold_in(far_chunk);
    net.step_until(|net| server_block(net, again).is_some());
    assert_eq!(server_block(&net, far), Some(BlockId::AIR));
    assert_eq!(server_block(&net, again), Some(BlockId::AIR));
    assert_eq!(
        net.server.world().resource::<ChunkGeneration>().quarantined,
        0,
        "the journal replays on the restored revision"
    );
    drop(net);
    writer.shutdown().unwrap();
}

/// ADR 0042 step L5, end to end on a real file: a player's edit that takes the only blocker
/// out of a chunk's column writes that chunk's stored sky row in the tick's batch (its
/// columns now and as generated), read back by the column's sky load (review of L5c: no test
/// covered the server's rows).
#[test]
fn an_edit_opening_a_column_stores_its_chunks_sky_row() {
    use game_persistence::{ChunkKey, DbSettings, WorldDb};
    use game_voxel::{BlockId, BlockPos, is_sky_blocker};

    let dir = TempDir::new("sky_row");
    let path = dir.path().join("world.sqlite");
    let (mut net, writer) = Net::with_database(
        WorldDb::open(&path, DbSettings::default()).unwrap(),
        NetOptions::default(),
    );
    net.own_player();
    // A column whose only blocker in its chunk has air above it: a surface block at a
    // chunk's bottom layer, around the spawn chunk.
    let spawn = net.spawn_chunk();
    let (chunk, block) = {
        let world = net.server.world();
        let voxels = world.resource::<VoxelWorld>();
        let registry = &world.resource::<Blocks>().0;
        let blocks = |chunk: ChunkPos, x: u16, z: u16| {
            (0..32_u16)
                .filter(|&y| {
                    let id = voxels
                        .block(chunk.block(LocalPos::new(x, y, z).unwrap()))
                        .unwrap_or(BlockId::AIR);
                    is_sky_blocker(registry, id)
                })
                .collect::<Vec<u16>>()
        };
        let mut found = None;
        'search: for dy in -2..=1 {
            for dx in -1..=1 {
                for dz in -1..=1 {
                    let chunk = spawn.offset(dx, dy, dz);
                    if voxels.chunk(chunk).is_none() {
                        continue;
                    }
                    for x in 2..30_u16 {
                        for z in 2..30_u16 {
                            if let [y] = blocks(chunk, x, z)[..] {
                                let block = chunk.block(LocalPos::new(x, y, z).unwrap());
                                let above = BlockPos::new(block.x, block.y + 1, block.z);
                                if voxels.block(above) == Some(BlockId::AIR) {
                                    found = Some((chunk, block));
                                    break 'search;
                                }
                            }
                        }
                    }
                }
            }
        }
        found.expect("a column with one blocker in its chunk near the spawn")
    };
    // Standing on it, the eyes well within reach.
    let u = game_voxel::SUB_BLOCK_UNITS;
    net.teleport(SubBlockPos::new(
        block.x * u + u / 2,
        (block.y + 1) * u,
        block.z * u + u / 2,
    ));
    net.step();
    break_and_save(&mut net, 0, block);
    let loads = net
        .server
        .world()
        .resource::<game_server::world::WorldLoads>()
        .0
        .clone();
    let rows = loads
        .load_sky_blocking(ChunkKey::of(chunk).unwrap())
        .unwrap();
    let (key, row) = rows.first().copied().expect("the chunk's sky row");
    assert_eq!(key, ChunkKey::of(chunk).unwrap());
    let (_, local) = block.split();
    assert!(!row.columns.contains(local.x(), local.z()), "opened now");
    assert!(
        row.generated.contains(local.x(), local.z()),
        "blocked as generated"
    );
    drop(net);
    writer.shutdown().unwrap();
}

/// The world messages the client received from index `from` on.
fn received_since(net: &Net, from: usize) -> Vec<WorldToClient> {
    net.client.world().resource::<Received>().messages[from..].to_vec()
}

/// Steps S4b-6b and S4b-6c, end to end: a client edits a chunk out of the spawn area, walks
/// away past its retained cylinder, the server unloads the chunk (its edit saved and
/// confirmed), the client comes back and receives it again from the world database, with
/// the edit and at the same revision; a later edit there goes
/// out as a `BlockChanged` at the next revision.
#[test]
fn an_edited_chunk_left_behind_unloads_and_comes_back_edited() {
    use game_persistence::{DbSettings, WorldDb};
    use game_server::world::ChunkMessages;
    use game_voxel::{BlockId, ChunkRevision};

    let dir = TempDir::new("unload");
    let interest = Interest::new(2, 1).unwrap();
    let (mut net, writer) = Net::with_database(
        WorldDb::open(&dir.path().join("world.sqlite"), DbSettings::default()).unwrap(),
        NetOptions {
            limits: StreamingLimits {
                interest,
                ..StreamingLimits::default()
            },
            world: WorldLimits {
                unload_delay_ticks: 15,
                ..WorldLimits::default()
            },
            ..NetOptions::default()
        },
    );
    net.own_player();
    let spawn = net.spawn_chunk();
    let far_chunk = spawn.offset(4, -1, 0);
    let far = far_chunk.block(LocalPos::new(16, 14, 16).unwrap());
    net.hold_in(far_chunk);
    net.step_until(|net| server_block(net, far).is_some());
    break_and_save(&mut net, 0, far);
    let revision = net
        .server
        .world()
        .resource::<ChunkMessages>()
        .revision(far_chunk)
        .unwrap();

    // Away, past the retained cylinder: the client is told to unload it, the server drops it.
    let away = ChunkPos::new(far_chunk.x - 12, spawn.y, spawn.z);
    net.hold_in(away);
    net.step_until(|net| !net.server_has(far_chunk) && !net.received().0.contains(&far_chunk));

    // Back: read from the database, the edit included, at the same revision.
    let mark = net.client.world().resource::<Received>().messages.len();
    net.hold_in(far_chunk);
    net.step_until(|net| net.received().0.contains(&far_chunk));
    // Generated again, it would be solid at revision 0: read back from the world database.
    assert_eq!(
        server_block(&net, far),
        Some(BlockId::AIR),
        "the edit is back"
    );
    let sent = received_since(&net, mark)
        .into_iter()
        .find_map(|message| match message {
            WorldToClient::ChunkData { pos, revision, .. } if pos == far_chunk => Some(revision),
            _ => None,
        });
    assert_eq!(
        sent,
        Some(revision),
        "sent again at the revision it was unloaded at"
    );

    // A later edit there: the next revision.
    let mark = net.client.world().resource::<Received>().messages.len();
    let again = far_chunk.block(LocalPos::new(16, 13, 16).unwrap());
    send_break(&mut net, 1, again);
    let next = ChunkRevision(revision.0.wrapping_add(1));
    net.step_until(|net| {
        received_since(net, mark).iter().any(|message| {
            matches!(
                message,
                WorldToClient::BlockChanged { pos, revision, .. } if *pos == again && *revision == next
            )
        })
    });
    drop(net);
    writer.shutdown().unwrap();
}

/// Step S4c-5b: the server's `SessionPlayer` (id and session) and feet, `None` before the
/// player is spawned.
fn session_player(net: &mut Net) -> Option<(SessionPlayer, SimPos)> {
    let world = net.server.world_mut();
    let players: Vec<_> = world
        .query::<(&SessionPlayer, &SimPos)>()
        .iter(world)
        .map(|(session, pos)| (*session, *pos))
        .collect();
    assert!(players.len() <= 1, "one player at most: {players:?}");
    players.first().copied()
}

/// The server's join bookkeeping.
fn sessions(net: &Net) -> &Sessions {
    net.server.world().resource::<Sessions>()
}

fn stored_player(raw: u32, session: u32, feet: SubBlockPos) -> game_persistence::StoredPlayer {
    game_persistence::StoredPlayer {
        player: game_protocol::PlayerId::new(raw).unwrap(),
        session: game_persistence::PlayerSession::new(session).unwrap(),
        snapshot: game_persistence::PlayerSnapshot {
            pos: feet,
            yaw: 0,
            flying: false,
            noclip: false,
        },
        grants: game_persistence::StoredGrants::default(),
    }
}

/// Step S4c-5b: a join waits for its player's load while the ticks go on, then spawns the
/// saved player where it was, in its next session; the load asked for the link's identity.
#[test]
fn a_join_waits_for_its_load_then_spawns_the_saved_player_where_it_was() {
    let (mut net, manual) = Net::with_manual_player_loads(NetOptions::default());
    let start = *net.server.world().resource::<game_sim::Tick>();
    net.steps(30);
    assert!(
        net.server.world().resource::<game_sim::Tick>().0 > start.0 + 20,
        "the ticks go on"
    );
    assert!(
        session_player(&mut net).is_none(),
        "no player before the answer"
    );
    let load = manual.next().expect("the join asked for its player");
    assert_eq!(load.identity(), &IdentityKey::dev_client(1));
    assert!(manual.next().is_none(), "one load at a time");

    let spawn = net.server.world().resource::<SpawnPoint>().0;
    let saved = SubBlockPos::new(spawn.x + 3 * game_voxel::SUB_BLOCK_UNITS, spawn.y, spawn.z);
    load.answer(Ok(game_persistence::PlayerLookup::Found(stored_player(
        7, 3, saved,
    ))));
    net.step_until(|net| session_player(net).is_some());
    let (session, feet) = session_player(&mut net).unwrap();
    assert_eq!(session.player, game_protocol::PlayerId::new(7).unwrap());
    assert_eq!(session.session.get(), 4, "the next session");
    assert_eq!(feet.0.x, saved.x, "spawned where it was saved");
    assert_eq!(sessions(&net).online(), 1);
    net.own_player();
}

/// Step S4c-5b: a first login (`Absent`) gets a new id and spawns at the spawn point in its
/// first session; a transient error is retried with a new load first.
#[test]
fn a_first_login_gets_a_new_player_and_a_transient_error_is_retried() {
    let (mut net, manual) = Net::with_manual_player_loads(NetOptions::default());
    net.step_until(|_| true);
    let load = loop {
        if let Some(load) = manual.next() {
            break load;
        }
        net.steps(1);
    };
    load.answer(Err(game_persistence::DbError::Busy { pending: 1 }));
    let retried = loop {
        if let Some(load) = manual.next() {
            break load;
        }
        assert!(session_player(&mut net).is_none());
        net.steps(1);
    };
    retried.answer(Ok(game_persistence::PlayerLookup::Absent));
    net.step_until(|net| session_player(net).is_some());
    let (session, _) = session_player(&mut net).unwrap();
    assert_eq!(session.player, game_protocol::PlayerId::FIRST);
    assert_eq!(session.session, game_persistence::PlayerSession::FIRST);
    assert_eq!(
        sessions(&net).player_of(&IdentityKey::dev_client(1)),
        Some(game_protocol::PlayerId::FIRST)
    );
}

/// Step S4c-5b: a player whose rows cannot be read is refused, never replaced by a new
/// player at the spawn point (its next save would overwrite the real row).
#[test]
fn a_corrupt_player_is_refused_never_created_afresh() {
    let (mut net, manual) = Net::with_manual_player_loads(NetOptions::default());
    let load = loop {
        if let Some(load) = manual.next() {
            break load;
        }
        net.steps(1);
    };
    load.answer(Err(game_persistence::DbError::Corrupt {
        table: "player_state",
        detail: "a test".to_owned(),
    }));
    net.step_until(|net| sessions(net).refused() == 1);
    assert_eq!(
        sessions(&net).refused_for(game_server::JoinRefusal::Corrupt),
        1
    );
    net.steps(30);
    assert!(session_player(&mut net).is_none());
    assert!(manual.next().is_none(), "never loaded again");
    assert_eq!(sessions(&net).player_of(&IdentityKey::dev_client(1)), None);
}

/// Step S4c-5b: past `player_load_timeout_ms` the login is refused; an answer coming later
/// spawns nothing.
#[test]
fn a_join_past_its_timeout_is_refused_and_a_late_answer_spawns_nothing() {
    let (mut net, manual) = Net::with_manual_player_loads(NetOptions {
        join: game_server::JoinLimits {
            load_timeout_ticks: 10,
            ..game_server::JoinLimits::default()
        },
        ..NetOptions::default()
    });
    let load = loop {
        if let Some(load) = manual.next() {
            break load;
        }
        net.steps(1);
    };
    net.step_until(|net| sessions(net).refused() == 1);
    assert_eq!(
        sessions(&net).refused_for(game_server::JoinRefusal::Timeout),
        1
    );
    assert!(load.given_up(), "the refused join dropped its load");
    load.answer(Ok(game_persistence::PlayerLookup::Absent));
    net.steps(30);
    assert!(session_player(&mut net).is_none());
}

/// Step S4c-5b: a link that leaves during its join gives its load up (a reader would skip
/// it) and frees its identity; nothing is spawned.
#[test]
fn a_link_that_leaves_during_its_join_gives_its_load_up() {
    let (mut net, manual) = Net::with_manual_player_loads(NetOptions::default());
    let load = loop {
        if let Some(load) = manual.next() {
            break load;
        }
        net.steps(1);
    };
    let entity = net.client_entity;
    net.client.world_mut().trigger(Disconnect { entity });
    net.step_until(|net| net.server.world().get_entity(net.link).is_err());
    assert!(load.given_up());
    load.answer(Ok(game_persistence::PlayerLookup::Absent));
    net.steps(10);
    assert!(session_player(&mut net).is_none());
    assert_eq!(sessions(&net).online(), 0);
}

/// Step S4c-5b, end to end on a real world database: a player saved before (here written by
/// hand at session 1) rejoins in session 2 with the same id where it was, and once the
/// writer confirms the join, a load reads session 2.
#[test]
fn a_saved_player_rejoins_from_the_world_database() {
    use game_persistence::{
        DbSettings, NewPlayer, PlayerLookup, PlayerSnapshot, Request, TickBatch, WorldDb,
    };

    let temp = TempDir::new("rejoin");
    let mut db = WorldDb::open(&temp.path().join("world.sqlite"), DbSettings::default()).unwrap();
    let player = db.info.next_player.unwrap();
    let feet = SubBlockPos::new(5 * game_voxel::SUB_BLOCK_UNITS, 40 << 12, 0);
    db.client
        .call_blocking(Request::CommitTick(TickBatch {
            new_players: vec![NewPlayer {
                player,
                identity: IdentityKey::dev_client(1),
                snapshot: PlayerSnapshot {
                    pos: feet,
                    yaw: 0,
                    flying: false,
                    noclip: false,
                },
            }],
            ..Default::default()
        }))
        .unwrap();
    // The allocator's floor was read before the hand-written player: no new player is
    // created here (the load finds it), so no id is allocated.
    let loads = db.player_loads.clone();
    let (mut net, writer) = Net::with_database(db, NetOptions::default());
    net.step_until(|net| session_player(net).is_some());
    let (session, pos) = session_player(&mut net).unwrap();
    assert_eq!(session.player, player);
    assert_eq!(session.session.get(), 2);
    assert_eq!(pos.0.x, feet.x);
    net.step_until(|net| {
        !net.server
            .world()
            .resource::<game_server::world::ChunkSaves>()
            .is_player_unconfirmed(player)
    });
    let found = loads.load_blocking(IdentityKey::dev_client(1));
    assert!(
        matches!(&found, Ok(PlayerLookup::Found(stored)) if stored.session.get() == 2),
        "{found:?}"
    );
    drop(net);
    writer.shutdown().unwrap();
}

/// Review of S4c-5c (failed before: the integrated server's `the_integrated_server_grants_the_
/// requested_view_distance` timed out): the client asks for its view distance once, when
/// connected, usually while its join still loads; the request is kept and answered once the
/// player spawns.
#[test]
fn a_view_distance_asked_during_the_join_is_answered_at_spawn() {
    let (mut net, manual) = Net::with_manual_player_loads(NetOptions::default());
    let load = loop {
        if let Some(load) = manual.next() {
            break load;
        }
        net.steps(1);
    };
    net.view(&[6]);
    net.steps(10);
    assert!(net.view_answers().is_empty(), "no player yet");
    load.answer(Ok(game_persistence::PlayerLookup::Absent));
    net.step_until(|net| !net.view_answers().is_empty());
    assert_eq!(net.view_answers(), [6]);
}

/// Answers the join's player load of `net` with player 7, saved at `feet` in session 1.
fn rejoin_saved_at(net: &mut Net, manual: &game_persistence::ManualPlayerLoads, feet: SubBlockPos) {
    let load = loop {
        if let Some(load) = manual.next() {
            break load;
        }
        net.steps(1);
    };
    load.answer(Ok(game_persistence::PlayerLookup::Found(stored_player(
        7, 1, feet,
    ))));
    net.step_until(|net| session_player(net).is_some());
}

/// Whether the server's player still waits for its placement.
fn placing(net: &mut Net) -> bool {
    let world = net.server.world_mut();
    world
        .query_filtered::<(), With<game_server::Placing>>()
        .iter(world)
        .next()
        .is_some()
}

/// Step S4c-6: a player saved where blocks stand now (here three blocks under the spawn
/// point's surface, in the loaded spawn area) is lifted out, onto the surface, before any
/// simulation step: never stuck inside the ground.
#[test]
fn a_returning_player_inside_blocks_is_lifted_out() {
    let (mut net, manual) = Net::with_manual_player_loads(NetOptions::default());
    let spawn = net.server.world().resource::<SpawnPoint>().0;
    let buried = SubBlockPos::new(spawn.x, spawn.y - 3 * game_voxel::SUB_BLOCK_UNITS, spawn.z);
    rejoin_saved_at(&mut net, &manual, buried);
    let (_, feet) = session_player(&mut net).unwrap();
    assert!(!placing(&mut net), "placed in the tick it spawned");
    assert_eq!(feet.0, spawn, "lifted onto the surface");
}

/// Step S4c-6: a position saved outside the world (the bounds changed, or a bad row) goes
/// to the spawn point, never placed.
#[test]
fn a_returning_player_saved_outside_the_world_goes_to_the_spawn_point() {
    let (mut net, manual) = Net::with_manual_player_loads(NetOptions::default());
    let spawn = net.server.world().resource::<SpawnPoint>().0;
    let outside = SubBlockPos::new(spawn.x, game_voxel::WORLD_MAX_Y << 12, spawn.z);
    rejoin_saved_at(&mut net, &manual, outside);
    let (_, feet) = session_player(&mut net).unwrap();
    assert_eq!(feet.0, spawn);
    assert!(!placing(&mut net));
}

/// Step S4c-6: a player saved far from anything loaded stays exactly where it was saved
/// (the simulation freezes it next to unloaded chunks) until its chunks arrive and it is
/// placed: it never falls through terrain that is not there yet.
#[test]
fn a_returning_player_waits_unmoved_until_its_chunks_are_loaded() {
    let (mut net, manual) = Net::with_manual_player_loads(NetOptions::default());
    let spawn = net.server.world().resource::<SpawnPoint>().0;
    let far = SubBlockPos::new(
        spawn.x + 12 * 32 * game_voxel::SUB_BLOCK_UNITS,
        spawn.y + 40 * game_voxel::SUB_BLOCK_UNITS,
        spawn.z,
    );
    rejoin_saved_at(&mut net, &manual, far);
    assert!(placing(&mut net), "its chunks are not loaded yet");
    net.step_until(|net| {
        let unmoved = session_player(net).is_some_and(|(_, feet)| feet.0 == far);
        assert!(!placing(net) || unmoved, "moved before it was placed");
        !placing(net)
    });
}

/// Step S4c-6, review: a player buried deeper than it may be lifted (here `player_max_rise_
/// blocks` 0) goes to the spawn point, unmoving there: never left inside blocks.
#[test]
fn a_returning_player_stuck_in_blocks_goes_to_the_spawn_point() {
    let (mut net, manual) = Net::with_manual_player_loads(NetOptions {
        join: game_server::JoinLimits {
            max_rise_blocks: 0,
            ..game_server::JoinLimits::default()
        },
        ..NetOptions::default()
    });
    let spawn = net.server.world().resource::<SpawnPoint>().0;
    let buried = SubBlockPos::new(spawn.x, spawn.y - 3 * game_voxel::SUB_BLOCK_UNITS, spawn.z);
    rejoin_saved_at(&mut net, &manual, buried);
    let (_, feet) = session_player(&mut net).unwrap();
    assert!(!placing(&mut net));
    assert_eq!(feet.0, spawn);
}

/// Step S4c-7, end to end on a real world database: a player that moved and left is saved
/// where it left, and once the writer confirms the leave save, a load reads that position
/// (the `Remove` observer reads the player's components during lightyear's despawn).
#[test]
fn a_player_that_left_is_saved_where_it_left() {
    use game_persistence::{DbSettings, PlayerLookup, WorldDb};
    use game_server::world::ChunkSaves;

    let temp = TempDir::new("leave-save");
    let db = WorldDb::open(&temp.path().join("world.sqlite"), DbSettings::default()).unwrap();
    let loads = db.player_loads.clone();
    // No interval save during the test: only the leave save can write the position.
    let options = NetOptions {
        join: game_server::JoinLimits {
            save_interval_ticks: 18_000,
            ..game_server::JoinLimits::default()
        },
        ..NetOptions::default()
    };
    let (mut net, writer) = Net::with_database(db, options);
    net.step_until(|net| session_player(net).is_some());
    let (session, _) = session_player(&mut net).unwrap();
    let unconfirmed = |net: &Net| {
        net.server
            .world()
            .resource::<ChunkSaves>()
            .is_player_unconfirmed(session.player)
    };
    net.step_until(|net| !unconfirmed(net));

    let left_at = move_and_settle(&mut net, 2);
    leave(&mut net);
    net.step_until(|net| !unconfirmed(net));
    let found = loads.load_blocking(IdentityKey::dev_client(1));
    assert!(
        matches!(&found, Ok(PlayerLookup::Found(stored)) if stored.snapshot.pos == left_at),
        "{found:?}, left at {left_at:?}"
    );
    drop(net);
    writer.shutdown().unwrap();
}

/// Step S4c-8, review: a player saved flying keeps flying on the server at every tick from its
/// spawn, through its client's first input message (which reset the input to the default
/// before `game_net::held_input` prefilled lightyear's buffer: the player fell for the ticks
/// the client runs ahead), its client holding the fly bit as its seeded toggle does.
#[test]
fn a_player_restored_flying_never_stops_flying_on_the_server() {
    let (mut net, manual) = Net::with_manual_player_loads(NetOptions {
        flight: DefaultRoleFlight {
            fly: true,
            max_fly_speed: 0,
        },
        allow_cheats: true,
        ..NetOptions::default()
    });
    hold_buttons(&mut net, MoveInput::FLY);
    let spawn = net.server.world().resource::<SpawnPoint>().0;
    let aloft = SubBlockPos::new(spawn.x, spawn.y + 8 * game_voxel::SUB_BLOCK_UNITS, spawn.z);
    let load = loop {
        if let Some(load) = manual.next() {
            break load;
        }
        net.steps(1);
    };
    let mut saved = stored_player(7, 1, aloft);
    saved.snapshot.flying = true;
    load.answer(Ok(game_persistence::PlayerLookup::Found(saved)));
    net.step_until(|net| session_player(net).is_some());
    for step in 0..60 {
        let (pos, state, _) = server_player(&mut net);
        assert!(state.flying(), "step {step}: not flying on the server");
        assert!(
            pos.0.y >= aloft.y - game_voxel::SUB_BLOCK_UNITS / 64,
            "step {step}: fell to {pos:?}"
        );
        net.steps(1);
    }
}

/// Server: drops the client's player `blocks` east of the spawn point and steps until it
/// rests on the ground; returns its feet there (never the spawn point).
fn move_and_settle(net: &mut Net, blocks: i32) -> SubBlockPos {
    let spawn = net.server.world().resource::<SpawnPoint>().0;
    net.teleport(SubBlockPos::new(
        spawn.x + blocks * game_voxel::SUB_BLOCK_UNITS,
        spawn.y + game_voxel::SUB_BLOCK_UNITS,
        spawn.z,
    ));
    let mut rest = None;
    net.step_until(|net| {
        let (_, state, _) = server_player(net);
        let (_, feet) = session_player(net).unwrap();
        let settled = state.on_ground && rest == Some(feet.0);
        rest = Some(feet.0);
        settled
    });
    let rest = rest.unwrap();
    assert_ne!(rest, spawn);
    rest
}

/// The client disconnects; steps until the server despawned its player (its leave save is
/// recorded then).
fn leave(net: &mut Net) {
    let entity = net.client_entity;
    net.client.world_mut().trigger(Disconnect { entity });
    net.step_until(|net| session_player(net).is_none());
}

/// Step S4c-9: three runs of the server on one world database. The first identity moves and
/// leaves; a second identity gets a player of its own (a second row); the first comes back,
/// after a restart, exactly where it left, in its next session.
#[test]
fn players_come_back_where_they_left_across_restarts() {
    use game_persistence::{DbSettings, PlayerLookup, WorldDb};
    use game_server::world::ChunkSaves;

    let temp = TempDir::new("player-restarts");
    let path = temp.path().join("world.sqlite");
    // Runs a server on the file with the client `client_id`, does `play` once its player is
    // confirmed, lets it leave, waits for its saves and closes the database.
    let run = |client_id: u64, play: &mut dyn FnMut(&mut Net, SessionPlayer, SimPos)| {
        let db = WorldDb::open(&path, DbSettings::default()).unwrap();
        let options = NetOptions {
            client_id,
            ..NetOptions::default()
        };
        let (mut net, writer) = Net::with_database(db, options);
        net.step_until(|net| session_player(net).is_some());
        let (session, feet) = session_player(&mut net).unwrap();
        let unconfirmed = |net: &Net| {
            net.server
                .world()
                .resource::<ChunkSaves>()
                .is_player_unconfirmed(session.player)
        };
        net.step_until(|net| !unconfirmed(net));
        play(&mut net, session, feet);
        leave(&mut net);
        net.step_until(|net| !unconfirmed(net));
        drop(net);
        writer.shutdown().unwrap();
    };

    let mut first = None;
    let mut left_at = None;
    run(1, &mut |net, session, _| {
        assert_eq!(session.session.get(), 1, "a new player");
        first = Some(session.player);
        left_at = Some(move_and_settle(net, 3));
    });
    let (first, left_at) = (first.unwrap(), left_at.unwrap());

    let mut second = None;
    run(2, &mut |_, session, _| {
        assert_eq!(session.session.get(), 1, "a new player");
        second = Some(session.player);
    });
    assert_ne!(second, Some(first), "two identities, two players");

    run(1, &mut |_, session, feet| {
        assert_eq!(session.player, first);
        assert_eq!(session.session.get(), 2, "the next session");
        assert_eq!(feet.0, left_at, "where it left");
    });

    let db = WorldDb::open(&path, DbSettings::default()).unwrap();
    for (client, player) in [(1, Some(first)), (2, second)] {
        let found = db
            .player_loads
            .load_blocking(IdentityKey::dev_client(client));
        assert!(
            matches!(&found, Ok(PlayerLookup::Found(stored)) if Some(stored.player) == player),
            "{found:?}"
        );
    }
    db.writer.shutdown().unwrap();
}

/// Step N8-3: the server's phase of the test link.
fn link_phase(net: &Net) -> Option<LinkPhase> {
    net.server.world().get::<LinkPhase>(net.link).cloned()
}

/// Step N8-3: a connected client gets the content announced and nothing else: no player is
/// created, nothing is replicated and no chunk is sent until it answers `Ready` with the
/// announced hash; then its player spawns and the chunks come. A view distance asked before
/// `Ready` is kept for the spawn.
#[test]
fn nothing_is_replicated_nor_streamed_before_ready() {
    let mut net = Net::with(NetOptions {
        handshake: Handshake::Silent,
        ..NetOptions::default()
    });
    net.view(&[5]);
    net.steps(60);
    let announced = net.server.world().resource::<ContentSnapshot>().hash();
    assert_eq!(
        net.client.world().resource::<PreGame>().received,
        [PreGameToClient::Announce {
            content_hash: announced
        }]
    );
    assert!(matches!(
        link_phase(&net),
        Some(LinkPhase::AwaitingContent {
            announced: true,
            snapshot_sent: false,
            ..
        })
    ));
    assert!(
        session_player(&mut net).is_none(),
        "no player before `Ready`"
    );
    assert!(net.server_players().is_empty());
    assert_eq!(net.received().1, 0, "no chunk before `Ready`");
    assert!(net.view_answers().is_empty());

    let client = net.client_entity;
    net.client
        .world_mut()
        .get_mut::<MessageSender<PreGameToServer>>(client)
        .unwrap()
        .send::<PreGameChannel>(PreGameToServer::Ready {
            content_hash: announced,
        });
    net.step_until(|net| session_player(net).is_some());
    assert_eq!(link_phase(&net), Some(LinkPhase::Ready));
    net.step_until(|net| net.received().1 > 0);
    net.step_until(|net| !net.view_answers().is_empty());
    assert_eq!(
        net.view_answers(),
        [5],
        "the view asked before `Ready` is granted"
    );
}

/// Step N8-3: a client whose `Ready` names another content is refused (it disconnects
/// itself, #1812) and never gets a player.
#[test]
fn a_ready_with_another_content_is_refused() {
    let mut net = Net::with(NetOptions {
        handshake: Handshake::OtherContent,
        ..NetOptions::default()
    });
    net.step_until(|net| {
        net.client
            .world()
            .resource::<PreGame>()
            .received
            .contains(&PreGameToClient::Refused(RefusalReason::HashMismatch))
    });
    assert_eq!(
        link_phase(&net),
        Some(LinkPhase::Refused(RefusalReason::HashMismatch))
    );
    net.steps(30);
    assert!(session_player(&mut net).is_none());
    assert_eq!(net.received().1, 0);
}

/// Step N8-3: the snapshot is sent once, on request, and is the server's registry: it
/// verifies against the announced hash. A second request is ignored and counted.
#[test]
fn the_snapshot_is_sent_once_on_request_and_verifies() {
    let mut net = Net::with(NetOptions {
        handshake: Handshake::Silent,
        ..NetOptions::default()
    });
    let client = net.client_entity;
    for _ in 0..2 {
        net.client
            .world_mut()
            .get_mut::<MessageSender<PreGameToServer>>(client)
            .unwrap()
            .send::<PreGameChannel>(PreGameToServer::RequestSnapshot);
    }
    let snapshots = |net: &Net| {
        net.client
            .world()
            .resource::<PreGame>()
            .received
            .iter()
            .filter_map(|message| match message {
                PreGameToClient::Snapshot(snapshot) => Some(snapshot.clone()),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    net.step_until(|net| !snapshots(net).is_empty());
    net.steps(30);
    let received = snapshots(&net);
    assert_eq!(received.len(), 1, "one snapshot per session");
    assert_eq!(
        net.server.world().get::<PreGameViolations>(net.link),
        Some(&PreGameViolations(1))
    );
    let announced = net.server.world().resource::<ContentSnapshot>().hash();
    let snapshot = received.first().unwrap();
    let verified = game_content::verify_snapshot(
        game_content::ContentHash(announced.0),
        snapshot.decompressed_len,
        snapshot.payload.as_bytes(),
    )
    .unwrap();
    // The snapshot carries no types until step B1-5.
    assert_eq!(verified.registry(), &registry().without_aliases());
}

/// Client: the replicated entities it holds (anything with a `SimPos`: players).
fn client_bodies(net: &mut Net) -> usize {
    net.client
        .world_mut()
        .query::<&SimPos>()
        .iter(net.client.world())
        .count()
}

/// Step N8-3, review: a link replicates nothing before `Ready`, not even the other players
/// (an entity replicated to every client stands in for one here). Failed while every link got
/// its `ReplicationSender` when created.
#[test]
fn no_entity_is_replicated_to_a_link_before_ready() {
    let mut net = Net::with(NetOptions {
        handshake: Handshake::Silent,
        ..NetOptions::default()
    });
    let spawn = net.server.world().resource::<SpawnPoint>().0;
    net.server
        .world_mut()
        .spawn((SimPos(spawn), Replicate::to_clients(NetworkTarget::All)));
    net.steps(60);
    assert_eq!(client_bodies(&mut net), 0, "replicated before `Ready`");

    let announced = net.server.world().resource::<ContentSnapshot>().hash();
    let client = net.client_entity;
    net.client
        .world_mut()
        .get_mut::<MessageSender<PreGameToServer>>(client)
        .unwrap()
        .send::<PreGameChannel>(PreGameToServer::Ready {
            content_hash: announced,
        });
    // Its own player and the other one.
    net.step_until(|net| client_bodies(net) == 2);
}

/// Client: sends `messages` on the pre-game channel.
fn send_pre_game(net: &mut Net, messages: &[PreGameToServer]) {
    let client = net.client_entity;
    let mut sender = net
        .client
        .world_mut()
        .get_mut::<MessageSender<PreGameToServer>>(client)
        .unwrap();
    for message in messages {
        sender.send::<PreGameChannel>(message.clone());
    }
}

/// Step N8-3, review: messages out of turn are counted and change nothing: a second `Ready`
/// starts no second join, a snapshot request after `Ready` gets no snapshot, and a refused
/// link stays refused whatever it sends next.
#[test]
fn out_of_turn_pre_game_messages_are_counted_and_change_nothing() {
    let mut net = Net::with(NetOptions {
        handshake: Handshake::Silent,
        ..NetOptions::default()
    });
    let hash = net.server.world().resource::<ContentSnapshot>().hash();
    let ready = PreGameToServer::Ready { content_hash: hash };
    send_pre_game(
        &mut net,
        &[ready.clone(), ready, PreGameToServer::RequestSnapshot],
    );
    net.step_until(|net| session_player(net).is_some());
    net.steps(30);
    assert_eq!(
        net.server.world().get::<PreGameViolations>(net.link),
        Some(&PreGameViolations(2))
    );
    assert_eq!(net.server_players().len(), 1, "one join");
    assert_eq!(net.server.world().resource::<Sessions>().refused(), 0);
    let received = &net.client.world().resource::<PreGame>().received;
    assert!(
        !received
            .iter()
            .any(|message| matches!(message, PreGameToClient::Snapshot(_))),
        "no snapshot after `Ready`"
    );

    let mut refused = Net::with(NetOptions {
        handshake: Handshake::OtherContent,
        ..NetOptions::default()
    });
    refused
        .step_until(|net| link_phase(net) == Some(LinkPhase::Refused(RefusalReason::HashMismatch)));
    send_pre_game(
        &mut refused,
        &[
            PreGameToServer::Ready { content_hash: hash },
            PreGameToServer::RequestSnapshot,
        ],
    );
    refused.steps(30);
    assert_eq!(
        link_phase(&refused),
        Some(LinkPhase::Refused(RefusalReason::HashMismatch))
    );
    assert!(session_player(&mut refused).is_none());
}

/// Step N8-4: a client that never answers `Ready` is refused at the pre-game timeout.
#[test]
fn a_client_silent_past_the_pre_game_timeout_is_refused() {
    let mut net = Net::with(NetOptions {
        handshake: Handshake::Silent,
        join: game_server::JoinLimits {
            pre_game_timeout_ticks: 20,
            ..game_server::JoinLimits::default()
        },
        ..NetOptions::default()
    });
    // Not before its timeout: still awaiting two ticks before it.
    let Some(LinkPhase::AwaitingContent { since, .. }) = link_phase(&net) else {
        panic!("refused before its timeout");
    };
    let elapsed = |net: &Net| {
        net.server
            .world()
            .resource::<game_sim::Tick>()
            .0
            .wrapping_sub(since.0)
    };
    net.step_until(|net| elapsed(net) >= 18);
    assert!(elapsed(&net) < 20, "stepped past the timeout");
    assert!(
        matches!(link_phase(&net), Some(LinkPhase::AwaitingContent { .. })),
        "refused before its timeout"
    );
    net.step_until(|net| link_phase(net) == Some(LinkPhase::Refused(RefusalReason::Timeout)));
    net.step_until(|net| {
        net.client
            .world()
            .resource::<PreGame>()
            .received
            .contains(&PreGameToClient::Refused(RefusalReason::Timeout))
    });
    assert!(session_player(&mut net).is_none());
}

/// Step N8-4: a playing client that sends pre-game messages out of turn up to the limit is
/// refused and quarantined: its player despawned (its session ended), its link no longer
/// edits, streams nor replicates.
#[test]
fn a_client_past_the_violation_limit_is_refused_and_quarantined() {
    use game_server::streaming::ChunkStream;

    let mut net = Net::new();
    net.step_until(|net| session_player(net).is_some());
    let limit = game_server::JoinLimits::default().pre_game_violation_limit;
    let tolerated = vec![PreGameToServer::RequestSnapshot; limit as usize - 1];
    send_pre_game(&mut net, &tolerated);
    net.step_until(|net| {
        net.server.world().get::<PreGameViolations>(net.link) == Some(&PreGameViolations(limit - 1))
    });
    net.steps(10);
    assert_eq!(
        link_phase(&net),
        Some(LinkPhase::Ready),
        "refused below the limit"
    );
    assert!(session_player(&mut net).is_some());
    send_pre_game(&mut net, &[PreGameToServer::RequestSnapshot]);
    net.step_until(|net| link_phase(net) == Some(LinkPhase::Refused(RefusalReason::Violation)));
    net.step_until(|net| session_player(net).is_none());
    assert!(net.server_players().is_empty());
    assert_eq!(net.server.world().resource::<Sessions>().online(), 0);
    let link = net.server.world().entity(net.link);
    assert!(!link.contains::<game_server::edit::EditLimiter>());
    assert!(!link.contains::<ChunkStream>());
    assert!(!link.contains::<lightyear::prelude::ReplicationSender>());
    assert_eq!(
        net.server.world().get::<PreGameViolations>(net.link),
        Some(&PreGameViolations(limit))
    );
}

/// Step N8-4, review: without a world database a `Ready` spawns its player in the same frame,
/// through commands; violations that arrive with it refuse the link, and the player spawned
/// that frame is despawned too (it survived while the refusal looked for players itself).
#[test]
fn a_player_spawned_in_the_frame_of_its_refusal_is_despawned() {
    let mut net = Net::with(NetOptions {
        handshake: Handshake::Silent,
        ..NetOptions::default()
    });
    let hash = net.server.world().resource::<ContentSnapshot>().hash();
    let limit = game_server::JoinLimits::default().pre_game_violation_limit as usize;
    let mut burst = vec![PreGameToServer::Ready { content_hash: hash }];
    burst.extend(vec![PreGameToServer::RequestSnapshot; limit + 1]);
    send_pre_game(&mut net, &burst);
    net.step_until(|net| link_phase(net) == Some(LinkPhase::Refused(RefusalReason::Violation)));
    net.steps(10);
    assert!(session_player(&mut net).is_none());
    assert!(net.server_players().is_empty());
    assert_eq!(net.server.world().resource::<Sessions>().online(), 0);
}

/// Step N8-4, review: a link refused while its player loads gets no player when the load
/// answers, and its identity is free again.
#[test]
fn a_link_refused_while_its_player_loads_gets_no_player() {
    let (mut net, manual) = Net::with_manual_player_loads(NetOptions::default());
    let load = loop {
        if let Some(load) = manual.next() {
            break load;
        }
        net.steps(1);
    };
    let limit = game_server::JoinLimits::default().pre_game_violation_limit as usize;
    send_pre_game(&mut net, &vec![PreGameToServer::RequestSnapshot; limit]);
    net.step_until(|net| link_phase(net) == Some(LinkPhase::Refused(RefusalReason::Violation)));
    load.answer(Ok(game_persistence::PlayerLookup::Absent));
    net.steps(30);
    assert!(session_player(&mut net).is_none());
    assert!(net.server_players().is_empty());
    let sessions = net.server.world().resource::<Sessions>();
    assert_eq!(sessions.online(), 0);
    assert_eq!(sessions.joining(), 0, "the identity is free again");
}

/// Step LAN-1 (ADR 0018 amendment of 2026-12-12): a server already started on its in-memory
/// host link (the integrated server) opens to UDP, and a second client joins it over UDP
/// while the host stays connected: netcode serves both transports at once. Read in the
/// lightyear 0.31.0 sources, proved here.
#[test]
fn a_started_server_opens_to_udp_and_serves_both_links() {
    use lightyear::prelude::endpoint::UdpLinkOfIO;
    use lightyear::prelude::server::NetcodeServer;
    use lightyear::prelude::{LocalAddr, UdpIo};

    let mut net = Net::new();
    let server_entity = {
        let world = net.server.world_mut();
        world
            .query_filtered::<Entity, With<NetcodeServer>>()
            .single(world)
            .unwrap()
    };
    let bound = game_server::lan::open_lan(
        net.server.world_mut(),
        server_entity,
        SocketAddr::new(std::net::IpAddr::V4(Ipv4Addr::LOCALHOST), 0),
    )
    .unwrap();
    assert_ne!(bound.port(), 0, "the OS picked a port");

    let mut guest = App::new();
    guest
        .add_plugins((MinimalPlugins, NetClientPlugin))
        .add_plugins(SimPlugin.build().disable::<LocalTickPlugin>())
        .insert_resource(Blocks(registry()));
    guest.finish();
    guest.cleanup();
    let auth = Authentication::Manual {
        server_addr: bound,
        client_id: 2,
        private_key: DEV_PRIVATE_KEY,
        protocol_id: PROTOCOL_ID,
    };
    let guest_entity = guest
        .world_mut()
        .spawn((
            Client,
            ReplicationReceiver,
            NetcodeClient::new(auth, default()).unwrap(),
            UdpIo::default(),
            LocalAddr(SocketAddr::new(
                std::net::IpAddr::V4(Ipv4Addr::LOCALHOST),
                0,
            )),
            PeerAddr(bound),
        ))
        .id();
    guest.world_mut().trigger(Connect {
        entity: guest_entity,
    });
    let deadline = std::time::Instant::now() + DEADLINE;
    while guest.world().get::<Connected>(guest_entity).is_none() {
        assert!(
            std::time::Instant::now() < deadline,
            "the UDP guest never connected"
        );
        net.step();
        guest.insert_resource(TimeUpdateStrategy::ManualInstant(net.now));
        guest.update();
    }
    // Past netcode's 3 s client timeout: both links are still served, the host's in memory
    // and the guest's over UDP (a server that stopped serving one would have dropped it).
    for _ in 0..150 {
        net.step();
        guest.insert_resource(TimeUpdateStrategy::ManualInstant(net.now));
        guest.update();
    }
    let udp_links = {
        let world = net.server.world_mut();
        world
            .query_filtered::<(), (With<LinkOf>, With<Connected>, With<UdpLinkOfIO>)>()
            .iter(world)
            .count()
    };
    assert_eq!(udp_links, 1, "the guest's link, over UDP");
    assert!(
        net.server.world().get::<Connected>(net.link).is_some(),
        "the host's link"
    );
    assert!(
        net.client
            .world()
            .get::<Connected>(net.client_entity)
            .is_some()
    );
    assert!(guest.world().get::<Connected>(guest_entity).is_some());
}

/// `open_lan` on a port another socket holds fails, leaves the server as it was (the host
/// still served), and a later opening on a free port works.
#[test]
fn a_failed_lan_opening_changes_nothing_and_can_be_retried() {
    use lightyear::prelude::server::{NetcodeServer, ServerUdpIo};

    let mut net = Net::new();
    // As `add_server_plugins` does: the bind's error is logged, never a panic.
    net.server.set_error_handler(bevy::ecs::error::warn);
    let server_entity = {
        let world = net.server.world_mut();
        world
            .query_filtered::<Entity, With<NetcodeServer>>()
            .single(world)
            .unwrap()
    };
    let taken = std::net::UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let error = game_server::lan::open_lan(
        net.server.world_mut(),
        server_entity,
        taken.local_addr().unwrap(),
    )
    .unwrap_err();
    assert!(
        matches!(error, game_server::lan::LanError::Bind(_)),
        "{error}"
    );
    assert!(
        net.server
            .world()
            .get::<ServerUdpIo>(server_entity)
            .is_none()
    );
    net.steps(5);
    assert!(net.server.world().get::<Connected>(net.link).is_some());
    game_server::lan::open_lan(
        net.server.world_mut(),
        server_entity,
        SocketAddr::new(std::net::IpAddr::V4(Ipv4Addr::LOCALHOST), 0),
    )
    .unwrap();
}

/// The identity the server recorded on the client's link, once it has one.
fn link_identity(net: &mut Net) -> Option<game_persistence::IdentityKey> {
    net.server
        .world()
        .get::<LinkIdentity>(net.link)
        .map(|id| id.0.clone())
}

/// Step LAN-2: on a server resolving LAN guests (the integrated server), a guest is the device
/// its connect token names; the same token on a dedicated server is still a development client
/// (anyone with the dev key mints those, user data included). Fails if the server ignores the
/// user data, or reads it without `LanIdentities`.
#[test]
fn a_lan_guest_is_the_device_its_token_names_on_the_integrated_server_only() {
    let device = game_protocol::DeviceId([7; 16]);
    let data = game_protocol::device_user_data(device);
    let mut lan = Net::with(NetOptions {
        client_id: 9,
        user_data: Some(data),
        lan_identities: true,
        ..NetOptions::default()
    });
    lan.step_until(|net| link_identity(net).is_some());
    assert_eq!(
        link_identity(&mut lan),
        Some(game_persistence::IdentityKey::lan_device([7; 16]))
    );
    let mut dedicated = Net::with(NetOptions {
        client_id: 9,
        user_data: Some(data),
        ..NetOptions::default()
    });
    dedicated.step_until(|net| link_identity(net).is_some());
    assert_eq!(
        link_identity(&mut dedicated),
        Some(game_persistence::IdentityKey::dev_client(9))
    );
}

/// Step LAN-2: a LAN guest whose token names no device gets no identity and no player, and is
/// told why (`NoIdentity`): it never waits for ever.
#[test]
fn a_lan_guest_whose_token_names_no_device_is_refused() {
    let mut net = Net::with(NetOptions {
        client_id: 9,
        user_data: Some([0; 256]),
        lan_identities: true,
        ..NetOptions::default()
    });
    net.step_until(|net| {
        net.client
            .world()
            .resource::<PreGame>()
            .received
            .contains(&PreGameToClient::Refused(RefusalReason::NoIdentity))
    });
    assert!(link_identity(&mut net).is_none());
    net.steps(10);
    let players = {
        let world = net.server.world_mut();
        world.query::<&SessionPlayer>().iter(world).count()
    };
    assert_eq!(players, 0);
}

/// Step LAN-2b, end to end: a token the host's token service hands out for the right code
/// connects to a netcode server holding the same key, and the guest is the device it asked
/// for. Fails if the service signs with another key or protocol id, names no device, or the
/// server reads another identity.
#[test]
fn a_token_from_the_token_service_joins_as_the_device_it_was_asked_for() {
    use std::io::{Read, Write};

    use game_server::lan::{TokenLimits, TokenListener, TokenService, TokenServiceConfig};

    let code = 123_456;
    let device = game_protocol::DeviceId([42; 16]);
    let listener = TokenListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))).unwrap();
    let service = TokenService::start(
        listener,
        TokenServiceConfig {
            udp_address: SERVER_ADDR,
            key: DEV_PRIVATE_KEY,
            protocol_id: PROTOCOL_ID,
            access_code: code,
            limits: TokenLimits::default(),
        },
    )
    .unwrap();
    let mut stream = std::net::TcpStream::connect(service.address()).unwrap();
    let request =
        game_protocol::encode_request(&game_protocol::TokenRequest::new(code, device)).unwrap();
    let mut frame = u16::try_from(request.len()).unwrap().to_be_bytes().to_vec();
    frame.extend_from_slice(&request);
    stream.write_all(&frame).unwrap();
    let mut reply = Vec::new();
    stream.read_to_end(&mut reply).unwrap();
    let Ok(game_protocol::TokenReply::Token(token)) =
        game_protocol::decode_reply(reply.get(2..).unwrap())
    else {
        panic!("no token");
    };
    let token = lightyear::netcode::ConnectToken::try_from_bytes(token.as_bytes()).unwrap();
    let mut net = Net::with(NetOptions {
        token: Some(token),
        lan_identities: true,
        ..NetOptions::default()
    });
    net.step_until(|net| link_identity(net).is_some());
    assert_eq!(
        link_identity(&mut net),
        Some(game_persistence::IdentityKey::lan_device([42; 16]))
    );
}

/// Step LAN-2c: on the integrated server a LAN guest is its device, whatever netcode client id
/// its token carries (the host's token service draws a new one for every token): the same
/// device gets its player back in its next session, another device gets another player. Fails
/// if the identity followed the client id (`dev_client`).
#[test]
fn a_lan_guest_gets_its_player_back_whatever_its_client_id() {
    use game_persistence::{DbSettings, WorldDb};
    use game_server::world::ChunkSaves;

    let temp = TempDir::new("lan-device-rejoin");
    let path = temp.path().join("world.sqlite");
    // Runs a server on the file with a LAN guest of `device` under `client_id`, until its
    // player is confirmed, lets it leave, waits for its saves and closes the database.
    let run = |client_id: u64, device: [u8; 16]| -> SessionPlayer {
        let db = WorldDb::open(&path, DbSettings::default()).unwrap();
        let options = NetOptions {
            client_id,
            user_data: Some(game_protocol::device_user_data(game_protocol::DeviceId(
                device,
            ))),
            lan_identities: true,
            ..NetOptions::default()
        };
        let (mut net, writer) = Net::with_database(db, options);
        net.step_until(|net| session_player(net).is_some());
        let (session, _) = session_player(&mut net).unwrap();
        let unconfirmed = |net: &Net| {
            net.server
                .world()
                .resource::<ChunkSaves>()
                .is_player_unconfirmed(session.player)
        };
        net.step_until(|net| !unconfirmed(net));
        leave(&mut net);
        net.step_until(|net| !unconfirmed(net));
        drop(net);
        writer.shutdown().unwrap();
        session
    };

    let first = run(9, [1; 16]);
    assert_eq!(first.session.get(), 1, "a new player");
    let again = run(10, [1; 16]);
    assert_eq!(
        again.player, first.player,
        "the same device, another client id"
    );
    assert_eq!(again.session.get(), 2, "its next session");
    let other = run(9, [2; 16]);
    assert_ne!(
        other.player, first.player,
        "another device, the same client id"
    );
}

/// Client: sends the command `line` as request `request_id`.
fn send_command(net: &mut Net, request_id: u32, line: &str) {
    net.client
        .world_mut()
        .get_mut::<MessageSender<ClientIntent>>(net.client_entity)
        .unwrap()
        .send::<IntentChannel>(ClientIntent::Command {
            request_id,
            line: game_protocol::CommandLine::new(line).unwrap(),
        });
}

/// Client: the command replies received so far, in order.
fn command_replies(net: &Net) -> Vec<(u32, game_protocol::CommandOutcome)> {
    net.client
        .world()
        .resource::<Received>()
        .messages
        .iter()
        .filter_map(|message| match message {
            WorldToClient::CommandReply {
                request_id,
                outcome,
            } => Some((*request_id, outcome.clone())),
            _ => None,
        })
        .collect()
}

/// Step D5-4, over the real link: a player's commands are parsed, checked against its rights
/// (a development client has the default role) and answered in order; an unknown one names
/// its span.
#[test]
fn a_players_commands_are_answered_in_order_with_its_rights() {
    use game_protocol::{CommandFailure, CommandOutcome, ReplyText};

    let mut net = Net::new();
    net.step_until(|net| session_player(net).is_some());
    let (session, _) = session_player(&mut net).unwrap();
    send_command(&mut net, 1, "help");
    send_command(&mut net, 2, "whoami");
    send_command(&mut net, 3, "fly up");
    net.step_until(|net| command_replies(net).len() >= 3);
    let player = session.player.get().to_string();
    assert_eq!(
        command_replies(&net),
        [
            (
                1,
                CommandOutcome::Done(ReplyText::new("mossholm.help.list", &["help, whoami"]))
            ),
            (
                2,
                CommandOutcome::Done(ReplyText::new("mossholm.whoami", &["player", &player]))
            ),
            (
                3,
                CommandOutcome::Failed {
                    failure: CommandFailure::UnknownCommand,
                    start: 0,
                    end: 3
                }
            ),
        ]
    );
}

/// Client: every command-name list received so far, each one assembled from its parts.
fn command_name_lists(net: &Net) -> Vec<Vec<String>> {
    let mut lists: Vec<Vec<String>> = Vec::new();
    for message in &net.client.world().resource::<Received>().messages {
        if let WorldToClient::CommandNames { first, names } = message {
            if *first || lists.is_empty() {
                lists.push(Vec::new());
            }
            if let Some(list) = lists.last_mut() {
                list.extend(names.as_slice().iter().map(|name| name.as_str().to_owned()));
            }
        }
    }
    lists
}

/// Step D5-10 (ADR 0031, completion's first phase): the client gets the names its player may
/// run when it spawns, and a new list when its rights change what it may run; rights that
/// change nothing it may run send nothing.
#[test]
fn a_client_learns_the_commands_it_may_run_and_their_changes() {
    use game_server::commands::Rights;

    let mut net = Net::new();
    net.step_until(|net| !command_name_lists(net).is_empty());
    assert_eq!(command_name_lists(&net), [vec!["help", "whoami"]]);
    // The same rights inserted again: the same names, nothing sent.
    let rights = net.server.world().get::<Rights>(net.link).unwrap().clone();
    net.server.world_mut().entity_mut(net.link).insert(rights);
    net.steps(10);
    assert_eq!(command_name_lists(&net).len(), 1);
    // The owner's rights (in a world without cheats: no /noclip): every other command too.
    let owner = net
        .server
        .world()
        .resource::<ServerRights>()
        .rights_of(game_persistence::IdentityProvider::LocalHost);
    net.server.world_mut().entity_mut(net.link).insert(owner);
    net.step_until(|net| command_name_lists(net).len() == 2);
    let names = command_name_lists(&net).pop().unwrap();
    assert_eq!(
        names,
        ["grant", "help", "remember", "revoke", "role", "whoami"],
        "sorted, no cheat command where cheats are forbidden"
    );
}

/// Step D5-4: at most four lines read per frame (the rest dropped unanswered), and past the
/// bucket the rest of a burst is answered `RateLimited`, never run. The link's bucket is set
/// to two tokens refilled every 600 ticks, so no refill happens while the test runs.
#[test]
fn a_burst_of_commands_is_rate_limited() {
    use game_protocol::{CommandFailure, CommandOutcome};
    use game_server::commands::{CommandLimiter, CommandLimits};

    let mut net = Net::new();
    net.step_until(|net| session_player(net).is_some());
    let now = *net.server.world().resource::<game_sim::Tick>();
    let limits = CommandLimits {
        max_bytes: 256,
        burst: 2,
        refill_ticks: 600,
        silence_after: 20,
    };
    net.server
        .world_mut()
        .entity_mut(net.link)
        .insert(CommandLimiter::new(now, &limits));
    // Six in one frame (one packet, delivered whole by the in-memory link): four read (two
    // run, two over the bucket), two dropped unanswered.
    for id in 0..6 {
        send_command(&mut net, id, "whoami");
    }
    net.step_until(|net| command_replies(net).len() >= 4);
    net.steps(5);
    let replies = command_replies(&net);
    assert_eq!(
        replies.iter().map(|(id, _)| *id).collect::<Vec<_>>(),
        [0, 1, 2, 3],
        "four read, two dropped"
    );
    let limited: Vec<u32> = replies
        .iter()
        .filter(|(_, outcome)| {
            matches!(
                outcome,
                CommandOutcome::Failed {
                    failure: CommandFailure::RateLimited,
                    ..
                }
            )
        })
        .map(|(id, _)| *id)
        .collect();
    assert_eq!(limited, [2, 3]);
    let limiter = net.server.world().get::<CommandLimiter>(net.link).unwrap();
    assert_eq!((limiter.limited, limiter.dropped), (2, 2));
}

/// The intent reader queues at most the per-frame cap of a link's edit requests
/// (`MAX_EDIT_REQUESTS_PER_FRAME`); the rest is dropped unanswered and counted on the link's
/// limiter, and every queued request is answered by the edit systems.
#[test]
fn edit_requests_past_the_frame_cap_are_dropped_and_the_others_answered() {
    use game_server::edit::{EditLimiter, MAX_EDIT_REQUESTS_PER_FRAME};

    let mut net = Net::new();
    net.step_until(|net| session_player(net).is_some());
    let cap = u32::try_from(MAX_EDIT_REQUESTS_PER_FRAME).unwrap();
    let sent = cap + 4;
    // In one frame (one packet, delivered whole by the in-memory link), far out of reach:
    // each read one is refused, and answered.
    for seq in 0..sent {
        send_break(&mut net, seq, game_voxel::BlockPos::new(1_000, 40, 1_000));
    }
    let answered = |net: &Net| -> Vec<u32> {
        let mut seqs: Vec<u32> = net
            .client
            .world()
            .resource::<Received>()
            .messages
            .iter()
            .filter_map(|m| match m {
                WorldToClient::EditAck { seq, .. } => Some(*seq),
                _ => None,
            })
            .collect();
        seqs.sort_unstable();
        seqs
    };
    net.step_until(|net| answered(net).len() >= MAX_EDIT_REQUESTS_PER_FRAME);
    net.steps(5);
    assert_eq!(
        answered(&net),
        (0..cap).collect::<Vec<_>>(),
        "the first ones answered, the rest never"
    );
    let limiter = net.server.world().get::<EditLimiter>(net.link).unwrap();
    assert_eq!((limiter.rejected, limiter.dropped), (cap, sent - cap));
}

/// Step D5-4 (review): a link without a player (here still in the pre-game, never `Ready`)
/// gets no answer to a command: nothing runs before its player exists.
#[test]
fn a_link_without_a_player_gets_no_command_answer() {
    let mut net = Net::with(NetOptions {
        handshake: Handshake::Silent,
        ..NetOptions::default()
    });
    net.steps(10);
    send_command(&mut net, 1, "help");
    net.steps(30);
    assert!(command_replies(&net).is_empty());
}

// The far view (ADR 0046, stages L4 and L5): the server streams surface tiles to the clients
// that ask, after their chunks, and sends a newer revision when an edit changes one.

/// Client: the far view's messages received, and the tiles it holds (decoded), as the real
/// client keeps them.
#[derive(Resource, Default)]
struct FarReceived {
    messages: Vec<FarToClient>,
    /// Each tile held: the revision received and the tile.
    held: BTreeMap<TileKey, (u32, SurfaceTile)>,
    /// Acknowledge the tiles of each frame, as the real client does.
    auto_ack: bool,
    /// A modified client: every frame, acknowledge this many tiles, received or not.
    flood_ack: Option<u16>,
}

/// lightyear clears unread messages in `Last`: read them during the frame.
fn drain_far_messages(
    mut receivers: Query<
        '_,
        '_,
        (
            &mut MessageReceiver<FarToClient>,
            &mut MessageSender<ClientIntent>,
        ),
    >,
    mut far: ResMut<'_, FarReceived>,
) {
    for (mut receiver, mut sender) in &mut receivers {
        let mut tiles = 0_u16;
        for message in receiver.receive() {
            match &message {
                FarToClient::Tile {
                    key,
                    revision,
                    payload,
                } => {
                    let tile = SurfaceTile::decode_compressed(payload.as_bytes()).unwrap();
                    far.held.insert(key.key(), (*revision, tile));
                    tiles += 1;
                }
                FarToClient::TileUnload { key } => {
                    far.held.remove(&key.key());
                }
                FarToClient::FarView { .. } => {}
            }
            far.messages.push(message);
        }
        if far.auto_ack && tiles > 0 {
            sender.send::<IntentChannel>(ClientIntent::TileAck { count: tiles });
        }
        if let Some(count) = far.flood_ack {
            sender.send::<IntentChannel>(ClientIntent::TileAck { count });
        }
    }
}

impl Net {
    /// Client: sends `SetFarView { chunks }`.
    fn far_view(&mut self, chunks: u8) {
        self.client
            .world_mut()
            .get_mut::<MessageSender<ClientIntent>>(self.client_entity)
            .unwrap()
            .send::<IntentChannel>(ClientIntent::SetFarView { chunks });
    }

    /// Client: the far view's messages and tiles.
    fn far(&self) -> &FarReceived {
        self.client.world().resource::<FarReceived>()
    }

    /// Client: the `FarView` answers received so far, in order.
    fn far_answers(&self) -> Vec<u8> {
        self.far()
            .messages
            .iter()
            .filter_map(|message| match message {
                FarToClient::FarView { chunks } => Some(*chunks),
                _ => None,
            })
            .collect()
    }

    /// Server: the client's far view.
    fn tiles(&self) -> TileStream {
        self.server
            .world()
            .get::<TileStream>(self.link)
            .unwrap()
            .clone()
    }

    /// Server: its far view's surface.
    fn surface(&self) -> &ServerSurface {
        self.server.world().resource::<ServerSurface>()
    }

    /// Whether the client holds every tile the server wants it to have, each at the server's
    /// revision.
    fn holds_far_view(&self) -> bool {
        let tiles = self.tiles();
        let (far, surface) = (self.far(), self.surface());
        !tiles.desired().is_empty()
            && tiles.desired().iter().all(|&key| {
                far.held.get(&key).map(|(revision, _)| *revision) == Some(surface.revision(key))
            })
    }

    /// How far the client's far view is, for a wait's failure.
    fn describe_far(&self) -> String {
        let tiles = self.tiles();
        format!(
            "client holds {} tiles of {} desired; {} sent, {} in flight, {} built, {} building",
            self.far().held.len(),
            tiles.desired().len(),
            tiles.sent,
            tiles.in_flight(),
            self.surface().built,
            self.surface().builds_len()
        )
    }
}

/// A stand-in for the generator's tiles: flat land everywhere (cheap to build).
const FLAT: game_voxel::Top = game_voxel::Top {
    height: 10,
    block: game_voxel::BlockId(1),
};

fn flat_tiles() -> TileGenerator {
    TileGenerator::from_fn(|_| SurfaceTile::from_fn(|_, _| FLAT))
}

/// A client asking for a far view gets the answer, then every tile of it nearest first, each
/// the generator's tile for land nobody edited (level 1: the exact path), and acknowledges
/// them all.
#[test]
fn a_far_view_streams_the_generators_tiles_nearest_first() {
    use game_server::far::desired_tiles;

    let mut net = Net::new();
    net.own_player();
    let home = net.spawn_chunk();
    net.hold_in(home);
    net.far_view(10);
    net.step_until(|net| !net.far_answers().is_empty());
    assert_eq!(net.far_answers(), [10]);
    net.step_until_or(|net| net.holds_far_view(), Net::describe_far);
    let desired = desired_tiles((home.x, home.z), 10);
    assert_eq!(net.tiles().desired(), desired.as_slice());
    let sent: Vec<TileKey> = net
        .far()
        .messages
        .iter()
        .filter_map(|message| match message {
            FarToClient::Tile { key, .. } => Some(key.key()),
            _ => None,
        })
        .collect();
    assert_eq!(sent, desired, "each tile once, nearest first");
    let registry = registry();
    let generator = WorldGenerator::new(7, &worldgen(&registry), &registry).unwrap();
    for (&key, (revision, tile)) in &net.far().held {
        assert_eq!((key.level(), *revision), (1, 0));
        assert_eq!(
            *tile,
            generator.surface_tile(key, game_worldgen::TilePath::Exact),
            "{key:?}"
        );
    }
    net.steps(5);
    let tiles = net.tiles();
    assert_eq!((tiles.in_flight(), tiles.excess_acks), (0, 0));
    assert_eq!(tiles.acked, tiles.sent);
}

/// INV-30: a world where nobody asks for a far view builds no tile, even when edited.
#[test]
fn an_idle_world_without_far_views_builds_nothing() {
    let mut net = Net::new();
    net.own_player();
    let (_, feet) = net.server_players()[0];
    let below = feet.0.block();
    break_and_save(
        &mut net,
        0,
        game_voxel::BlockPos::new(below.x, below.y - 1, below.z),
    );
    net.steps(90);
    let surface = net.surface();
    assert_eq!(
        (surface.built, surface.builds_len(), surface.cached_len()),
        (0, 0, 0)
    );
    assert!(net.far().messages.is_empty());
    assert_eq!(net.tiles().radius(), 0);
}

/// A modified client: its far view request past the protocol's range is clamped and capped,
/// a flood of tile acks is counted and throttles the link's one byte budget, the window
/// holds, and every tile it gets is one the server chose around its player (it can name
/// none).
#[test]
fn a_hostile_far_view_client_is_clamped_counted_and_throttled() {
    use game_server::far::desired_tiles;

    let window = 8;
    let mut net = Net::with(NetOptions {
        limits: StreamingLimits {
            ack_abuse_threshold: 40,
            ..StreamingLimits::default()
        },
        far: FarLimits {
            max_radius: 16,
            window,
            ..FarLimits::default()
        },
        tiles: Some(flat_tiles()),
        ..NetOptions::default()
    });
    net.own_player();
    let home = net.spawn_chunk();
    net.hold_in(home);
    net.far_view(255);
    net.step_until(|net| !net.far_answers().is_empty());
    assert_eq!(
        net.far_answers(),
        [16],
        "clamped to 128, capped at the server's"
    );
    assert_eq!(net.tiles().clamped_requests, 1);
    {
        let mut far = net.client.world_mut().resource_mut::<FarReceived>();
        far.auto_ack = false;
        far.flood_ack = Some(u16::try_from(window).unwrap());
    }
    assert!(!net.stream().throttled());
    net.step_until_or(
        |net| {
            let tiles = net.tiles();
            assert!(tiles.in_flight() <= window, "the window holds");
            tiles.abusive()
        },
        Net::describe_far,
    );
    let tiles = net.tiles();
    assert!(tiles.excess_acks + tiles.dropped_acks >= 40);
    assert!(net.stream().throttled(), "the link's budget is throttled");
    let chosen = desired_tiles((home.x, home.z), 16);
    for message in &net.far().messages {
        if let FarToClient::Tile { key, .. } = message {
            assert!(chosen.contains(&key.key()), "{key:?} was not the server's");
        }
    }
}

/// ADR 0046 "Updates": breaking a column's top changes the tiles holding it at every level,
/// once the edit delay has passed; the client gets its tile again at the new revision, with
/// the new top, and a client far from the edit (the same player, moved 40 chunks away: the
/// harness has one client) gets the coarser tile holding it with the edit too.
#[test]
fn an_edit_reaches_the_far_view_as_a_newer_tile_at_every_level() {
    use game_server::far::tile_columns;
    use game_voxel::{BlockId, BlockPos, SUB_BLOCK_UNITS, Top};

    let mut net = Net::with(NetOptions {
        limits: StreamingLimits {
            interest: Interest::new(2, 1).unwrap(),
            ground_layers: 0,
            ..StreamingLimits::default()
        },
        far: FarLimits {
            max_radius: 48,
            edit_delay_ticks: 30,
            ..FarLimits::default()
        },
        tiles: Some(flat_tiles()),
        ..NetOptions::default()
    });
    net.own_player();
    // A column every level samples: x and z multiples of 16, near the spawn point.
    let spawn = net.server.world().resource::<SpawnPoint>().0.block();
    let (x, z) = (spawn.x.div_euclid(16) * 16, spawn.z.div_euclid(16) * 16);
    let stand = |y: i32| {
        let corner = SubBlockPos::from_block(BlockPos::new(x, y, z));
        SubBlockPos::new(
            corner.x + SUB_BLOCK_UNITS / 2,
            corner.y,
            corner.z + SUB_BLOCK_UNITS / 2,
        )
    };
    let column = BlockPos::new(x, spawn.y, z).chunk();
    net.hold = Some(stand(spawn.y));
    net.step_until(|net| (-1..=1).all(|dy| net.server_has(column.offset(0, dy, 0))));
    let highest = |net: &Net, from: i32| {
        (spawn.y - 64..from)
            .rev()
            .map(|y| BlockPos::new(x, y, z))
            .find(|&pos| server_block(net, pos).is_some_and(|block| block != BlockId::AIR))
    };
    let top = highest(&net, spawn.y + 96).expect("ground under the column");
    net.hold = Some(stand(top.y + 1));
    net.far_view(48);
    net.step_until_or(|net| net.holds_far_view(), Net::describe_far);
    let near = TileKey::containing(1, x, z).unwrap();
    let sample = |key: TileKey| {
        let (ox, oz) = key.origin();
        (
            usize::try_from((x - ox) / key.cell()).unwrap(),
            usize::try_from((z - oz) / key.cell()).unwrap(),
        )
    };
    let (sx, sz) = sample(near);
    assert_eq!(net.far().held[&near], (0, flat_tiles_tile()));
    assert_eq!(net.far().held[&near].1.get(sx, sz), FLAT);

    break_and_save(&mut net, 1, top);
    let below = highest(&net, top.y).expect("a block under the top");
    let expected = Top {
        height: i16::try_from(below.y).unwrap(),
        block: server_block(&net, below).unwrap(),
    };
    let containing: Vec<TileKey> = (1..=4)
        .map(|level| TileKey::containing(level, x, z).unwrap())
        .collect();
    // Not before the delay: edits close together are one rebuild.
    assert!(
        containing
            .iter()
            .all(|&key| net.surface().revision(key) == 0)
    );
    net.step_until(|net| {
        containing
            .iter()
            .all(|&key| net.surface().revision(key) == 1)
    });
    net.step_until_or(
        |net| {
            net.far()
                .held
                .get(&near)
                .is_some_and(|(revision, _)| *revision == 1)
        },
        Net::describe_far,
    );
    assert_eq!(net.far().held[&near].1.get(sx, sz), expected);

    // 40 chunks away, the column is in a coarser tile of the far view, with the edit.
    let up = stand(top.y + 1);
    net.hold = Some(SubBlockPos::new(
        up.x + 40 * 32 * SUB_BLOCK_UNITS,
        up.y,
        up.z,
    ));
    let away = (column.x + 40, column.z);
    net.step_until_or(
        |net| net.tiles().centre() == Some(away) && net.holds_far_view(),
        Net::describe_far,
    );
    let tiles = net.tiles();
    let coarse = *tiles
        .desired()
        .iter()
        .find(|&&key| {
            let ((x0, z0), (x1, z1)) = tile_columns(key);
            (x0..=x1).contains(&column.x) && (z0..=z1).contains(&column.z)
        })
        .expect("the edited column is in the far view");
    assert!(coarse.level() >= 2, "{coarse:?}");
    let (revision, tile) = &net.far().held[&coarse];
    assert_eq!(*revision, 1);
    let (sx, sz) = sample(coarse);
    assert_eq!(tile.get(sx, sz), expected);
    assert!(
        !net.far().held.contains_key(&near),
        "the finer tile was replaced"
    );
}

/// The flat stand-in's tile.
fn flat_tiles_tile() -> SurfaceTile {
    SurfaceTile::from_fn(|_, _| FLAT)
}

/// The client asks for its far view once, when connected, usually while its join still loads
/// (as it asks for its view distance): the request is kept on the link's far view, inserted at
/// `Connected`, and applied and answered once the player spawns, never before.
#[test]
fn a_far_view_asked_during_the_join_is_answered_at_spawn() {
    let (mut net, manual) = Net::with_manual_player_loads(NetOptions {
        tiles: Some(flat_tiles()),
        ..NetOptions::default()
    });
    let load = loop {
        if let Some(load) = manual.next() {
            break load;
        }
        net.steps(1);
    };
    net.far_view(12);
    net.steps(10);
    assert!(net.far_answers().is_empty(), "no player yet");
    assert!(net.far().held.is_empty());
    assert_eq!(net.tiles().requests, 1, "kept on the link");
    load.answer(Ok(game_persistence::PlayerLookup::Absent));
    net.step_until(|net| !net.far_answers().is_empty());
    assert_eq!(net.far_answers(), [12]);
    net.step_until_or(|net| net.holds_far_view(), Net::describe_far);
}
