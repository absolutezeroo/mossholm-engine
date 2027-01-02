//! One bot: its app, its connection, and the systems that play the protocol (pre-game answer,
//! chunk and far-view acknowledgements, movement input). What it asks for because it joins is
//! `session.rs`'s.

#[cfg(test)]
mod tests;

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

use bevy::app::ScheduleRunnerPlugin;
use bevy::prelude::*;
use game_content::{
    ContentHash,
    items::ItemRegistry,
    snapshot::{VerifiedContent, verify_snapshot},
};
use game_net::{
    DEV_PRIVATE_KEY, IntentChannel, LocalInputMarker, MoveAction, MoveActionState, NetClientPlugin,
    PROTOCOL_ID, PreGameChannel, WriteMoveInput,
};
use game_protocol::{
    ClientIntent, CreaturesToClient, EnterRealm, FarToClient, MoveInput, PreGameToClient,
    PreGameToServer, RefusalReason, RegistrySnapshot, WireContentHash, WorldToClient,
};
use game_sim::{LocalTickPlugin, SimPlugin};
use game_voxel::{BlockFlags, BlockId, BlockRegistry};
use lightyear::prelude::client::{Client, Connect, Disconnect, NetcodeClient};
use lightyear::prelude::{
    Authentication, Connected, Controlled, LocalAddr, MessageReceiver, MessageSender, PeerAddr,
    Predicted, ReplicationReceiver, UdpIo,
};

use crate::behaviour::{Answer, Behaviour, item_placing};

/// What the bot sends as its movement input at every tick: its behaviour writes it (step
/// LT-5); the default stands still.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BotInput(pub MoveInput);

/// The server's answers to what the bot sent, received this frame: for its behaviour.
#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct Answers(pub Vec<Answer>);

/// The names of the commands the server lets this bot run (what its console would complete).
#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct MayRun(pub Vec<String>);

/// A block of the server's content that this bot may place, looked for only if its behaviour
/// places some. With the blocks its parameters name ([`Behaviour::learn`]), all a bot reads in the
/// content.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Placeable(pub Option<BlockId>);

/// What the bot saw since its app started. What it sent, and the answers, are counted by its
/// behaviour (`Behaviour::counts`).
#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct BotStats {
    /// The netcode connection is established (now).
    pub connected: bool,
    /// It received the registry snapshot it asked for, then answered `Ready`.
    pub snapshot_received: bool,
    pub ready_sent: bool,
    /// The server refused it in the pre-game handshake: it disconnected itself.
    pub refused: Option<RefusalReason>,
    /// Its own player exists (replicated, predicted, with its input marker): it plays.
    pub in_game: bool,
    /// `ChunkData` messages received, and how many it acknowledged (always all of them, in
    /// the frame they arrived).
    pub chunks_received: u64,
    pub chunks_acked: u64,
    pub chunk_unloads: u64,
    /// The far view's `Tile` messages received, and how many it acknowledged (all of them, as
    /// for the chunks). None come unless the bot asks for a far view (`session.rs`).
    pub tiles_received: u64,
    pub tiles_acked: u64,
    /// The realms it was told it is in (ADR 0109), each answered in the frame it was told.
    pub realms_entered: u64,
    /// Every world message received.
    pub world_messages: u64,
}

/// The realm this bot was told it is in, until its far view follows: what still comes of the one left is not
/// acknowledged, the server having begun another count.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
struct AwaitedFar(Option<u32>);

/// The bot's protocol: pre-game answer, chunk acknowledgements, input.
pub struct BotPlugin;

impl Plugin for BotPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(crate::session::plugin)
            .init_resource::<BotStats>()
            .init_resource::<AwaitedFar>()
            .init_resource::<BotInput>()
            .init_resource::<Answers>()
            .init_resource::<MayRun>()
            .init_resource::<Placeable>()
            .add_systems(
                Update,
                (
                    follow_connection,
                    answer_pre_game,
                    read_world,
                    read_far.after(read_world),
                    drop_creatures,
                    follow_player,
                ),
            )
            .add_systems(
                Update,
                crate::behaviour::drive
                    .run_if(resource_exists::<crate::behaviour::Behaviour>)
                    .after(follow_player)
                    .after(read_world),
            )
            .add_systems(FixedPreUpdate, write_input.in_set(WriteMoveInput));
    }
}

/// One bot's app, finished: [`add_bot_plugins`]. No runner: the caller steps it with
/// `update` (one per tick).
pub fn bot_app() -> App {
    let mut app = App::new();
    add_bot_plugins(&mut app);
    app.finish();
    app.cleanup();
    app
}

/// What a bot's app runs: lightyear's client and the shared protocol, the simulation's clock
/// (no `Blocks`: the client never simulates its player's movement), the bot's systems. For a
/// caller that adds a plugin of its own first (the binary's `LogPlugin`), then finishes the
/// app.
pub fn add_bot_plugins(app: &mut App) {
    app.add_plugins((
        MinimalPlugins.build().disable::<ScheduleRunnerPlugin>(),
        NetClientPlugin,
        BotPlugin,
    ))
    // lightyear drives the tick (ADR 0002 amendment).
    .add_plugins(SimPlugin.build().disable::<LocalTickPlugin>());
}

/// How a bot authenticates to a server that uses the development netcode key: as the netcode
/// client `client_id`, so as the player of the identity `dev_client(client_id)`. Each bot of
/// a run needs its own id (a second link of one identity gets no player).
pub fn dev_authentication(server: SocketAddr, client_id: u64) -> Authentication {
    Authentication::Manual {
        server_addr: server,
        client_id,
        private_key: DEV_PRIVATE_KEY,
        protocol_id: PROTOCOL_ID,
    }
}

/// The transport components of a UDP link to `server`, from an ephemeral port of the same
/// address family.
pub fn udp_transport(server: SocketAddr) -> impl Bundle {
    let any = match server {
        SocketAddr::V4(_) => IpAddr::V4(Ipv4Addr::UNSPECIFIED),
        SocketAddr::V6(_) => IpAddr::V6(Ipv6Addr::UNSPECIFIED),
    };
    (
        UdpIo::default(),
        LocalAddr(SocketAddr::new(any, 0)),
        PeerAddr(server),
    )
}

/// Whether bots may connect to `server`: loopback, private IPv4 (10/8, 172.16/12,
/// 192.168/16), link-local, or IPv6 unique-local (fc00::/7) and link-local (fe80::/10). A load
/// test never targets a public address (INV-20; the same ranges as the server's own exposure
/// check, which this crate may not depend on).
pub fn is_local_address(server: SocketAddr) -> bool {
    match server.ip() {
        IpAddr::V4(ip) => ip.is_loopback() || ip.is_private() || ip.is_link_local(),
        IpAddr::V6(ip) => {
            let first = ip.segments()[0];
            ip.is_loopback() || (first & 0xfe00) == 0xfc00 || (first & 0xffc0) == 0xfe80
        }
    }
}

/// Spawns the bot's lightyear client on `transport` and starts connecting.
pub fn connect(world: &mut World, auth: Authentication, transport: impl Bundle) -> Result<Entity> {
    let netcode = NetcodeClient::new(auth, default())?;
    let entity = world
        .spawn((Client, ReplicationReceiver, netcode, transport))
        .id();
    world.trigger(Connect { entity });
    Ok(entity)
}

/// The `ChunkAck` (or `TileAck`) counts that acknowledge `received` messages: one per
/// `u16::MAX`, never a zero.
pub fn acks(received: u64) -> impl Iterator<Item = u16> {
    let mut left = received;
    std::iter::from_fn(move || {
        let count = u16::try_from(left).unwrap_or(u16::MAX);
        left -= u64::from(count);
        (count > 0).then_some(count)
    })
}

fn follow_connection(
    clients: Query<'_, '_, (), (With<Client>, With<Connected>)>,
    mut stats: ResMut<'_, BotStats>,
) {
    let connected = !clients.is_empty();
    if stats.connected != connected {
        stats.connected = connected;
    }
}

/// The server's content, read in the snapshot as the real client reads it.
fn content(announced: WireContentHash, snapshot: &RegistrySnapshot) -> Option<VerifiedContent> {
    verify_snapshot(
        ContentHash(announced.0),
        snapshot.decompressed_len,
        snapshot.payload.as_bytes(),
    )
    .inspect_err(|error| error!(%error, "the server's content is invalid: nothing to place"))
    .ok()
}

/// The first whole block of the server's content that a player may place, and that an item places.
fn placeable(registry: &BlockRegistry, items: &ItemRegistry) -> Option<BlockId> {
    let whole = BlockFlags::PLACEABLE
        .union(BlockFlags::SOLID)
        .union(BlockFlags::OPAQUE);
    let held = |id| {
        let name = (registry.block_type(id)).and_then(|block| registry.type_name(block));
        name.is_some_and(|name| item_placing(items, name).is_some())
    };
    let block = (registry.ids()).find(|&id| registry.is(id, whole) && held(id));
    if block.is_none() {
        warn!("no block of the server's content is whole and placeable: this bot places nothing");
    }
    block
}

/// The pre-game handshake as the real client plays it, so that each join costs the server
/// what a player's does: on `Announce`, `RequestSnapshot`; on the snapshot, `Ready` with the
/// announced hash (a bot has no content to check it against: it only notes that a snapshot
/// came, and reads in it the blocks its behaviour places). On `Refused` the bot
/// disconnects itself, as the real client does: the server cannot disconnect one client
/// (lightyear #1812), and a refused link left connected would hold a netcode slot no real client
/// holds.
fn answer_pre_game(
    mut clients: Query<
        '_,
        '_,
        (
            Entity,
            &mut MessageReceiver<PreGameToClient>,
            &mut MessageSender<PreGameToServer>,
        ),
    >,
    mut stats: ResMut<'_, BotStats>,
    mut behaviour: Option<ResMut<'_, Behaviour>>,
    mut block: ResMut<'_, Placeable>,
    mut announced: Local<'_, Option<WireContentHash>>,
    mut commands: Commands<'_, '_>,
) {
    for (client, mut receiver, mut sender) in &mut clients {
        for message in receiver.receive() {
            if stats.refused.is_some() {
                continue;
            }
            match message {
                PreGameToClient::Announce { content_hash, .. } => {
                    if announced.is_none() {
                        *announced = Some(content_hash);
                        sender.send::<PreGameChannel>(PreGameToServer::RequestSnapshot);
                    }
                }
                PreGameToClient::Snapshot(snapshot) => {
                    if let Some(content_hash) = *announced
                        && !stats.ready_sent
                    {
                        stats.snapshot_received = true;
                        if let Some(behaviour) = &mut behaviour
                            && behaviour.reads_content()
                            && let Some(content) = content(content_hash, &snapshot)
                        {
                            if behaviour.places() {
                                block.0 = placeable(content.registry(), content.items());
                            }
                            behaviour.learn(content.registry());
                            behaviour.stock_up(content.registry(), content.items(), block.0);
                        }
                        sender.send::<PreGameChannel>(PreGameToServer::Ready { content_hash });
                        stats.ready_sent = true;
                    }
                }
                // A bot asks for no file: it draws nothing.
                PreGameToClient::Manifest(_) | PreGameToClient::AssetPart { .. } => {}
                PreGameToClient::Refused(reason) => {
                    stats.refused = Some(reason);
                    commands.trigger(Disconnect { entity: client });
                }
            }
        }
    }
}

/// Reads every world message in the frame it arrives (lightyear drops unread ones in `Last`)
/// and acknowledges the chunks received, so that the server's in-flight window never leaks. The
/// answers are kept for the behaviour, which runs after. Told of another realm, it says so and forgets the chunks of the
/// one left that it has not acknowledged, as a client does: it keeps none of them.
fn read_world(
    mut clients: Query<
        '_,
        '_,
        (
            &mut MessageReceiver<WorldToClient>,
            &mut MessageSender<ClientIntent>,
        ),
    >,
    mut stats: ResMut<'_, BotStats>,
    mut awaited: ResMut<'_, AwaitedFar>,
    mut answers: ResMut<'_, Answers>,
    mut may_run: ResMut<'_, MayRun>,
) {
    answers.0.clear();
    for (mut receiver, mut sender) in &mut clients {
        // Those received, and those still to be acknowledged.
        let (mut chunks, mut owed) = (0_u64, 0_u64);
        for message in receiver.receive() {
            stats.world_messages += 1;
            match message {
                WorldToClient::ChunkData { .. } => {
                    chunks += 1;
                    owed += 1;
                }
                WorldToClient::ChunkUnload { .. } => stats.chunk_unloads += 1,
                WorldToClient::CommandNames { first, names } => {
                    if first {
                        may_run.0.clear();
                    }
                    let names = names.as_slice().iter().map(|name| name.as_str().to_owned());
                    may_run.0.extend(names);
                }
                WorldToClient::EnterRealm(EnterRealm { epoch, .. }) => {
                    owed = 0;
                    stats.realms_entered += 1;
                    awaited.0 = Some(epoch);
                    sender.send::<IntentChannel>(ClientIntent::RealmEntered { epoch });
                }
                other => answers.0.extend(Answer::of(other)),
            }
        }
        stats.chunks_received += chunks;
        for count in acks(owed) {
            sender.send::<IntentChannel>(ClientIntent::ChunkAck { count });
            stats.chunks_acked += u64::from(count);
        }
    }
}

/// Reads what is told of creatures, as a client does, and does nothing with it: what is left unread is told
/// of in the log at every frame.
fn drop_creatures(mut clients: Query<'_, '_, &mut MessageReceiver<CreaturesToClient>>) {
    for mut receiver in &mut clients {
        receiver.receive().for_each(drop);
    }
}

/// Acknowledges the far view's tiles in the frame they arrive, whoever asked for them: the
/// server's window is full otherwise, and its far view stops. Not those of a realm it has left.
fn read_far(
    mut clients: Query<
        '_,
        '_,
        (
            &mut MessageReceiver<FarToClient>,
            &mut MessageSender<ClientIntent>,
        ),
    >,
    mut awaited: ResMut<'_, AwaitedFar>,
    mut stats: ResMut<'_, BotStats>,
) {
    for (mut receiver, mut sender) in &mut clients {
        let mut tiles = 0_u64;
        for message in receiver.receive() {
            match message {
                FarToClient::Tile { .. } if awaited.0.is_none() => tiles += 1,
                FarToClient::EnterRealm { epoch } if awaited.0 == Some(epoch) => awaited.0 = None,
                _ => {}
            }
        }
        stats.tiles_received += tiles;
        for count in acks(tiles) {
            sender.send::<IntentChannel>(ClientIntent::TileAck { count });
            stats.tiles_acked += u64::from(count);
        }
    }
}

fn follow_player(
    players: Query<'_, '_, (), (With<Controlled>, With<Predicted>, With<LocalInputMarker>)>,
    mut stats: ResMut<'_, BotStats>,
) {
    let in_game = !players.is_empty();
    if stats.in_game != in_game {
        stats.in_game = in_game;
    }
}

/// The bot's input at every tick, on its own player.
fn write_input(
    input: Res<'_, BotInput>,
    mut players: Query<'_, '_, &mut MoveActionState, With<LocalInputMarker>>,
) {
    for mut action in &mut players {
        action.0 = MoveAction(input.0);
    }
}
