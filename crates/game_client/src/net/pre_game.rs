//! The client's side of the pre-game handshake (ADR 0012, amendments of 2026-12-07 and
//! 2026-12-12) and its phases ([`ClientPhase`], step N8-5).
//!
//! The registry the client plays with is not a resource until the handshake installs it:
//! [`LocalRegistry`] holds the one the app was built with, and `Blocks` exists only while
//! [`ClientPhase::InGame`]. Everything that reads `Blocks` (the world's messages, meshing, the
//! camera, the edits, `game_sim`'s movement) runs only once it is installed, and it is removed
//! when the client leaves the game.
//!
//! For now the **transitional shim** the 2026-12-07 amendment allows: on `Announce`, the
//! client installs its local registry (its pack's, or in single player the world's) and
//! answers `Ready` with that registry's hash; the server refuses it if that differs. Step N8-6
//! replaces it: the client requests the snapshot, verifies it and installs the server's
//! registry.
//!
//! Every pre-game message is read every frame (lightyear warns once per frame for an unread
//! one). On `Refused`, and when the server says nothing within
//! `ConnectionSettings::pre_game_timeout_ms`, the client disconnects itself: lightyear 0.31.0
//! cannot disconnect a single client from the server side (#1812).

use std::time::Duration;

use bevy::prelude::*;
use bevy::state::app::StatesPlugin;
use game_net::PreGameChannel;
use game_protocol::{PreGameToClient, PreGameToServer, WireContentHash};
use game_sim::Blocks;
use game_voxel::BlockRegistry;
use lightyear::prelude::client::{Client, Connected, Connecting, Disconnect};
use lightyear::prelude::{MessageReceiver, MessageSender, MessageSystems};

use super::connection::ConnectionSettings;

/// Where the client stands with the server.
#[derive(States, Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum ClientPhase {
    /// No connection, or the last one ended: no registry.
    #[default]
    Offline,
    /// netcode is connecting.
    Connecting,
    /// Connected: waiting for the server's `Announce`, nothing gameplay yet.
    AwaitingAnnounce,
    /// The registry is installed and `Ready` sent: the server creates the player.
    InGame,
}

/// The registry this client was built with, installed as `Blocks` by the handshake: the
/// local pack's, or in single player the world's (step N8-6 replaces it by the server's
/// verified snapshot in network play).
#[derive(Resource, Clone, Debug)]
pub struct LocalRegistry(pub BlockRegistry);

/// When the current pre-game ends for good: the client disconnects itself past it.
#[derive(Resource, Clone, Copy, Debug, Default)]
struct PreGameDeadline(Option<Duration>);

pub fn plugin(app: &mut App) {
    // `DefaultPlugins` has it; a headless app (`MinimalPlugins`) does not.
    if !app.is_plugin_added::<StatesPlugin>() {
        app.add_plugins(StatesPlugin);
    }
    app.init_state::<ClientPhase>()
        .init_resource::<PreGameDeadline>()
        .add_systems(
            PreUpdate,
            // Right after lightyear hands this frame's messages over, so the registry is
            // installed before this frame's `StateTransition` and fixed steps; the phase
            // follows from what is installed (chained: the insertion is applied in between).
            (answer_pre_game, follow_phase)
                .chain()
                .after(MessageSystems::Receive),
        )
        .add_systems(
            Update,
            leave_a_silent_server.run_if(in_state(ClientPhase::AwaitingAnnounce)),
        );
}

/// The phase, read from the connection and the registry every frame (never set by events
/// that could race: the server's `Announce` often arrives in the frame the connection does).
/// Entering [`ClientPhase::AwaitingAnnounce`] starts the `pre_game_timeout_ms` deadline.
fn follow_phase(
    clients: Query<'_, '_, (Has<Connected>, Has<Connecting>), With<Client>>,
    installed: Option<Res<'_, Blocks>>,
    phase: Res<'_, State<ClientPhase>>,
    settings: Res<'_, ConnectionSettings>,
    time: Res<'_, Time<Real>>,
    mut deadline: ResMut<'_, PreGameDeadline>,
    mut next: ResMut<'_, NextState<ClientPhase>>,
    mut commands: Commands<'_, '_>,
) {
    let (connected, connecting) = clients
        .iter()
        .fold((false, false), |(a, b), (c, d)| (a || c, b || d));
    let now = match (connected, installed.is_some()) {
        (true, true) => ClientPhase::InGame,
        (true, false) => ClientPhase::AwaitingAnnounce,
        (false, _) if connecting => ClientPhase::Connecting,
        (false, _) => ClientPhase::Offline,
    };
    // `Blocks` exists only in game: a connection lost after an `Announce` was read, before
    // `InGame`, must not leave it for the next connection (which would skip its handshake).
    if now != ClientPhase::InGame && installed.is_some() {
        commands.remove_resource::<Blocks>();
    }
    if *phase.get() == now {
        return;
    }
    deadline.0 = (now == ClientPhase::AwaitingAnnounce)
        .then(|| time.elapsed() + Duration::from_millis(settings.pre_game_timeout_ms));
    next.set(now);
}

/// Answers the server's pre-game messages (see the module documentation).
fn answer_pre_game(
    mut clients: Query<
        '_,
        '_,
        (
            Entity,
            &mut MessageReceiver<PreGameToClient>,
            &mut MessageSender<PreGameToServer>,
            Has<Connected>,
        ),
        With<Client>,
    >,
    local: Option<Res<'_, LocalRegistry>>,
    installed: Option<Res<'_, Blocks>>,
    mut commands: Commands<'_, '_>,
) {
    // Updated as this frame installs: a second `Announce` in the same frame is out of turn.
    let mut installed = installed.is_some();
    for (client, mut receiver, mut sender, connected) in &mut clients {
        for message in receiver.receive() {
            match message {
                PreGameToClient::Announce { content_hash } => {
                    if installed || !connected {
                        debug!("an announcement out of turn ignored");
                        continue;
                    }
                    let Some(local) = local.as_ref() else {
                        // Never: `build_app` and the test harnesses insert it.
                        error!("no block registry to answer the server's content with");
                        continue;
                    };
                    let hash = WireContentHash(game_content::content_hash(&local.0).0);
                    if hash != content_hash {
                        warn!(
                            "this client's blocks differ from the server's: the server will \
                             refuse it (until the registry snapshot, step N8-6)"
                        );
                    }
                    commands.insert_resource(Blocks(local.0.clone()));
                    installed = true;
                    sender.send::<PreGameChannel>(PreGameToServer::Ready { content_hash: hash });
                }
                PreGameToClient::Snapshot(_) => {
                    // Never requested by the shim.
                    debug!("unrequested registry snapshot ignored");
                }
                PreGameToClient::Refused(reason) => {
                    error!(?reason, "the server refused this client: disconnecting");
                    commands.trigger(Disconnect { entity: client });
                }
            }
        }
    }
}

/// A server that never announces its content (another game, a stuck server): the client
/// gives up at the deadline instead of waiting forever.
fn leave_a_silent_server(
    clients: Query<'_, '_, Entity, (With<Client>, With<Connected>)>,
    time: Res<'_, Time<Real>>,
    mut deadline: ResMut<'_, PreGameDeadline>,
    mut commands: Commands<'_, '_>,
) {
    let Some(at) = deadline.0 else {
        return;
    };
    if time.elapsed() < at {
        return;
    }
    error!("the server did not announce its content in time: disconnecting");
    deadline.0 = None;
    for client in &clients {
        commands.trigger(Disconnect { entity: client });
    }
}
