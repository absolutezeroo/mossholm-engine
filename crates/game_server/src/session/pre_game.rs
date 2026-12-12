//! The pre-game handshake on the server (ADR 0012, amendments of 2026-12-07 and 2026-12-12;
//! step N8-3 of `reports/Registry sync N8.md`). A connected link gets a [`LinkPhase`] and the
//! content hash (`Announce`); it may ask for the registry snapshot once (`RequestSnapshot`);
//! its `Ready` with the announced hash starts its join, which creates its player. Before
//! that, the link has no player, no chunk stream and no edit limiter: nothing is replicated
//! to it, no chunk is sent, and its intents are dropped and counted
//! (`intents::read_intents_without_player`, which keeps the view distance it asks for).
//!
//! Every pre-game message is read every frame, whatever the phase: lightyear 0.31.0 checks
//! no direction on receipt and warns once per frame for an unread message, so an out-of-turn
//! message costs a counter ([`PreGameViolations`]), never a log line per frame.
//!
// ponytail: no pre-game timeout, violation limit or refusal while stopping yet (step N8-4).

use bevy::prelude::*;
use game_content::{SnapshotError, build_snapshot};
use game_net::PreGameChannel;
use game_protocol::{
    PreGameToClient, PreGameToServer, RefusalReason, RegistrySnapshot, SnapshotPayload,
    WireContentHash,
};
use game_sim::{Blocks, Tick};
use game_voxel::{BlockRegistry, MAX_SNAPSHOT_COMPRESSED_LEN};
use lightyear::prelude::server::ClientOf;
use lightyear::prelude::{Connected, MessageReceiver, MessageSender, PeerId, RemoteId};

use super::identity::{self, HostLink, LinkIdentity};
use super::join::JoinContext;

/// The world's registry as clients receive it: its content hash and its snapshot, built once
/// at start-up (never per client: a send is a copy).
#[derive(Resource, Clone, Debug)]
pub struct ContentSnapshot {
    hash: WireContentHash,
    snapshot: RegistrySnapshot,
}

impl ContentSnapshot {
    /// What `Announce` carries and `Ready` must echo.
    pub fn hash(&self) -> WireContentHash {
        self.hash
    }

    /// What `Snapshot` carries.
    pub fn snapshot(&self) -> &RegistrySnapshot {
        &self.snapshot
    }
}

/// Inserts the world's block registry: [`Blocks`] and its [`ContentSnapshot`], together, so
/// what the server plays with and what its clients receive can never differ. Both binaries
/// and every test server call it. Fails when the snapshot does not build or does not check
/// (the registry past the snapshot's caps: the start stops).
pub fn insert_world_registry(app: &mut App, registry: BlockRegistry) -> Result<(), SnapshotError> {
    let built = build_snapshot(&registry)?;
    let len = built.compressed.len();
    // `build_snapshot` already checks this cap: never refused here.
    let payload =
        SnapshotPayload::try_from(built.compressed).map_err(|_| SnapshotError::TooLarge {
            what: "payload",
            len,
            max: MAX_SNAPSHOT_COMPRESSED_LEN,
        })?;
    app.insert_resource(ContentSnapshot {
        hash: WireContentHash(built.hash.0),
        snapshot: RegistrySnapshot {
            decompressed_len: built.preimage_len,
            payload,
        },
    })
    .insert_resource(Blocks(registry));
    Ok(())
}

/// Where a connected link stands in the handshake.
#[derive(Component, Clone, PartialEq, Eq, Debug)]
pub enum LinkPhase {
    /// Connected at `since`, no player yet: `Announce` sent once `announced`, the snapshot
    /// once `snapshot_sent`, and the latest view distance the client asked for (it asks when
    /// connected, before `Ready`), handed to the join.
    AwaitingContent {
        since: Tick,
        announced: bool,
        snapshot_sent: bool,
        view_request: Option<u8>,
    },
    /// `Ready` accepted: the join started (it may still be refused or loading).
    Ready,
    /// Refused for good: told the client, which disconnects itself (#1812); its pre-game
    /// messages are read and ignored.
    Refused(RefusalReason),
}

impl LinkPhase {
    /// Keeps `chunks` as the view distance to apply at spawn, while awaiting content. `false`
    /// in any other phase.
    pub(crate) fn request_view(&mut self, chunks: u8) -> bool {
        match self {
            Self::AwaitingContent { view_request, .. } => {
                *view_request = Some(chunks);
                true
            }
            Self::Ready | Self::Refused(_) => false,
        }
    }
}

/// Pre-game messages a link sent out of turn (a second `RequestSnapshot`, `Ready` twice,
/// anything after `Ready`). Counted only, at `debug`.
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct PreGameViolations(pub u32);

/// On `Connected` (netcode accepted the connect token): the link awaits content. Its player
/// waits for `Ready` ([`run_pre_game`]).
pub(crate) fn await_content(
    trigger: On<'_, '_, Add<Connected>>,
    links: Query<'_, '_, (), With<ClientOf>>,
    tick: Res<'_, Tick>,
    stopping: Option<Res<'_, crate::shutdown::Stopping>>,
    mut commands: Commands<'_, '_>,
) {
    // The server is closing: lightyear's `Stop` disconnects this link in the same frame. An
    // observer has no `run_if`: the same condition as the systems, called by hand.
    if !crate::shutdown::running(stopping) {
        return;
    }
    let link = trigger.entity;
    // A client-side `Connected` (host mode, never used here) has no `ClientOf`.
    if links.get(link).is_err() {
        return;
    }
    commands.entity(link).insert((
        LinkPhase::AwaitingContent {
            since: *tick,
            announced: false,
            snapshot_sent: false,
            view_request: None,
        },
        PreGameViolations::default(),
    ));
}

/// Every frame: announces the content to links that await it, answers `RequestSnapshot`
/// once, starts the join of a link whose `Ready` names the announced hash (refuses it
/// otherwise), and reads every other pre-game message, counting the out-of-turn ones.
/// Runs while stopping too (reading only: no join starts).
pub(crate) fn run_pre_game(
    mut links: Query<
        '_,
        '_,
        (
            Entity,
            &RemoteId,
            Has<HostLink>,
            &mut LinkPhase,
            &mut PreGameViolations,
            // lightyear inserts a receiver with the first message received: optional, or a
            // link that sent nothing yet would never be announced to.
            Option<&mut MessageReceiver<PreGameToServer>>,
            &mut MessageSender<PreGameToClient>,
        ),
        With<ClientOf>,
    >,
    mut unphased: Query<
        '_,
        '_,
        (Entity, &mut MessageReceiver<PreGameToServer>),
        (With<ClientOf>, Without<LinkPhase>),
    >,
    content: Option<Res<'_, ContentSnapshot>>,
    stopping: Option<Res<'_, crate::shutdown::Stopping>>,
    mut join: JoinContext<'_>,
    mut commands: Commands<'_, '_>,
    mut no_content_logged: Local<'_, bool>,
) {
    // Links not connected yet, or connected while stopping: nothing to answer.
    for (link, mut receiver) in &mut unphased {
        let dropped = receiver.receive().count();
        if dropped > 0 {
            debug!(
                ?link,
                dropped, "pre-game messages of a link with no phase dropped"
            );
        }
    }
    let running = crate::shutdown::running(stopping);
    let Some(content) = content else {
        if !*no_content_logged {
            // Never: both binaries insert it with the registry (`insert_world_registry`).
            error!("the server has no content snapshot: no client can join");
            *no_content_logged = true;
        }
        for (.., receiver, _) in &mut links {
            if let Some(mut receiver) = receiver {
                receiver.receive().for_each(drop);
            }
        }
        return;
    };
    for (link, remote, host, mut phase, mut violations, receiver, mut sender) in &mut links {
        if let LinkPhase::AwaitingContent { announced, .. } = &mut *phase
            && !*announced
        {
            sender.send::<PreGameChannel>(PreGameToClient::Announce {
                content_hash: content.hash,
            });
            *announced = true;
        }
        let Some(mut receiver) = receiver else {
            continue;
        };
        for message in receiver.receive() {
            if matches!(*phase, LinkPhase::Refused(_)) {
                continue;
            }
            match message {
                PreGameToServer::RequestSnapshot => match &mut *phase {
                    LinkPhase::AwaitingContent { snapshot_sent, .. } if !*snapshot_sent => {
                        sender.send::<PreGameChannel>(PreGameToClient::Snapshot(
                            content.snapshot.clone(),
                        ));
                        *snapshot_sent = true;
                    }
                    _ => violation(&mut violations, link, "a second snapshot request"),
                },
                PreGameToServer::Ready { content_hash } => {
                    let LinkPhase::AwaitingContent { view_request, .. } = *phase else {
                        violation(&mut violations, link, "`Ready` after `Ready`");
                        continue;
                    };
                    if content_hash != content.hash {
                        // Once per link: a link is refused once, then ignored.
                        info!(?link, "a client with other content is refused");
                        sender.send::<PreGameChannel>(PreGameToClient::Refused(
                            RefusalReason::HashMismatch,
                        ));
                        *phase = LinkPhase::Refused(RefusalReason::HashMismatch);
                        continue;
                    }
                    if !running {
                        continue;
                    }
                    *phase = LinkPhase::Ready;
                    begin_join(&mut join, &mut commands, link, remote.0, host, view_request);
                }
            }
        }
    }
}

fn violation(violations: &mut PreGameViolations, link: Entity, what: &str) {
    violations.0 = violations.0.saturating_add(1);
    // `debug` only: a `warn` per packet would be a log flood a client could drive.
    debug!(
        ?link,
        what,
        count = violations.0,
        "out-of-turn pre-game message"
    );
}

/// Resolves the link's identity ([`LinkIdentity`]: the host for a [`HostLink`], else a
/// development client; a link without one gets nothing) and starts its join (`join.rs`):
/// refused, done at once without a world database, else left to `advance_joins`, which loads
/// the identity's player and spawns it with the view distance asked before `Ready`.
///
/// Disconnection needs no code: the player is `ControlledBy` this link with
/// `Lifetime::SessionBased`, so lightyear despawns it when the link gets `Disconnected`.
fn begin_join(
    join: &mut JoinContext<'_>,
    commands: &mut Commands<'_, '_>,
    link: Entity,
    peer: PeerId,
    host: bool,
    view_request: Option<u8>,
) {
    let Some(identity) = identity::resolve(host, peer) else {
        // Not a netcode client: this server accepts no other kind of link, so this is never
        // reached today (netcode only inserts `PeerId::Netcode`).
        // ponytail: such a link stays connected without a player; disconnect it once a
        // single-client `Disconnect` is available (lightyear #1812, step X1).
        warn!("a link with no identity is ready: no player");
        return;
    };
    commands.entity(link).insert(LinkIdentity(identity.clone()));
    join.start(commands, link, peer, identity, view_request);
}
