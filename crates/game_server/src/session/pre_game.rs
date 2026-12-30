//! The pre-game handshake on the server (ADR 0012, amendments of 2026-12-07 and 2026-12-12;
//! step N8-3 of `reports/Registry sync N8.md`). A connected link gets a [`LinkPhase`] and the
//! content hash (`Announce`); it may ask for the registry snapshot once (`RequestSnapshot`);
//! its `Ready` with the announced hash starts its join, which creates its player. Before
//! that, the link has no player, no chunk stream and no edit limiter: nothing is replicated
//! to it, no chunk is sent, and its intents are dropped and counted
//! (`intents::read_intents_without_player`, which keeps the view distance it asks for).
//!
//! When the server has files to send (`assets.rs`), `Announce` names the hash of their list,
//! and a link awaiting content may ask once for the list (`RequestManifest`) and once for files
//! of it (`RequestAssets`); the time it has to be ready grows with what it asked.
//!
//! Every pre-game message is read every frame, whatever the phase: lightyear 0.31.0 checks
//! no direction on receipt and warns once per frame for an unread message, so an out-of-turn
//! message costs a counter ([`PreGameViolations`]), never a log line per frame.
//!
//! Refusals: a link still awaiting content past `pre_game_timeout_ms`
//! (`Timeout`), one reaching `pre_game_violation_limit` violations (`Violation`, in any phase:
//! messages out of turn, messages no honest client sends (`game_net::LinkFaults`), and floods
//! (`lan::limit_connected_links`, `intents`)), a `Ready` while the server stops (`Stopping`) or
//! naming another content (`HashMismatch`), a link cut off for what it never confirmed
//! ([`ChunkStream::cut_off`], `Timeout`), and a login refused after its `Ready`
//! (`join::JoinRefusal::reason`), at once or once its player's load answered
//! (`join::advance_joins`). A refused link is told why and **quarantined** (`Refusal::refuse` and
//! [`despawn_players_of_quarantined_links`]): its join given up, its player (if any) despawned and
//! saved, its edit limiter, chunk stream and replication taken away, its later messages read
//! and ignored. The client disconnects itself on `Refused`; the server cannot disconnect one
//! client on lightyear 0.31.0 (#1812), so the quarantine, not the disconnection, is
//! the rule.

use std::net::IpAddr;

use bevy::prelude::*;
use game_content::{
    bodies::PackBodies,
    gauges::PackGauges,
    items::ItemRegistry,
    modes::ModeTable,
    recipes::RecipeTable,
    skies::PackSkies,
    snapshot::{SnapshotError, build_snapshot},
};
use game_net::{LinkFaults, PreGameChannel, UnconfirmedBytes};
use game_protocol::{
    BoundedText, MAX_PACK_ID_BYTES, MAX_WORLD_PACKS, PreGameToClient, PreGameToServer,
    RefusalReason, RegistrySnapshot, SnapshotPayload, WireContentHash, WorldPackIds,
};
use game_sim::{Blocks, Bodies, GameModes, GaugeNames, Gauges, Items, Recipes, Skies, Tick};
use game_voxel::{BlockRegistry, registry::MAX_SNAPSHOT_COMPRESSED_LEN};
use lightyear::prelude::server::{ClientOf, TokenUserData};
use lightyear::prelude::{
    Connected, ControlledBy, MessageReceiver, MessageSender, PeerAddr, PeerId, RemoteId,
    ReplicationSender,
};

use super::assets::{AssetDownload, ServedAssets};
use super::identity::{self, Guest, HostLink, LanIdentities, LinkIdentity};
use super::join::{JoinContext, JoinLimits, JoinRefusal, Joining, SessionPlayer};
use crate::edit::EditLimiter;
use crate::gauges::GaugeRules;
use crate::screens::PackScreens;
use crate::streaming::ChunkStream;

/// Default of `pre_game_timeout_ms` in `server.ron`: how long a connected client may take to
/// answer `Ready` (a snapshot of a few KiB, verified; the cache read later).
pub const DEFAULT_PRE_GAME_TIMEOUT_MS: u32 = 30_000;
/// Range of `pre_game_timeout_ms`.
pub const PRE_GAME_TIMEOUT_MS_RANGE: std::ops::RangeInclusive<u32> = 1_000..=300_000;
/// Default of `pre_game_violation_limit` in `server.ron`: a link is refused at its N-th
/// violation ([`PreGameViolations`]; 3 are tolerated by default). An honest client has none.
pub const DEFAULT_PRE_GAME_VIOLATION_LIMIT: u32 = 4;
/// Range of `pre_game_violation_limit`.
pub const PRE_GAME_VIOLATION_LIMIT_RANGE: std::ops::RangeInclusive<u32> = 1..=64;

/// The world's registry as clients receive it: its content hash and its snapshot, built once
/// at start-up (never per client: a send is a copy).
#[derive(Resource, Clone, Debug)]
pub struct ContentSnapshot {
    hash: WireContentHash,
    packs: WorldPackIds,
    snapshot: RegistrySnapshot,
}

impl ContentSnapshot {
    /// What `Announce` carries and `Ready` must echo.
    pub fn hash(&self) -> WireContentHash {
        self.hash
    }

    /// The packs `Announce` names.
    pub fn packs(&self) -> &WorldPackIds {
        &self.packs
    }

    /// What `Snapshot` carries.
    pub fn snapshot(&self) -> &RegistrySnapshot {
        &self.snapshot
    }
}

/// Why the content of a world cannot be served.
#[derive(Clone, PartialEq, Eq, Debug, thiserror::Error)]
pub enum WorldContentError {
    #[error(transparent)]
    Snapshot(#[from] SnapshotError),
    #[error(transparent)]
    Body(#[from] game_sim::PackBodyErrors),
    #[error("a world plays with at most {MAX_WORLD_PACKS} packs, not {0}")]
    TooManyPacks(usize),
    #[error("the pack id `{0}` is longer than {MAX_PACK_ID_BYTES} bytes")]
    LongPackId(String),
}

/// `packs` as clients are told of them.
fn told(packs: &[String]) -> Result<WorldPackIds, WorldContentError> {
    let ids = packs
        .iter()
        .map(|id| BoundedText::new(id).ok_or_else(|| WorldContentError::LongPackId(id.clone())))
        .collect::<Result<Vec<_>, _>>()?;
    WorldPackIds::new(ids).ok_or(WorldContentError::TooManyPacks(packs.len()))
}

/// Inserts the world's content: [`Blocks`], [`Items`], [`Bodies`], [`PackScreens`], the
/// skies ([`Skies`]), the gauges ([`GaugeNames`], [`GaugeRules`]), the recipes ([`Recipes`]), the
/// modes ([`GameModes`]) and their [`ContentSnapshot`], together, so what the server plays with and what its clients receive can never differ. `packs`:
/// the ids of the packs all this comes from. Both
/// binaries and every test server call it. Fails when the snapshot does not build or does not
/// check (content past the snapshot's caps), a body cannot be, or the packs cannot be told: the
/// start stops.
pub fn insert_world_registry(
    app: &mut App,
    registry: BlockRegistry,
    items: ItemRegistry,
    pack_bodies: &PackBodies,
    screens: PackScreens,
    skies: PackSkies,
    gauges: &PackGauges,
    recipes: RecipeTable,
    modes: ModeTable,
    packs: &[String],
) -> Result<(), WorldContentError> {
    let packs = told(packs)?;
    let bodies = Bodies::of_packs(pack_bodies)?;
    let built = build_snapshot(
        &registry,
        &items,
        pack_bodies,
        &screens.defs,
        &skies,
        &gauges.table(),
        &recipes,
        &modes,
    )?;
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
        packs,
        snapshot: RegistrySnapshot {
            decompressed_len: built.preimage_len,
            payload,
        },
    })
    .insert_resource(crate::world::WorldBlocks(crate::world::SavedBlocks::of(
        std::sync::Arc::new(registry.clone()),
    )))
    .insert_resource(Blocks(registry))
    .insert_resource(Items(items))
    .insert_resource(screens)
    .insert_resource(Skies(skies))
    .insert_resource(GaugeNames(gauges.table()))
    .insert_resource(GaugeRules(Gauges::new(gauges)))
    .insert_resource(Recipes(recipes))
    .insert_resource(GameModes(modes))
    .insert_resource(bodies);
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
    /// `Ready` accepted: the join started (its player may still be loading).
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

/// What a link did that no honest client does: pre-game messages out of turn (a second
/// `RequestSnapshot`, `Ready` twice, anything after `Ready`), messages nobody can read or that
/// only the server sends (`game_net::LinkFaults`), each second past its packet budget (`lan`),
/// each frame past its intents (`intents`). Counted at `debug`; at `pre_game_violation_limit`
/// `run_pre_game` refuses the link.
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct PreGameViolations(pub u32);

impl PreGameViolations {
    pub(crate) fn add(&mut self, count: u32) {
        self.0 = self.0.saturating_add(count);
    }
}

/// On `Connected` (netcode accepted the connect token): the link awaits content. Its player
/// waits for `Ready` ([`run_pre_game`]).
pub(crate) fn await_content(
    trigger: On<'_, '_, Add<Connected>>,
    links: Query<'_, '_, (), With<ClientOf>>,
    tick: Res<'_, Tick>,
    stopping: Option<Res<'_, crate::schedule::Stopping>>,
    mut commands: Commands<'_, '_>,
) {
    // The server is closing: lightyear's `Stop` disconnects this link in the same frame. An
    // observer has no `run_if`: the same condition as the systems, called by hand.
    if !crate::schedule::running(stopping) {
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
        AssetDownload::default(),
        UnconfirmedBytes::default(),
    ));
}

/// Every frame: announces the content to links that await it, answers `RequestSnapshot`
/// once, starts the join of a link whose `Ready` names the announced hash (refuses it
/// otherwise), and reads every other pre-game message, counting the out-of-turn ones. Refuses
/// the links at `pre_game_violation_limit`, whatever their violations are, and those cut off
/// ([`ChunkStream::cut_off`]): they leave the server the way every refused link does, their
/// client told, instead of holding their view of the world for as long as they stay.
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
            &mut LinkFaults,
            // lightyear inserts a receiver with the first message received: optional, or a
            // link that sent nothing yet would never be announced to.
            Option<&mut MessageReceiver<PreGameToServer>>,
            &mut MessageSender<PreGameToClient>,
            // What the link's connect token carries: a LAN guest's device.
            Option<&TokenUserData>,
            Option<&ChunkStream>,
            Option<&PeerAddr>,
            Option<&mut AssetDownload>,
        ),
        With<ClientOf>,
    >,
    served: Option<Res<'_, ServedAssets>>,
    lan_identities: Option<Res<'_, LanIdentities>>,
    mut unphased: Query<
        '_,
        '_,
        (Entity, &mut MessageReceiver<PreGameToServer>),
        (With<ClientOf>, Without<LinkPhase>),
    >,
    content: Option<Res<'_, ContentSnapshot>>,
    stopping: Option<Res<'_, crate::schedule::Stopping>>,
    limits: Res<'_, JoinLimits>,
    tick: Res<'_, Tick>,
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
    let running = crate::schedule::running(stopping);
    let Some(content) = content else {
        if !*no_content_logged {
            // Never: both binaries insert it with the registry (`insert_world_registry`).
            error!("the server has no content snapshot: no client can join");
            *no_content_logged = true;
        }
        for (.., receiver, _, _, _, _, _) in &mut links {
            if let Some(mut receiver) = receiver {
                receiver.receive().for_each(drop);
            }
        }
        return;
    };
    for (
        link,
        remote,
        host,
        mut phase,
        mut violations,
        mut faults,
        receiver,
        mut sender,
        user_data,
        stream,
        peer,
        mut download,
    ) in &mut links
    {
        if let LinkPhase::AwaitingContent { announced, .. } = &mut *phase
            && !*announced
        {
            sender.send::<PreGameChannel>(PreGameToClient::Announce {
                content_hash: content.hash,
                packs: content.packs.clone(),
                assets: served.as_deref().map(ServedAssets::hash),
            });
            *announced = true;
        }
        let allowed = (download.as_deref()).map_or(0, AssetDownload::ticks_allowed);
        if let LinkPhase::AwaitingContent { since, .. } = *phase
            && tick.0.wrapping_sub(since.0) >= limits.pre_game_timeout_ticks.saturating_add(allowed)
        {
            let mut refusal = Refusal {
                link,
                phase: &mut phase,
                sender: &mut sender,
            };
            refusal.refuse(RefusalReason::Timeout, &mut commands);
        }
        if stream.is_some_and(ChunkStream::cut_off) && !matches!(*phase, LinkPhase::Refused(_)) {
            let mut refusal = Refusal {
                link,
                phase: &mut phase,
                sender: &mut sender,
            };
            refusal.refuse(RefusalReason::Timeout, &mut commands);
        }
        // Before its messages, and without any: most violations are not pre-game messages.
        let faults = faults.take();
        if !matches!(*phase, LinkPhase::Refused(_)) {
            if faults > 0 {
                violations.add(faults);
                debug!(
                    ?link,
                    faults,
                    count = violations.0,
                    "messages no client sends"
                );
            }
            if violations.0 >= limits.pre_game_violation_limit {
                let mut refusal = Refusal {
                    link,
                    phase: &mut phase,
                    sender: &mut sender,
                };
                refusal.refuse(RefusalReason::Violation, &mut commands);
            }
        }
        let Some(mut receiver) = receiver else {
            continue;
        };
        for message in receiver.receive() {
            if matches!(*phase, LinkPhase::Refused(_)) {
                continue;
            }
            let mut refusal = Refusal {
                link,
                phase: &mut phase,
                sender: &mut sender,
            };
            match message {
                PreGameToServer::RequestSnapshot => match &mut **refusal.phase {
                    LinkPhase::AwaitingContent { snapshot_sent, .. } if !*snapshot_sent => {
                        refusal
                            .sender
                            .send::<PreGameChannel>(PreGameToClient::Snapshot(
                                content.snapshot.clone(),
                            ));
                        *snapshot_sent = true;
                    }
                    _ => violation(&mut violations, link, "a second snapshot request"),
                },
                PreGameToServer::RequestManifest => {
                    match (served.as_deref(), download.as_deref_mut()) {
                        (Some(served), Some(download))
                            if matches!(**refusal.phase, LinkPhase::AwaitingContent { .. })
                                && !download.manifest_sent =>
                        {
                            refusal
                                .sender
                                .send::<PreGameChannel>(PreGameToClient::Manifest(
                                    served.manifest().clone(),
                                ));
                            download.manifest_sent = true;
                        }
                        _ => violation(&mut violations, link, "a list of files not owed"),
                    }
                }
                PreGameToServer::RequestAssets(set) => {
                    let taken = matches!(**refusal.phase, LinkPhase::AwaitingContent { .. })
                        && match (served.as_deref(), download.as_deref_mut()) {
                            (Some(served), Some(download)) => download.ask(&set, served),
                            _ => false,
                        };
                    if !taken {
                        violation(&mut violations, link, "a request for files not owed");
                    }
                }
                PreGameToServer::Ready { content_hash } => {
                    match on_ready(refusal.phase, content_hash, content.hash, running) {
                        ReadyOutcome::Join { view_request } => {
                            let guest =
                                if lan_identities.is_some() {
                                    Guest::LanDevice(user_data.and_then(|data| {
                                        game_protocol::device_from_user_data(&data.0)
                                    }))
                                } else {
                                    Guest::DevClient
                                };
                            match identity::resolve(host, remote.0, guest) {
                                Some(identity) => {
                                    **refusal.phase = LinkPhase::Ready;
                                    commands.entity(link).remove::<AssetDownload>();
                                    let begun = begin_join(
                                        &mut join,
                                        &mut commands,
                                        link,
                                        remote.0,
                                        identity,
                                        view_request,
                                        counted_address(host, peer),
                                    );
                                    if let Err(refused) = begun {
                                        refusal.refuse(refused.reason(), &mut commands);
                                    }
                                }
                                // A LAN guest whose token names no device (never minted by
                                // the host's service), or a peer that is not a netcode client:
                                // told why, so it does not wait for ever.
                                None => refusal.refuse(RefusalReason::NoIdentity, &mut commands),
                            }
                        }
                        ReadyOutcome::Refuse(reason) => {
                            refusal.refuse(reason, &mut commands);
                        }
                        ReadyOutcome::OutOfTurn => {
                            violation(&mut violations, link, "`Ready` after `Ready`");
                        }
                    }
                }
            }
            if violations.0 >= limits.pre_game_violation_limit
                && !matches!(**refusal.phase, LinkPhase::Refused(_))
            {
                refusal.refuse(RefusalReason::Violation, &mut commands);
            }
        }
    }
}

/// One link being refused: its phase and its sender.
pub(super) struct Refusal<'a, 'p, 's> {
    pub(super) link: Entity,
    pub(super) phase: &'p mut Mut<'a, LinkPhase>,
    pub(super) sender: &'s mut Mut<'a, MessageSender<PreGameToClient>>,
}

impl Refusal<'_, '_, '_> {
    /// Refuses the link for `reason` and quarantines it: told why (`Refused`), its join given
    /// up, its edits (waiting and limiter), chunk stream and replication removed; its player is despawned by
    /// [`despawn_players_of_quarantined_links`] (its leave save rides this tick). Its later
    /// pre-game messages are read and ignored, its intents dropped
    /// (`read_intents_without_player`). Once per link: one `info`.
    ///
    // ponytail: the server never disconnects the link (lightyear 0.31.0 has no server-side
    // `Disconnect`, #1812): the client disconnects itself on `Refused`, and a modified one keeps
    // a quarantined link (and a `max_players` place) until it leaves. Once lightyear can, disconnect it
    // a few ticks later, once `Refused` went out: a `Disconnect` in this frame would drop the
    // link before its `Refused` is sent, and the client would never know why.
    pub(super) fn refuse(&mut self, reason: RefusalReason, commands: &mut Commands<'_, '_>) {
        let link = self.link;
        info!(?link, ?reason, "a client is refused");
        self.sender
            .send::<PreGameChannel>(PreGameToClient::Refused(reason));
        **self.phase = LinkPhase::Refused(reason);
        commands.entity(link).remove::<(
            AssetDownload,
            Joining,
            EditLimiter,
            crate::edit::HeldEdits,
            ChunkStream,
            crate::far::TileStream,
            ReplicationSender,
            crate::commands::Rights,
            crate::commands::StoredRights,
            crate::commands::SessionGrants,
        )>();
    }
}

/// Every frame, after [`run_pre_game`]'s commands: despawns the player of every refused link,
/// whenever it was created (a join without a world database spawns its player in the same
/// frame as the `Ready`, through commands the refusal could not see). The leave save rides the
/// tick (`saves::save_on_leave`), the session ends (`join::end_session`): the client may come back
/// on another link. At most `max_players` players: constant work.
pub(crate) fn despawn_players_of_quarantined_links(
    players: Query<'_, '_, (Entity, &ControlledBy), With<SessionPlayer>>,
    links: Query<'_, '_, &LinkPhase>,
    mut commands: Commands<'_, '_>,
) {
    for (player, owner) in &players {
        if matches!(links.get(owner.owner), Ok(LinkPhase::Refused(_))) {
            commands.entity(player).despawn();
        }
    }
}

/// What a `Ready` naming `hash` leads to, for a link in `phase`, the server announcing
/// `announced` and `running` or stopping.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum ReadyOutcome {
    /// Start the join, with the view distance the client asked for before.
    Join {
        view_request: Option<u8>,
    },
    Refuse(RefusalReason),
    /// Not awaiting content (already `Ready`): a violation.
    OutOfTurn,
}

/// The decision on a `Ready` (pure): only while awaiting content; another hash is refused
/// before the server's state is looked at, then a stopping server refuses every join.
fn on_ready(
    phase: &LinkPhase,
    hash: WireContentHash,
    announced: WireContentHash,
    running: bool,
) -> ReadyOutcome {
    let LinkPhase::AwaitingContent { view_request, .. } = *phase else {
        return ReadyOutcome::OutOfTurn;
    };
    if hash != announced {
        ReadyOutcome::Refuse(RefusalReason::HashMismatch)
    } else if !running {
        ReadyOutcome::Refuse(RefusalReason::Stopping)
    } else {
        ReadyOutcome::Join { view_request }
    }
}

fn violation(violations: &mut PreGameViolations, link: Entity, what: &str) {
    violations.add(1);
    // `debug` only: a `warn` per packet would be a log flood a client could drive.
    debug!(
        ?link,
        what,
        count = violations.0,
        "out-of-turn pre-game message"
    );
}

/// Records the link's identity ([`LinkIdentity`], resolved from the link alone by
/// `identity::resolve`: the host, a LAN guest's device or a development client; a link with
/// none was refused before) and starts its join (`join.rs`): refused (the caller tells the
/// client), done at once without a world database, else left to `advance_joins`, which loads the
/// identity's player and spawns it with the view distance asked before `Ready`.
///
/// Disconnection needs no code: the player is `ControlledBy` this link with
/// `Lifetime::SessionBased`, so lightyear despawns it when the link gets `Disconnected`.
fn begin_join(
    join: &mut JoinContext<'_>,
    commands: &mut Commands<'_, '_>,
    link: Entity,
    peer: PeerId,
    identity: game_persistence::IdentityKey,
    view_request: Option<u8>,
    address: Option<IpAddr>,
) -> Result<(), JoinRefusal> {
    commands.entity(link).insert(LinkIdentity(identity.clone()));
    join.start(commands, link, peer, identity, view_request, address)
}

/// The address whose share of new players (`max_new_players_per_hour_per_address`) a link takes:
/// none for the world's host, nor for this machine's own programs (the load test's bots).
fn counted_address(host: bool, peer: Option<&PeerAddr>) -> Option<IpAddr> {
    peer.map(|peer| peer.0.ip())
        .filter(|address| !host && !address.is_loopback())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn awaiting(view_request: Option<u8>) -> LinkPhase {
        LinkPhase::AwaitingContent {
            since: Tick(0),
            announced: true,
            snapshot_sent: false,
            view_request,
        }
    }

    #[test]
    fn only_another_machine_has_a_share_of_the_new_players() {
        let at = |ip: [u8; 4]| PeerAddr(std::net::SocketAddr::from((ip, 5000)));
        let guest = at([192, 168, 1, 20]);
        assert_eq!(counted_address(false, Some(&guest)), Some(guest.0.ip()));
        assert_eq!(counted_address(true, Some(&guest)), None, "the host");
        assert_eq!(counted_address(false, Some(&at([127, 0, 0, 1]))), None);
        assert_eq!(counted_address(false, None), None, "a link in memory");
    }

    #[test]
    fn a_ready_joins_only_while_awaiting_with_the_announced_hash_on_a_running_server() {
        let (ours, theirs) = (WireContentHash([1; 32]), WireContentHash([2; 32]));
        assert_eq!(
            on_ready(&awaiting(Some(6)), ours, ours, true),
            ReadyOutcome::Join {
                view_request: Some(6)
            }
        );
        assert_eq!(
            on_ready(&awaiting(None), theirs, ours, true),
            ReadyOutcome::Refuse(RefusalReason::HashMismatch)
        );
        assert_eq!(
            on_ready(&awaiting(None), ours, ours, false),
            ReadyOutcome::Refuse(RefusalReason::Stopping),
            "a stopping server lets no one in"
        );
        assert_eq!(
            on_ready(&awaiting(None), theirs, ours, false),
            ReadyOutcome::Refuse(RefusalReason::HashMismatch),
            "the content is judged first"
        );
        assert_eq!(
            on_ready(&LinkPhase::Ready, ours, ours, true),
            ReadyOutcome::OutOfTurn
        );
    }

    /// A registry past the snapshot's caps stops the start: nothing is inserted.
    #[test]
    fn a_registry_past_the_snapshot_caps_is_refused_at_start() {
        use game_voxel::{
            AIR_NAME, BlockFlags,
            registry::{BlockDef, MAX_BLOCK_NAME_LEN},
        };

        let name_len = MAX_BLOCK_NAME_LEN - "test:".len();
        let mut defs = vec![BlockDef {
            name: AIR_NAME.to_owned(),
            flags: BlockFlags::default(),
            color: [0; 3],
        }];
        defs.extend((1..60_000_u32).map(|i| BlockDef {
            name: format!("test:{i:0>name_len$}"),
            flags: BlockFlags::default(),
            color: [0; 3],
        }));
        let mut app = App::new();
        let result = insert_world_registry(
            &mut app,
            BlockRegistry::new(defs).unwrap(),
            Default::default(),
            &PackBodies::default(),
            Default::default(),
            Default::default(),
            &PackGauges::default(),
            Default::default(),
            Default::default(),
            &[],
        );
        assert!(
            matches!(
                result,
                Err(WorldContentError::Snapshot(SnapshotError::TooLarge { .. }))
            ),
            "{result:?}"
        );
        assert!(app.world().get_resource::<Blocks>().is_none());
        assert!(app.world().get_resource::<ContentSnapshot>().is_none());
    }

    /// Told to clients as they are, or the start stops: never cut short.
    #[test]
    fn packs_that_cannot_be_told_stop_the_start() {
        let ids = |count: usize| (0..count).map(|i| format!("p{i}")).collect::<Vec<_>>();
        let most = told(&ids(MAX_WORLD_PACKS)).unwrap();
        assert_eq!(most.as_slice().len(), MAX_WORLD_PACKS);
        assert_eq!(most.as_slice()[1].as_str(), "p1");
        assert_eq!(
            told(&ids(MAX_WORLD_PACKS + 1)),
            Err(WorldContentError::TooManyPacks(MAX_WORLD_PACKS + 1))
        );
        let long = "p".repeat(MAX_PACK_ID_BYTES + 1);
        assert_eq!(
            told(std::slice::from_ref(&long)),
            Err(WorldContentError::LongPackId(long))
        );
    }
}
