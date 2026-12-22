//! The client's side of the pre-game handshake (ADR 0012, amendments of 2026-12-07 and
//! 2026-12-12) and its phases ([`ClientPhase`], steps N8-5 and N8-6).
//!
//! The client has no registry of its own: on `Announce` it requests the registry snapshot,
//! verifies it (`game_content::verify_snapshot`: sizes, bounded zstd, canonical encoding, the
//! announced BLAKE3 hash), then installs the **server's** registry as `Blocks`, resolves its
//! local appearance files against it ([`PackLooks`]: a block it has no file for keeps the
//! server's flags and shows the tinted missing texture), and answers `Ready`. Single player
//! does the same over its in-memory link. A snapshot that fails a check disconnects the client
//! with the reason, and nothing of it is used.
//!
//! `Blocks` exists only while [`ClientPhase::InGame`]: everything that reads it (the world's
//! messages, meshing, the camera, the edits, `game_sim`'s movement) runs only once installed,
//! and it is removed whenever the phase is not `InGame`.
//!
//! Every pre-game message is read every frame (lightyear warns once per frame for an unread
//! one). On `Refused`, and when the content does not arrive within
//! `ConnectionSettings::pre_game_timeout_ms`, the client disconnects itself: lightyear 0.31.0
//! cannot disconnect a single client from the server side (#1812).

use std::time::Duration;

use bevy::prelude::*;
use game_content::{ContentHash, verify_snapshot};
use game_net::PreGameChannel;
use game_protocol::{PreGameToClient, PreGameToServer, WireContentHash};
use game_sim::Blocks;
use lightyear::prelude::client::{Client, Connected, Connecting, Disconnect};
use lightyear::prelude::{MessageReceiver, MessageSender, MessageSystems};

use super::connection::ConnectionSettings;
use crate::app_state::AppState;
use crate::terrain::chunks::{Appearances, PackLooks};

/// Where the client stands with the server: a sub-state of [`AppState::Session`] (ADR 0028),
/// absent on the title screen.
#[derive(SubStates, Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
#[source(AppState = AppState::Session)]
pub enum ClientPhase {
    /// No connection, or the last one ended: no registry.
    #[default]
    Offline,
    /// netcode is connecting.
    Connecting,
    /// Connected: waiting for the server's `Announce`, nothing gameplay yet.
    AwaitingAnnounce,
    /// The snapshot is requested: waiting for it.
    LoadingContent,
    /// The server's registry is installed and `Ready` sent: the server creates the player.
    InGame,
}

/// The announced content hash once the snapshot is requested (only that snapshot is
/// accepted, once), and whether this connection's handshake failed (a snapshot refused, or
/// `Refused`): then nothing more is read from it until it ends.
#[derive(Resource, Clone, Copy, Debug, Default)]
struct RequestedSnapshot {
    hash: Option<WireContentHash>,
    failed: bool,
}

/// When the current pre-game ends for good: the client disconnects itself past it.
#[derive(Resource, Clone, Copy, Debug, Default)]
struct PreGameDeadline(Option<Duration>);

pub fn plugin(app: &mut App) {
    // After `app_state::plugin` (the source state must exist first).
    app.add_sub_state::<ClientPhase>()
        .init_resource::<RequestedSnapshot>()
        .init_resource::<PreGameDeadline>()
        .add_systems(
            PreUpdate,
            // Right after lightyear hands this frame's messages over, so the registry is
            // installed before this frame's `StateTransition` and fixed steps; the phase
            // follows from what is installed (chained: the insertion is applied in between).
            (
                answer_pre_game,
                // `ClientPhase` exists only in a session: reading an absent state panics.
                follow_phase.run_if(in_state(AppState::Session)),
            )
                .chain()
                .after(MessageSystems::Receive),
        )
        .add_systems(
            Update,
            leave_a_silent_server
                .run_if(in_pre_game)
                .in_set(crate::schedule::ClientSet::Session),
        );
    crate::session::reset_on_leave::<RequestedSnapshot>(app);
    crate::session::reset_on_leave::<PreGameDeadline>(app);
}

/// The phase, read from the connection, the request and the registry every frame (never set
/// by events that could race: the server's `Announce` often arrives in the frame the
/// connection does). The `pre_game_timeout_ms` deadline starts when the connection does and
/// covers the whole pre-game (announcement and snapshot).
#[expect(
    clippy::too_many_arguments,
    reason = "a Bevy system: each parameter is one resource or query it reads"
)]
fn follow_phase(
    clients: Query<'_, '_, (Has<Connected>, Has<Connecting>), With<Client>>,
    installed: Option<Res<'_, Blocks>>,
    phase: Res<'_, State<ClientPhase>>,
    settings: Res<'_, ConnectionSettings>,
    time: Res<'_, Time<Real>>,
    mut requested: ResMut<'_, RequestedSnapshot>,
    mut deadline: ResMut<'_, PreGameDeadline>,
    mut next: ResMut<'_, NextState<ClientPhase>>,
    mut commands: Commands<'_, '_>,
) {
    let (connected, connecting) = clients
        .iter()
        .fold((false, false), |(a, b), (c, d)| (a || c, b || d));
    let now = match (connected, installed.is_some(), requested.hash.is_some()) {
        (true, true, _) => ClientPhase::InGame,
        (true, false, true) => ClientPhase::LoadingContent,
        (true, false, false) => ClientPhase::AwaitingAnnounce,
        (false, ..) if connecting => ClientPhase::Connecting,
        (false, ..) => ClientPhase::Offline,
    };
    // `Blocks` exists only in game: a connection lost after an installation, before `InGame`,
    // must not leave it for the next connection (which would skip its handshake).
    if now != ClientPhase::InGame && installed.is_some() {
        commands.remove_resource::<Blocks>();
    }
    if !connected {
        *requested = RequestedSnapshot::default();
    }
    if *phase.get() == now {
        return;
    }
    let pre_game = matches!(
        now,
        ClientPhase::AwaitingAnnounce | ClientPhase::LoadingContent
    );
    deadline.0 = if pre_game {
        let timeout = Duration::from_millis(settings.pre_game_timeout_ms);
        Some(deadline.0.unwrap_or_else(|| time.elapsed() + timeout))
    } else {
        None
    };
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
    installed: Option<Res<'_, Blocks>>,
    looks: Option<Res<'_, PackLooks>>,
    mut requested: ResMut<'_, RequestedSnapshot>,
    mut appearances: ResMut<'_, Appearances>,
    mut commands: Commands<'_, '_>,
) {
    // Updated as this frame installs: a second `Announce` or `Snapshot` in the same frame is
    // out of turn.
    let mut installed = installed.is_some();
    for (client, mut receiver, mut sender, connected) in &mut clients {
        for message in receiver.receive() {
            // A failed handshake is over: what follows is read and ignored until the
            // disconnection ends this connection.
            if requested.failed {
                continue;
            }
            match message {
                PreGameToClient::Announce { content_hash } => {
                    if installed || !connected || requested.hash.is_some() {
                        debug!("an announcement out of turn ignored");
                        continue;
                    }
                    requested.hash = Some(content_hash);
                    sender.send::<PreGameChannel>(PreGameToServer::RequestSnapshot);
                }
                PreGameToClient::Snapshot(snapshot) => {
                    let Some(announced) = requested.hash.filter(|_| !installed && connected) else {
                        debug!("an unrequested registry snapshot ignored");
                        continue;
                    };
                    // Nothing of the snapshot is used before every check passed; its declared
                    // size only bounds the decompression inside `verify_snapshot`.
                    let verified = match verify_snapshot(
                        ContentHash(announced.0),
                        snapshot.decompressed_len,
                        snapshot.payload.as_bytes(),
                    ) {
                        Ok(verified) => verified,
                        Err(error) => {
                            error!(%error, "the server's registry snapshot is invalid: disconnecting");
                            crate::session::notify(
                                &mut commands,
                                format!("the server's content is invalid: {error}"),
                            );
                            requested.failed = true;
                            commands.trigger(Disconnect { entity: client });
                            continue;
                        }
                    };
                    let registry = verified.into_registry();
                    if let Some(looks) = looks.as_ref() {
                        let resolved = looks.0.resolve(&registry);
                        if !resolved.missing.is_empty() {
                            // One line, whatever the server sends (up to 65,536 names).
                            let first: Vec<&str> = resolved
                                .missing
                                .iter()
                                .take(8)
                                .map(String::as_str)
                                .collect();
                            warn!(
                                count = resolved.missing.len(),
                                first = ?first,
                                "blocks without a local appearance: drawn with the missing texture"
                            );
                        }
                        *appearances = Appearances::new(resolved.blocks);
                    }
                    info!(
                        blocks = registry.len(),
                        "the server's block registry is installed"
                    );
                    commands.insert_resource(Blocks(registry));
                    installed = true;
                    sender.send::<PreGameChannel>(PreGameToServer::Ready {
                        content_hash: announced,
                    });
                }
                PreGameToClient::Refused(reason) => {
                    error!(?reason, "the server refused this client: disconnecting");
                    crate::session::notify(
                        &mut commands,
                        format!("the server refused this client ({reason:?})"),
                    );
                    requested.failed = true;
                    commands.trigger(Disconnect { entity: client });
                }
            }
        }
    }
}

/// Waiting for the server's content: its announcement or its snapshot.
fn in_pre_game(phase: Option<Res<'_, State<ClientPhase>>>) -> bool {
    phase.is_some_and(|phase| {
        matches!(
            phase.get(),
            ClientPhase::AwaitingAnnounce | ClientPhase::LoadingContent
        )
    })
}

/// A server whose content never comes (another game, a stuck server): the client gives up at
/// the deadline instead of waiting forever.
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
    error!("the server's content did not arrive in time: disconnecting");
    crate::session::notify(
        &mut commands,
        "the server's content did not arrive in time".to_owned(),
    );
    deadline.0 = None;
    for client in &clients {
        commands.trigger(Disconnect { entity: client });
    }
}
