//! The harness: a started server and one connected client, the messages the client keeps,
//! and the helpers more than one topic uses.

use std::collections::{BTreeMap, BTreeSet};
use std::net::{Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::time::Duration;

use bevy::platform::time::Instant;
use bevy::prelude::*;
use bevy::time::TimeUpdateStrategy;
use game_net::{
    DEV_PRIVATE_KEY, IntentChannel, LocalInputMarker, MAX_UNCONFIRMED_SPAN, MoveAction,
    MoveActionState, NetClientPlugin, PROTOCOL_ID, PreGameChannel, UnconfirmedBytes, WorldChannel,
    WriteMoveInput,
};
use game_protocol::{
    ClientIntent, FarToClient, MoveInput, PreGameToClient, PreGameToServer, WireContentHash,
    WorldToClient,
};
use game_server::commands::ServerRights;
use game_server::far::{FarLimits, TileGenerator};
use game_server::roles::DefaultRoleFlight;
use game_server::streaming::{ChunkStream, Interest, StreamingLimits};
use game_server::{
    HostLink, PlayerIds, ServerPlugin, ServerWorld, SessionPlayer, Sessions, SpawnPoint,
    WorldLimits,
};
use game_sim::{
    Blocks, LocalTickPlugin, MoveAbilities, MoveState, PlayerInput, PrevSimPos, SimPlugin, SimPos,
    TICK_DURATION, VoxelWorld,
};
use game_voxel::{BlockRegistry, ChunkPos, LocalPos, SubBlockPos, SurfaceTile, TileKey};
use game_worldgen::WorldGenerator;
use lightyear::crossbeam::CrossbeamIo;
use lightyear::prelude::client::{Client, Connect, Disconnect, LocalTimelineSync, NetcodeClient};
use lightyear::prelude::server::NetcodeConfig;
use lightyear::prelude::{
    Authentication, Connected, Controlled, ControlledBy, Link, LinkOf, Linked, MessageReceiver,
    MessageSender, PeerAddr, PingConfig, PingManager, Predicted, ReplicationReceiver,
};

pub(crate) const SERVER_ADDR: SocketAddr =
    SocketAddr::new(std::net::IpAddr::V4(Ipv4Addr::LOCALHOST), 5000);
/// Generous: generation runs unoptimized in test builds.
pub(crate) const DEADLINE: Duration = Duration::from_secs(60);
/// Spawn area: every chunk within distance² 2 of the spawn chunk is generated at startup, so
/// the first windows of chunks never wait for generation.
pub(crate) const PREGEN_RADIUS: i32 = 2;

pub(crate) fn worldgen(registry: &BlockRegistry) -> game_content::WorldgenSettings {
    game_content::load_worldgen(
        include_str!("../../../../content/mossholm_survival/worldgen.ron"),
        registry,
    )
    .unwrap()
}

pub(crate) fn registry() -> BlockRegistry {
    game_content::test_support::shipped_registry()
}

pub(crate) struct Net {
    pub(crate) server: App,
    pub(crate) client: App,
    /// The `Client` entity in `client`.
    pub(crate) client_entity: Entity,
    /// Its link entity in `server`.
    pub(crate) link: Entity,
    pub(crate) now: Instant,
    /// Server: the client's player is put back here before every step (a held position, so
    /// that gravity never moves it to another chunk).
    pub(crate) hold: Option<SubBlockPos>,
    /// A second sender of the server-to-client channel, so that the channel stays open when
    /// the server drops its end of the link: a stopping server can then tell the client only
    /// through its disconnect packets, as over UDP.
    pub(crate) _keep_open: Box<dyn std::any::Any>,
}

/// The server's settings of a test, and how its client acknowledges chunks.
pub(crate) struct NetOptions {
    pub(crate) limits: StreamingLimits,
    pub(crate) world: WorldLimits,
    /// The default role's flight (`allow_flight`, `max_fly_speed`), as `add_server_plugins`
    /// applies it (step D5-5d).
    pub(crate) flight: DefaultRoleFlight,
    /// The world allows cheats (its `world.ron`, as `insert_world_rules` applies it): flying
    /// is one, so nobody flies without it.
    pub(crate) allow_cheats: bool,
    /// The server-side link is marked [`HostLink`], as the `game` binary marks its own.
    pub(crate) host_link: bool,
    /// How long a join may wait (step S4c-5b), set before the client connects.
    pub(crate) join: game_server::JoinLimits,
    /// The client acknowledges every chunk it receives, as the real client does.
    pub(crate) auto_ack: bool,
    /// The client's netcode id: its identity is `dev_client(client_id)` (step S4c-9).
    pub(crate) client_id: u64,
    /// How the client answers the server's content announcement (step N8-3).
    pub(crate) handshake: Handshake,
    /// The client connects with a connect token carrying this user data (step LAN-2), instead
    /// of building its own from the key.
    pub(crate) user_data: Option<[u8; 256]>,
    /// The client connects with this connect token as it is (one the host's token service
    /// handed out, step LAN-2b); it wins over `user_data` and `client_id`.
    pub(crate) token: Option<lightyear::netcode::ConnectToken>,
    /// The server resolves LAN guests from their token's user data, as the `game` binary's
    /// integrated server does (`LanIdentities`, step LAN-2).
    pub(crate) lan_identities: bool,
    /// The far view's settings (ADR 0046).
    pub(crate) far: FarLimits,
    /// The far view's tile builds; `None`: the world's generator (seed 7), as the binaries
    /// build it.
    pub(crate) tiles: Option<TileGenerator>,
}

/// How the test client answers the server's `Announce` (step N8-3).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Handshake {
    /// `Ready` with the announced hash: a client with the server's content.
    Ready,
    /// Nothing: the test drives the handshake itself.
    Silent,
    /// `Ready` with another hash: a client with other content.
    OtherContent,
}

/// Client: the pre-game messages received, and how to answer `Announce`.
#[derive(Resource)]
pub(crate) struct PreGame {
    pub(crate) handshake: Handshake,
    pub(crate) received: Vec<PreGameToClient>,
}

/// Client: records the server's pre-game messages and answers `Announce` as [`PreGame`] says,
/// with a `Ready` straight away (the real client requests and verifies the snapshot first).
pub(crate) fn answer_pre_game(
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

impl NetOptions {
    /// The smallest interest cylinder: the client has all its chunks after a few ticks.
    pub(crate) fn near() -> Self {
        Self {
            limits: StreamingLimits {
                interest: Interest::new(2, 1).unwrap(),
                ..StreamingLimits::default()
            },
            ..Self::default()
        }
    }
}

impl Net {
    /// A started server with a small generated world and one connected, synchronized client
    /// that acknowledges every chunk it receives.
    pub(crate) fn new() -> Self {
        Self::with(NetOptions::default())
    }

    /// Same, with these `options`.
    pub(crate) fn with(options: NetOptions) -> Self {
        Self::build(options, None, None)
    }

    /// Same, without a world database but with player loads the test answers by hand
    /// (step S4c-5b): the client connects, and its join waits for the answer.
    pub(crate) fn with_manual_player_loads(
        options: NetOptions,
    ) -> (Self, game_persistence::ManualPlayerLoads) {
        let (loads, manual) = game_persistence::manual_player_loads(16);
        (Self::build(options, None, Some(loads)), manual)
    }

    /// Same, on the world database `db` (step S4b-5c): the spawn area and every chunk
    /// acquired later are loaded from it first; edits are saved in it.
    pub(crate) fn with_database(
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

    pub(crate) fn build(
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
        let generator = WorldGenerator::with_fluids(
            7,
            &worldgen(&registry),
            &registry,
            &game_content::test_support::shipped_fluids(),
        )
        .unwrap();
        match database {
            Some((mut client, loads, (player_loads, player_ids))) => {
                let clock = game_server::WorldClock::saved(&mut client).unwrap();
                let saved =
                    game_server::world::SavedBlocks::of(std::sync::Arc::new(registry.clone()));
                ServerWorld::open(generator, PREGEN_RADIUS, &loads, &saved)
                    .unwrap()
                    .insert_into(&mut server);
                server
                    .insert_resource(clock)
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
            let generator = WorldGenerator::with_fluids(
                7,
                &worldgen(&registry),
                &registry,
                &game_content::test_support::shipped_fluids(),
            )
            .unwrap();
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

    pub(crate) fn step(&mut self) {
        if let Some(feet) = self.hold {
            self.teleport(feet);
        }
        self.now += TICK_DURATION;
        for app in [&mut self.client, &mut self.server] {
            app.insert_resource(TimeUpdateStrategy::ManualInstant(self.now));
            app.update();
        }
    }

    /// One tick of the server alone: the client's app stands still, its link up, and its packets
    /// confirm nothing.
    pub(crate) fn server_step(&mut self) {
        self.now += TICK_DURATION;
        self.server
            .insert_resource(TimeUpdateStrategy::ManualInstant(self.now));
        self.server.update();
    }

    /// Server: what the client has not confirmed.
    pub(crate) fn unconfirmed(&self) -> &UnconfirmedBytes {
        self.server
            .world()
            .get::<UnconfirmedBytes>(self.link)
            .unwrap()
    }

    /// Has the client's link cut off, as a client that asks for small answers and confirms none
    /// of them gets it (here they are sent at once, by the test); then the client confirms and
    /// receives all of them, so that only the server decides what it is sent from there.
    #[track_caller]
    pub(crate) fn cut_off(&mut self) {
        let answers = |net: &Self| {
            let received = net.client.world().resource::<Received>();
            let small = |m: &&WorldToClient| matches!(m, WorldToClient::SavesStopped);
            received.messages.iter().filter(small).count()
        };
        // Nothing else on its way: the small messages have the channel's next numbers.
        self.step_until(|net| {
            net.stream().chunks().queued_len() == 0 && net.unconfirmed().span() == 0
        });
        let mut sender = self
            .server
            .world_mut()
            .get_mut::<MessageSender<WorldToClient>>(self.link)
            .unwrap();
        for _ in 0..MAX_UNCONFIRMED_SPAN {
            sender.send::<WorldChannel>(WorldToClient::SavesStopped);
        }
        self.server_step();
        assert_eq!(self.unconfirmed().span(), MAX_UNCONFIRMED_SPAN);
        assert!(!self.stream().cut_off());
        self.server_step();
        assert!(self.stream().cut_off(), "cut off by their number");
        self.step_until(|net| net.unconfirmed().span() == 0);
        assert_eq!(answers(self), MAX_UNCONFIRMED_SPAN);
        assert!(self.stream().cut_off(), "for good");
    }

    pub(crate) fn steps(&mut self, n: usize) {
        for _ in 0..n {
            self.step();
        }
    }

    #[track_caller]
    pub(crate) fn step_until(&mut self, done: impl FnMut(&mut Self) -> bool) {
        self.step_until_or(done, |_| String::new());
    }

    /// `step_until`, and on the deadline the panic tells what `describe` says of the state
    /// (to diagnose a wait that never ends instead of guessing).
    #[track_caller]
    pub(crate) fn step_until_or(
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
    pub(crate) fn hold_in(&mut self, pos: ChunkPos) {
        let block = pos.block(LocalPos::new(16, 16, 16).unwrap());
        self.hold = Some(SubBlockPos::from_block(block));
    }

    /// Server: the chunk of the spawn point.
    pub(crate) fn spawn_chunk(&self) -> ChunkPos {
        self.server
            .world()
            .resource::<SpawnPoint>()
            .0
            .block()
            .chunk()
    }

    /// The cylinder `interest` around `centre`.
    pub(crate) fn wanted(interest: Interest, centre: ChunkPos) -> BTreeSet<ChunkPos> {
        interest.wanted(centre).into_iter().collect()
    }

    /// Server: whether chunk `pos` is loaded.
    pub(crate) fn server_has(&self, pos: ChunkPos) -> bool {
        self.server
            .world()
            .resource::<VoxelWorld>()
            .chunk(pos)
            .is_some()
    }

    /// Server: the client's chunk stream.
    pub(crate) fn stream(&self) -> ChunkStream {
        self.server
            .world()
            .get::<ChunkStream>(self.link)
            .unwrap()
            .clone()
    }

    /// Client: what it holds (received and not unloaded) and how many `ChunkData` it got.
    pub(crate) fn received(&self) -> (BTreeSet<ChunkPos>, usize) {
        let received = self.client.world().resource::<Received>();
        (received.held.clone(), received.chunk_data)
    }

    /// Client: sends `ChunkAck`s with these counts, in one frame.
    pub(crate) fn ack(&mut self, counts: &[u16]) {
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
    pub(crate) fn view(&mut self, radii: &[u8]) {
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
    pub(crate) fn view_answers(&self) -> Vec<u8> {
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
    pub(crate) fn teleport(&mut self, feet: SubBlockPos) {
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
    pub(crate) fn server_players(&mut self) -> Vec<(Entity, SimPos)> {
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
    pub(crate) fn own_player(&mut self) -> Entity {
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
pub(crate) struct Received {
    pub(crate) messages: Vec<WorldToClient>,
    /// The chunks the client holds: received and not unloaded since.
    pub(crate) held: BTreeSet<ChunkPos>,
    /// `ChunkData` messages received.
    pub(crate) chunk_data: usize,
    /// `ChunkUnload` messages received.
    pub(crate) unloads: usize,
    /// Acknowledge the chunks of each frame, as the real client does.
    pub(crate) auto_ack: bool,
    /// A modified client: every frame, acknowledge this many chunks, received or not.
    pub(crate) flood_ack: Option<u16>,
}

impl Received {
    /// Keeps `message`, counted as it arrives (never by scanning the history again).
    pub(crate) fn record(&mut self, message: WorldToClient) {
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
pub(crate) fn drain_world_messages(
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
pub(crate) struct TempDir(PathBuf);

impl TempDir {
    /// An empty folder `voxel-connection-<name>-<process id>` in the system's temporary folder.
    pub(crate) fn new(name: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("voxel-connection-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Client: sends `buttons` (yaw 0, base fly speed level) at every tick from now on.
pub(crate) fn hold_buttons(net: &mut Net, buttons: u8) {
    hold_input(net, buttons, 0);
}

/// Client: sends `buttons` (yaw 0) requesting the fly speed level `fly_speed` at every tick
/// from now on.
pub(crate) fn hold_input(net: &mut Net, buttons: u8, fly_speed: i8) {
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
pub(crate) fn hold_move(net: &mut Net, input: MoveInput) {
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
pub(crate) fn server_player(net: &mut Net) -> (SimPos, MoveState, MoveAbilities) {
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

/// Client: sends `EditRequest { seq, Break { block } }`, at the client's tick.
pub(crate) fn send_break(net: &mut Net, seq: u32, block: game_voxel::BlockPos) {
    let tick = net.client.world().resource::<game_sim::Tick>().0;
    net.client
        .world_mut()
        .get_mut::<MessageSender<ClientIntent>>(net.client_entity)
        .unwrap()
        .send::<IntentChannel>(ClientIntent::EditRequest {
            seq,
            tick,
            edit: game_protocol::Edit::Break { block },
        });
}

/// Server: the block at `pos`, if its chunk is loaded.
pub(crate) fn server_block(net: &Net, pos: game_voxel::BlockPos) -> Option<game_voxel::BlockId> {
    net.server.world().resource::<VoxelWorld>().block(pos)
}

/// Breaks `block` from the client and waits until the server applied it and the world
/// database confirmed everything of its chunk (its journal row and any checkpoint:
/// `ChunkSaves::is_unconfirmed`).
#[track_caller]
pub(crate) fn break_and_save(net: &mut Net, seq: u32, block: game_voxel::BlockPos) {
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

/// Step S4c-5b: the server's `SessionPlayer` (id and session) and feet, `None` before the
/// player is spawned.
pub(crate) fn session_player(net: &mut Net) -> Option<(SessionPlayer, SimPos)> {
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
pub(crate) fn sessions(net: &Net) -> &Sessions {
    net.server.world().resource::<Sessions>()
}

/// The client disconnects; steps until the server despawned its player (its leave save is
/// recorded then).
pub(crate) fn leave(net: &mut Net) {
    let entity = net.client_entity;
    net.client.world_mut().trigger(Disconnect { entity });
    net.step_until(|net| session_player(net).is_none());
}

/// Client: the far view's messages received, and the tiles it holds (decoded), as the real
/// client keeps them.
#[derive(Resource, Default)]
pub(crate) struct FarReceived {
    pub(crate) messages: Vec<FarToClient>,
    /// Each tile held: the revision received and the tile.
    pub(crate) held: BTreeMap<TileKey, (u32, SurfaceTile)>,
    /// Acknowledge the tiles of each frame, as the real client does.
    pub(crate) auto_ack: bool,
    /// A modified client: every frame, acknowledge this many tiles, received or not.
    pub(crate) flood_ack: Option<u16>,
}

/// lightyear clears unread messages in `Last`: read them during the frame.
pub(crate) fn drain_far_messages(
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
