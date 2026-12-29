//! What a test asks of its server and client: the options, and the pre-game part a client plays.

use bevy::prelude::*;
use game_content::recipes::RecipeTable;
use game_net::PreGameChannel;
use game_protocol::{PreGameToClient, PreGameToServer, WireContentHash};
use game_server::{
    DefaultRoleFlight, FarLimits, Interest, StreamingLimits, TileGenerator, WorldLimits,
};
use lightyear::prelude::{MessageReceiver, MessageSender};

/// The server's settings of a test, and how its client acknowledges chunks.
pub(crate) struct NetOptions {
    pub(crate) limits: StreamingLimits,
    pub(crate) world: WorldLimits,
    /// The default role's flight (`allow_flight`, `max_fly_speed`), as `add_server_plugins`
    /// applies it.
    pub(crate) flight: DefaultRoleFlight,
    /// The world allows cheats (its `world.ron`, as `insert_world_rules` applies it): flying
    /// is one, so nobody flies without it.
    pub(crate) allow_cheats: bool,
    /// The server-side link is marked [`HostLink`](game_server::HostLink), as the `game` binary
    /// marks its own.
    pub(crate) host_link: bool,
    /// How long a join may wait, set before the client connects.
    pub(crate) join: game_server::JoinLimits,
    /// The client acknowledges every chunk it receives, as the real client does.
    pub(crate) auto_ack: bool,
    /// The client's netcode id: its identity is `dev_client(client_id)`.
    pub(crate) client_id: u64,
    /// How the client answers the server's content announcement.
    pub(crate) handshake: Handshake,
    /// The client connects with a connect token carrying this user data, instead
    /// of building its own from the key.
    pub(crate) user_data: Option<[u8; 256]>,
    /// The client connects with this connect token as it is (one the host's token service
    /// handed out); it wins over `user_data` and `client_id`.
    pub(crate) token: Option<lightyear::netcode::ConnectToken>,
    /// The server resolves LAN guests from their token's user data, as the `game` binary's
    /// integrated server does (`LanIdentities`).
    pub(crate) lan_identities: bool,
    /// The far view's settings (ADR 0046).
    pub(crate) far: FarLimits,
    /// The far view's tile builds; `None`: the world's generator (seed 7), as the binaries
    /// build it.
    pub(crate) tiles: Option<TileGenerator>,
    /// The server has its packs' files to send, as the binaries do.
    pub(crate) served_files: bool,
    /// The blocks that hold stacks, open a screen or move stacks do so, as in the binaries. The harness has none of the
    /// content's rules otherwise: a use of a chest is accepted and opens nothing.
    pub(crate) container_rules: bool,
    /// The recipes of the world, in place of the shipped packs'.
    pub(crate) recipes: Option<RecipeTable>,
}

/// How the test client answers the server's `Announce`.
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
            if let PreGameToClient::Announce { content_hash, .. } = message {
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
            served_files: false,
            container_rules: false,
            recipes: None,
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
