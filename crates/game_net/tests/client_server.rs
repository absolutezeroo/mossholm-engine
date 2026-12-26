//! Client + server in one process over lightyear's in-memory crossbeam transport, with
//! manual time: one `step()` = one `TICK_DURATION` on every app, clients first (the order of
//! lightyear's own `ClientServerStepper`, `lightyear_tests` 0.31.0).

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
    IntentChannel, LinkFaults, LocalInputMarker, MAX_INPUT_MESSAGES_PER_FRAME,
    MAX_INPUT_TICKS_PER_MESSAGE, MoveAction, MoveActionState, MoveInputSequence, NetClientPlugin,
    NetServerPlugin, PROTOCOL_ID, RejectedInputs, UnconfirmedBytes, WorldChannel, WriteMoveInput,
    protocol_id, replicated_player,
};
use game_protocol::{
    ChunkPayload, EncodedChunk, FarToClient, MoveInput, PROTOCOL_VERSION, PreGameToClient,
    RefusalReason, WorldToClient,
};
use game_sim::{
    Blocks, LocalTickPlugin, PlayerInput, PrevSimPos, SimPlugin, SimPos, TICK_DURATION, Tick,
    player_bundle,
};
use game_voxel::{
    AIR_NAME, BlockFlags, BlockId, BlockRegistry, ChunkPos, ChunkRevision, SubBlockPos,
    registry::BlockDef,
};
use lightyear::core::tick::TickDuration;
use lightyear::crossbeam::CrossbeamIo;
use lightyear::input::input_message::{
    ActionStateSequence, InputMessage, InputTarget, PerTargetData,
};
use lightyear::prelude::client::{Client, Connect, LocalTimelineSync, NetcodeClient};
use lightyear::prelude::input::InputChannel;
use lightyear::prelude::input::native::{ActionState, NativeBuffer};
use lightyear::prelude::server::input::InputSystems as ServerInputSystems;
use lightyear::prelude::server::{NetcodeServer, Start};
use lightyear::prelude::{
    Authentication, ChannelRegistry, Connected, Controlled, ControlledBy, Disconnected, Lifetime,
    Link, LinkOf, Linked, LocalTimeline, MessageManager, MessageReceiver, MessageSender,
    NetworkTarget, PeerAddr, PeerId, PingConfig, PingManager, Predicted, Replicate,
    ReplicationReceiver, ReplicationSender, Transport,
};
use lightyear::transport::channel::ChannelKind;

/// Test-only key: `Authentication::Manual` hands it to the client, which is never done in
/// production (connect tokens).
const KEY: [u8; 32] = [7; 32];
const SERVER_ADDR: SocketAddr = SocketAddr::new(std::net::IpAddr::V4(Ipv4Addr::LOCALHOST), 5000);
/// Generous bound on the steps needed to connect and sync (a few in practice).
const MAX_STEPS: usize = 300;

struct TestClient {
    app: App,
    /// The `Client` entity in `app`.
    entity: Entity,
    /// Its `ClientOf` link entity in the server app.
    link: Entity,
    id: PeerId,
}

struct Net {
    server: App,
    server_entity: Entity,
    clients: Vec<TestClient>,
    now: Instant,
}

/// The simulation, minus its local clock (lightyear's timeline drives `Tick`), with an
/// air-only block registry.
fn add_sim(app: &mut App) {
    let air = BlockDef {
        name: AIR_NAME.to_owned(),
        flags: BlockFlags::default(),
        color: [0, 0, 0],
    };
    app.add_plugins(SimPlugin.build().disable::<LocalTickPlugin>())
        .insert_resource(Blocks(BlockRegistry::new(vec![air]).unwrap()));
}

impl Net {
    /// A started server and `n` connected, synchronized clients.
    fn new(n: u64) -> Self {
        let mut net = Self::server_only();
        for id in 0..n {
            net.add_client(id, PROTOCOL_ID);
        }
        net.step_until(|net| {
            net.clients.iter().all(|c| {
                c.app.world().get::<Connected>(c.entity).is_some()
                    && net.server.world().get::<Connected>(c.link).is_some()
                    && c.app.world().resource::<LocalTimelineSync>().is_synced()
            })
        });
        net
    }

    /// A started server, no client.
    fn server_only() -> Self {
        let now = Instant::now();
        let mut server = App::new();
        server.add_plugins((MinimalPlugins, NetServerPlugin));
        add_sim(&mut server);
        server.finish();
        server.cleanup();
        let server_entity = server
            .world_mut()
            .spawn(NetcodeServer::new(
                lightyear::prelude::server::NetcodeConfig {
                    protocol_id: PROTOCOL_ID,
                    private_key: KEY,
                    // Crossbeam has no socket address to check tokens against.
                    server_addr_check: false,
                    ..default()
                },
            ))
            .id();
        server
            .world_mut()
            .resource_mut::<Time<Real>>()
            .update_with_instant(now);
        server.world_mut().trigger(Start {
            entity: server_entity,
        });
        server.world_mut().flush();

        Self {
            server,
            server_entity,
            clients: Vec::new(),
            now,
        }
    }

    /// Client `id`, connecting with netcode `protocol_id`.
    fn add_client(&mut self, id: u64, protocol_id: u64) {
        let server_entity = self.server_entity;
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, NetClientPlugin));
        add_sim(&mut app);
        app.finish();
        app.cleanup();
        let (client_io, server_io) = CrossbeamIo::new_pair();
        let auth = Authentication::Manual {
            server_addr: SERVER_ADDR,
            client_id: id,
            private_key: KEY,
            protocol_id,
        };
        let netcode = NetcodeClient::new(auth, default()).unwrap();
        let entity = app
            .world_mut()
            .spawn((
                Client,
                // Ping every frame: the clock syncs in a few steps.
                PingManager::new(PingConfig {
                    ping_interval: Duration::ZERO,
                }),
                ReplicationReceiver,
                netcode,
                client_io,
            ))
            .id();
        let link = self
            .server
            .world_mut()
            .spawn((
                LinkOf {
                    endpoint: server_entity,
                },
                Link::default(),
                PeerAddr(SocketAddr::new(
                    std::net::IpAddr::V4(Ipv4Addr::LOCALHOST),
                    6000 + id as u16,
                )),
                Linked,
                server_io,
                ReplicationSender,
                PingManager::new(PingConfig {
                    ping_interval: Duration::ZERO,
                }),
            ))
            .id();
        app.world_mut()
            .resource_mut::<Time<Real>>()
            .update_with_instant(self.now);
        app.world_mut().trigger(Connect { entity });
        self.clients.push(TestClient {
            app,
            entity,
            link,
            id: PeerId::Netcode(id),
        });
    }

    /// Advances every app by exactly one tick.
    fn step(&mut self) {
        self.now += TICK_DURATION;
        for client in &mut self.clients {
            client
                .app
                .insert_resource(TimeUpdateStrategy::ManualInstant(self.now));
            client.app.update();
        }
        self.server
            .insert_resource(TimeUpdateStrategy::ManualInstant(self.now));
        self.server.update();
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

    /// Server: spawns the simulated player controlled by client `i`.
    fn spawn_player(&mut self, i: usize) -> Entity {
        let (link, id) = (self.clients[i].link, self.clients[i].id);
        self.server
            .world_mut()
            .spawn((
                player_bundle(SubBlockPos::new(0, 0, 0)),
                replicated_player(link, id),
            ))
            .id()
    }

    /// Client `i`: waits for its own predicted player, gives it the simulation components the
    /// client crate adds, and returns it.
    fn own_player(&mut self, i: usize) -> Entity {
        let find = |net: &mut Self| {
            net.clients[i]
                .app
                .world_mut()
                .query_filtered::<Entity, (With<Controlled>, With<Predicted>, With<LocalInputMarker>)>()
                .iter(net.clients[i].app.world())
                .next()
        };
        self.step_until(|net| find(net).is_some());
        let entity = find(self).unwrap();
        self.clients[i]
            .app
            .world_mut()
            .entity_mut(entity)
            .insert((PlayerInput::default(), PrevSimPos::default()));
        entity
    }
}

/// `(game_sim::Tick, LocalTimeline)` as seen by every `FixedUpdate` run.
#[derive(Resource, Default)]
struct TickLog(Vec<(u32, u32)>);

fn record_ticks(
    tick: Res<'_, Tick>,
    timeline: Res<'_, LocalTimeline>,
    mut log: ResMut<'_, TickLog>,
) {
    log.0.push((tick.0, timeline.tick().0));
}

#[test]
fn connects_and_tick_follows_the_timeline_on_both_sides() {
    let mut net = Net::new(1);
    let apps = [&mut net.server, &mut net.clients[0].app];
    for app in apps {
        app.init_resource::<TickLog>()
            .add_systems(FixedUpdate, record_ticks);
    }
    net.steps(30);

    for app in [&net.server, &net.clients[0].app] {
        let log = &app.world().resource::<TickLog>().0;
        assert_eq!(log.len(), 30, "one fixed step per update");
        for &(tick, timeline) in log {
            assert_eq!(
                tick, timeline,
                "game_sim::Tick must be a copy of LocalTimeline"
            );
        }
        assert!(
            log.windows(2).all(|w| w[1].0 > w[0].0),
            "the tick advances: {log:?}"
        );
    }
}

#[test]
fn fixed_step_is_tick_duration_on_both_sides() {
    let net = Net::new(1);
    for app in [&net.server, &net.clients[0].app] {
        let world = app.world();
        assert_eq!(world.resource::<Time<Fixed>>().timestep(), TICK_DURATION);
        assert_eq!(world.resource::<TickDuration>().0, TICK_DURATION);
    }
}

#[test]
fn world_messages_reach_the_client_in_order() {
    let mut net = Net::new(1);
    // Larger than the ~1200-byte MTU: lightyear fragments it.
    let big = WorldToClient::ChunkData {
        pos: ChunkPos { x: 1, y: -2, z: 3 },
        revision: ChunkRevision(4),
        payload: ChunkPayload::Encoded(EncodedChunk::try_from(vec![9; 5000]).unwrap()),
        parts: None,
        sky: game_protocol::SkyMask::Closed,
        fluids: None,
        biomes: game_protocol::ChunkBiomes::default(),
    };
    let sent = vec![
        big,
        WorldToClient::ChunkData {
            pos: ChunkPos { x: 0, y: 0, z: 0 },
            revision: ChunkRevision(0),
            payload: ChunkPayload::Uniform(BlockId(0)),
            parts: None,
            sky: game_protocol::SkyMask::Open,
            fluids: None,
            biomes: game_protocol::ChunkBiomes::default(),
        },
        WorldToClient::ChunkUnload {
            pos: ChunkPos { x: 1, y: -2, z: 3 },
        },
    ];
    let link = net.clients[0].link;
    {
        let world = net.server.world_mut();
        let mut sender = world.get_mut::<MessageSender<WorldToClient>>(link).unwrap();
        for message in sent.clone() {
            sender.send::<WorldChannel>(message);
        }
    }

    net.clients[0]
        .app
        .init_resource::<Received>()
        .add_systems(Update, drain_world_messages);
    let expected = sent.len();
    net.step_until(|net| net.clients[0].app.world().resource::<Received>().0.len() >= expected);
    let received = &net.clients[0].app.world().resource::<Received>().0;
    // Compared as a bool: a failing `assert_eq!` would print the 5000-byte payload.
    assert!(
        *received == sent,
        "{} messages received, in another order or altered",
        received.len()
    );
}

/// What the peer has not confirmed is counted once, however often lightyear sends it again,
/// until its packets acknowledge it; the messages still arrive in order. Before, nothing in the
/// server could tell how much lightyear held for a link.
#[test]
fn what_a_peer_has_not_confirmed_is_counted_until_its_packets_acknowledge_it() {
    let mut net = Net::new(1);
    let link = net.clients[0].link;
    net.server
        .world_mut()
        .entity_mut(link)
        .insert(UnconfirmedBytes::default());
    let held = |net: &Net| {
        net.server
            .world()
            .get::<UnconfirmedBytes>(link)
            .unwrap()
            .total()
    };
    let data = WorldToClient::ChunkData {
        pos: ChunkPos { x: 0, y: 0, z: 0 },
        revision: ChunkRevision(0),
        payload: ChunkPayload::Encoded(EncodedChunk::try_from(vec![7; 5000]).unwrap()),
        parts: None,
        sky: game_protocol::SkyMask::Open,
        fluids: None,
        biomes: game_protocol::ChunkBiomes::default(),
    };
    let unload = |x| WorldToClient::ChunkUnload {
        pos: ChunkPos { x, y: 0, z: 0 },
    };
    let sent = vec![unload(1), data, unload(2)];
    net.server
        .world_mut()
        .get_mut::<MessageSender<WorldToClient>>(link)
        .unwrap()
        .send::<WorldChannel>(sent[0].clone());
    // The client's app stands still: its link is up and it acknowledges nothing.
    let server_step = |net: &mut Net| {
        net.now += TICK_DURATION;
        net.server
            .insert_resource(TimeUpdateStrategy::ManualInstant(net.now));
        net.server.update();
    };
    server_step(&mut net);
    let small = held(&net);
    assert!((1..100).contains(&small), "{small}");
    {
        let mut sender = net
            .server
            .world_mut()
            .get_mut::<MessageSender<WorldToClient>>(link)
            .unwrap();
        for message in &sent[1..] {
            sender.send::<WorldChannel>(message.clone());
        }
    }
    server_step(&mut net);
    let all = held(&net);
    assert!(all > small + 5000, "{all}");
    for _ in 0..10 {
        server_step(&mut net);
    }
    assert_eq!(held(&net), all, "sent again, not counted again");

    net.clients[0]
        .app
        .init_resource::<Received>()
        .add_systems(Update, drain_world_messages);
    net.step_until(|net| held(net) == 0);
    let received = &net.clients[0].app.world().resource::<Received>().0;
    assert!(*received == sent, "{} messages received", received.len());
}

/// Messages received by the client so far.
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

const HONEST: MoveInput = MoveInput {
    yaw: 1234,
    buttons: MoveInput::FORWARD,
    fly_speed: 0,
    modes: 0,
    pitch: 0,
};
const FORGED: MoveInput = MoveInput {
    yaw: 4321,
    buttons: MoveInput::BACK | MoveInput::JUMP,
    fly_speed: 0,
    modes: 0,
    pitch: 0,
};

/// Client input writer: `HONEST` into the client's own player, `FORGED` into any other entity
/// a modified client marked as its own.
fn write_inputs(
    mut inputs: Query<'_, '_, (&mut MoveActionState, Has<Predicted>), With<LocalInputMarker>>,
) {
    for (mut action, own) in &mut inputs {
        action.0 = MoveAction(if own { HONEST } else { FORGED });
    }
}

#[test]
fn client_input_reaches_the_server_player_input() {
    let mut net = Net::new(1);
    let server_player = net.spawn_player(0);
    let client_player = net.own_player(0);
    net.clients[0]
        .app
        .add_systems(FixedPreUpdate, write_inputs.in_set(WriteMoveInput));
    net.steps(20);

    let client_world = net.clients[0].app.world();
    assert_eq!(
        client_world.get::<PlayerInput>(client_player),
        Some(&PlayerInput(HONEST)),
        "client: ActionState copied into PlayerInput for prediction"
    );
    assert_eq!(
        net.server.world().get::<PlayerInput>(server_player),
        Some(&PlayerInput(HONEST)),
        "server: the received input drives the simulation"
    );
    // The replicated, predicted state exists on the client.
    assert!(client_world.get::<SimPos>(client_player).is_some());
}

#[test]
fn input_targeting_another_clients_entity_is_rejected() {
    let mut net = Net::new(2);
    // Client 0's entity, not predicted by client 0 so that client 0 sends no input for it: an
    // honest input stream would overwrite the forged ticks in the server's input buffer and
    // hide a missing check (verified: without the validator, this test fails).
    let victim_owner = net.clients[0].link;
    let victim = net
        .server
        .world_mut()
        .spawn((
            player_bundle(SubBlockPos::new(0, 0, 0)),
            Replicate::to_clients(NetworkTarget::All),
            ControlledBy {
                owner: victim_owner,
                lifetime: Lifetime::SessionBased,
            },
        ))
        .id();
    let attacker = net.spawn_player(1);
    let attacker_own = net.own_player(1);

    // Client 1 (modified) also sends inputs for client 0's player, which it sees replicated.
    let attacker_app = &mut net.clients[1].app;
    let victim_on_attacker = attacker_app
        .world_mut()
        .query_filtered::<Entity, (With<SimPos>, Without<Controlled>)>()
        .single(attacker_app.world())
        .unwrap();
    assert_ne!(victim_on_attacker, attacker_own);
    attacker_app
        .world_mut()
        .entity_mut(victim_on_attacker)
        .insert(LocalInputMarker::default());
    attacker_app.add_systems(FixedPreUpdate, write_inputs.in_set(WriteMoveInput));
    net.server
        .init_resource::<InputLog>()
        .add_systems(FixedUpdate, log_inputs);
    net.steps(30);

    // The forged input was really sent...
    assert_eq!(
        net.clients[1]
            .app
            .world()
            .get::<MoveActionState>(victim_on_attacker)
            .map(|a| a.0),
        Some(MoveAction(FORGED))
    );
    let log = &net.server.world().resource::<InputLog>().0;
    let inputs_of = |entity| {
        log.iter()
            .filter(move |(e, _)| *e == entity)
            .map(|(_, i)| *i)
    };
    // ...the attacker's own input went through...
    assert!(inputs_of(attacker).any(|input| input == HONEST));
    // ...but the victim never simulated the forged one.
    assert!(inputs_of(victim).count() > 0);
    assert!(inputs_of(victim).all(|input| input != FORGED));
}

/// Every `(player, input)` the server simulated.
#[derive(Resource, Default)]
struct InputLog(Vec<(Entity, MoveInput)>);

fn log_inputs(players: Query<'_, '_, (Entity, &PlayerInput)>, mut log: ResMut<'_, InputLog>) {
    log.0
        .extend(players.iter().map(|(entity, input)| (entity, input.0)));
}

#[test]
#[should_panic(expected = "game_net owns game_sim::Tick")]
fn a_second_clock_is_refused_at_startup() {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, NetServerPlugin, SimPlugin));
    app.finish();
}

/// netcode drops a connect token of another `protocol_id` without answering: the client sees
/// no reason, only a connection timeout (ADR 0003 amended, point to confirm).
#[test]
fn a_client_of_another_protocol_version_never_connects() {
    let mut net = Net::server_only();
    net.add_client(0, protocol_id(PROTOCOL_VERSION + 1));
    net.steps(120);
    let client = &net.clients[0];
    assert!(client.app.world().get::<Connected>(client.entity).is_none());
    assert!(net.server.world().get::<Connected>(client.link).is_none());
    let reason = client
        .app
        .world()
        .get::<Disconnected>(client.entity)
        .map(|d| format!("{:?}", d.reason));
    assert_eq!(
        reason.as_deref(),
        Some("TransportError(\"ConnectionRequestTimedOut\")")
    );
}

#[test]
fn an_input_flood_is_capped_per_server_frame() {
    let mut net = Net::new(1);
    net.spawn_player(0);
    net.own_player(0);
    net.steps(10);
    let link = net.clients[0].link;
    assert_eq!(
        net.server.world().get::<RejectedInputs>(link),
        None,
        "an honest client is never rate limited"
    );

    // The client runs many frames while the server runs one: one input message each.
    const FRAMES: usize = 40;
    for _ in 0..FRAMES {
        net.now += TICK_DURATION / 8;
        let app = &mut net.clients[0].app;
        app.insert_resource(TimeUpdateStrategy::ManualInstant(net.now));
        app.update();
    }
    net.server
        .insert_resource(TimeUpdateStrategy::ManualInstant(net.now));
    net.server.update();
    let rejected = net.server.world().get::<RejectedInputs>(link).map(|r| r.0);
    assert_eq!(
        rejected,
        Some((FRAMES - MAX_INPUT_MESSAGES_PER_FRAME) as u32)
    );
}

/// Each input message as lightyear is about to apply it: its targets, and the ticks of its
/// longest sequence.
#[derive(Resource, Default)]
struct AppliedInputs(Vec<(usize, usize)>);

fn log_messages(
    mut links: Query<
        '_,
        '_,
        &mut MessageReceiver<InputMessage<MoveInputSequence>>,
        Without<Client>,
    >,
    mut log: ResMut<'_, AppliedInputs>,
) {
    for mut receiver in &mut links {
        receiver.retain_messages(|message| {
            let longest = message.inputs.iter().map(|data| data.states.len()).max();
            log.0.push((message.inputs.len(), longest.unwrap_or(0)));
            true
        });
    }
}

/// Failed before: only the number of messages was bounded, so the server applied each of the
/// targets one message named (and lightyear logged an error for each that changed a simulated
/// tick), each over as many ticks as its sender wrote.
#[test]
fn an_input_message_drives_one_player_over_a_few_ticks() {
    let mut net = Net::new(1);
    net.spawn_player(0);
    let own = net.own_player(0);
    net.server.init_resource::<AppliedInputs>().add_systems(
        PreUpdate,
        log_messages
            .after(ServerInputSystems::ValidateInputs)
            .before(ServerInputSystems::ReceiveInputs),
    );
    // Later than the longest sequence below.
    net.steps(80);
    let link = net.clients[0].link;
    let rejected = |net: &Net| net.server.world().get::<RejectedInputs>(link).map(|r| r.0);
    let applied = |net: &mut Net| {
        std::mem::take(&mut net.server.world_mut().resource_mut::<AppliedInputs>().0)
    };
    assert_eq!(rejected(&net), None, "an honest client's messages pass");
    let honest = applied(&mut net);
    assert!(honest.contains(&(1, 5)), "whole: {honest:?}");

    // A modified client: its own player named many times, then over many ticks.
    for (count, targets, ticks) in [(1, 40, 5_u32), (2, 1, 60)] {
        let client = &mut net.clients[0];
        let entity = client.entity;
        let world = client.app.world_mut();
        let end = world.resource::<LocalTimeline>().tick();
        let mut buffer = NativeBuffer::<MoveAction>::default();
        for back in (0..ticks).rev() {
            buffer.set(end - back, ActionState(MoveAction(FORGED)));
        }
        let states =
            MoveInputSequence::build_from_input_buffer(&buffer, ticks as usize, end).unwrap();
        assert_eq!(states.len(), ticks as usize);
        let mut message = InputMessage::new(end);
        message.inputs = vec![
            PerTargetData {
                target: InputTarget::Entity(own),
                states,
            };
            targets
        ];
        world
            .get_mut::<MessageSender<InputMessage<MoveInputSequence>>>(entity)
            .unwrap()
            .send::<InputChannel>(message);
        net.steps(3);
        assert_eq!(
            rejected(&net),
            Some(count),
            "{targets} targets, {ticks} ticks"
        );
        for (targets, ticks) in applied(&mut net) {
            assert!(
                targets <= 1 && ticks <= MAX_INPUT_TICKS_PER_MESSAGE,
                "{targets} targets, {ticks} ticks reached lightyear"
            );
        }
    }
}

/// Client `i`: puts `bytes` on a channel as they are, as a modified client can.
fn send_raw(net: &mut Net, i: usize, channel: ChannelKind, bytes: &[u8]) {
    let client = &net.clients[i];
    client
        .app
        .world()
        .get::<Transport>(client.entity)
        .unwrap()
        .send_erased(channel, bytes.to_vec().into(), 1.0)
        .unwrap();
}

/// The channel of lightyear whose name ends with `name`: it does not export their types.
fn library_channel(net: &Net, name: &str) -> ChannelKind {
    let registry = net.server.world().resource::<ChannelRegistry>();
    (0..)
        .map_while(|id| registry.get_kind_from_net_id(id).copied())
        .find(|kind| registry.get_name_from_kind(kind).ends_with(name))
        .unwrap()
}

/// Server: takes the faults counted for client `i`.
fn take_faults(net: &mut Net, i: usize) -> u32 {
    let link = net.clients[i].link;
    net.server
        .world_mut()
        .get_mut::<LinkFaults>(link)
        .unwrap()
        .take()
}

/// Failed before: lightyear stops at the first message it cannot read and goes on in the next
/// frame, so the rest of what a client sent waited in its link's queue, without a limit.
#[test]
fn messages_nobody_can_read_are_thrown_away_and_counted() {
    let mut net = Net::new(2);
    net.spawn_player(0);
    net.own_player(0);
    net.steps(30);
    assert_eq!(take_faults(&mut net, 0), 0, "an honest client makes none");
    let link = net.clients[0].link;
    for _ in 0..3 {
        for _ in 0..50 {
            // Not even a whole message number.
            send_raw(&mut net, 0, ChannelKind::of::<InputChannel>(), &[0xFF]);
        }
        net.step();
        let waiting: usize = net
            .server
            .world_mut()
            .get_mut::<Transport>(link)
            .unwrap()
            .channel_receives_mut()
            .map(|channel| std::iter::from_fn(|| channel.read_message()).count())
            .sum();
        assert_eq!(waiting, 0, "nothing waits for the next frame");
        assert_eq!(take_faults(&mut net, 0), 1, "once per frame");
    }
    assert_eq!(take_faults(&mut net, 1), 0, "each link has its own");
}

/// Failed before: a message only the server sends was decoded, kept to the frame's end and
/// dropped with a log line, and nobody knew.
#[test]
fn a_message_only_the_server_sends_is_a_fault_of_the_client_that_sends_it() {
    let mut net = Net::new(1);
    let client = &mut net.clients[0];
    client.app.world_mut().entity_mut(client.entity).insert((
        MessageSender::<WorldToClient>::default(),
        MessageSender::<FarToClient>::default(),
        MessageSender::<PreGameToClient>::default(),
    ));
    let world = client.app.world_mut();
    world
        .get_mut::<MessageSender<WorldToClient>>(client.entity)
        .unwrap()
        .send::<IntentChannel>(WorldToClient::SavesStopped);
    world
        .get_mut::<MessageSender<FarToClient>>(client.entity)
        .unwrap()
        .send::<IntentChannel>(FarToClient::FarView { chunks: 1 });
    world
        .get_mut::<MessageSender<PreGameToClient>>(client.entity)
        .unwrap()
        .send::<IntentChannel>(PreGameToClient::Refused(RefusalReason::Timeout));
    net.steps(2);
    assert_eq!(take_faults(&mut net, 0), 3);
}

/// Failed before: the server's replication channels are open both ways, and what a client sent
/// there made replicon panic (it has no place for it).
#[test]
fn what_a_client_sends_on_the_replication_channels_never_reaches_replicon() {
    let mut net = Net::new(1);
    let channels = ["::RepliconUpdatesChannel", "::RepliconMutationsChannel"]
        .map(|name| library_channel(&net, name));
    for channel in channels {
        for _ in 0..3 {
            send_raw(&mut net, 0, channel, &[1, 2, 3]);
        }
        net.steps(2);
        assert_eq!(take_faults(&mut net, 0), 3);
    }
    // The server still replicates to it.
    net.spawn_player(0);
    net.own_player(0);
}

/// lightyear's `SenderMetadata` as it goes on the wire: its number among the messages (the golden
/// `wire_format__golden_registration_order`), a send interval of zero, then the entity it names (a
/// varint of two bytes: its index, and a bit for the first generation).
fn sender_metadata(entity: u16) -> Vec<u8> {
    let [high, low] = (0x4000 | (entity << 2) | 1).to_be_bytes();
    vec![3, 0, 0, 0, 0, 0, high, low]
}

/// lightyear notes for ever the entity each `SenderMetadata` names, whatever the channel it comes
/// on. Failed before: the link of a client that sent them without end grew without end, and no
/// fault was counted. The one an honest client sends as it connects is not a fault.
#[test]
fn what_lightyear_says_of_itself_is_taken_once_per_link() {
    let mut net = Net::new(2);
    net.steps(30);
    assert_eq!(take_faults(&mut net, 0), 0, "an honest client makes none");
    let link = net.clients[0].link;
    let channels = [
        library_channel(&net, "::MetadataChannel"),
        ChannelKind::of::<IntentChannel>(),
    ];
    for channel in channels {
        for entity in 0..1_000 {
            send_raw(&mut net, 0, channel, &sender_metadata(entity));
        }
        let mut faults = 0;
        for _ in 0..30 {
            net.step();
            faults += take_faults(&mut net, 0);
            let manager = net.server.world().get::<MessageManager>(link).unwrap();
            assert!(manager.entity_mapper.remote_to_local.len() <= 1);
            assert!(manager.entity_mapper.local_to_remote.len() <= 1);
        }
        assert_eq!(faults, 1_000, "each of them: the honest one came before");
    }
    // Only the server sends `ProtocolCheck` (three hashes, here none).
    send_raw(&mut net, 0, channels[0], &[2, 0, 0, 0]);
    net.steps(3);
    assert_eq!(take_faults(&mut net, 0), 1);
    assert_eq!(take_faults(&mut net, 1), 0, "each link has its own");
}

/// The replication's reliable messages a peer does not confirm are counted, whatever it confirms
/// of the other channels. Failed before: nothing counted them, and lightyear keeps and sends
/// again each of them without a limit.
#[test]
fn the_replication_a_peer_does_not_confirm_is_counted() {
    let mut net = Net::new(1);
    net.steps(10);
    let link = net.clients[0].link;
    net.server
        .world_mut()
        .entity_mut(link)
        .insert(UnconfirmedBytes::default());
    let updates = |net: &Net| {
        let unconfirmed = net.server.world().get::<UnconfirmedBytes>(link).unwrap();
        assert_eq!((unconfirmed.total(), unconfirmed.span()), (0, 0));
        unconfirmed.updates()
    };
    // The client's app stands still: its link is up and it acknowledges nothing.
    let server_step = |net: &mut Net| {
        net.now += TICK_DURATION;
        net.server
            .insert_resource(TimeUpdateStrategy::ManualInstant(net.now));
        net.server.update();
    };
    for _ in 0..10 {
        net.server.world_mut().spawn((
            SimPos(SubBlockPos::new(0, 0, 0)),
            Replicate::to_clients(NetworkTarget::All),
        ));
        server_step(&mut net);
    }
    let sent = updates(&net);
    assert!((5..=11).contains(&sent), "about one per tick: {sent}");
    for _ in 0..10 {
        server_step(&mut net);
    }
    assert!(updates(&net) <= sent + 1, "sent again, not counted again");
    net.step_until(|net| updates(net) == 0);
}
