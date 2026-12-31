//! The client's side of the pre-game handshake (ADR 0012, amendments of 2026-12-07 and
//! 2026-12-12) and its phases ([`ClientPhase`]).
//!
//! When the announcement names a list of the server's files, the client asks for the list, then
//! for the files it has not ([`super::server_files`]), has the session drawn from them, and only then
//! asks for the snapshot; [`Downloading`] says how far it is. Each part received starts the
//! deadline again.
//!
//! The client has no registry of its own: on `Announce` it requests the registry snapshot,
//! verifies it (`game_content::snapshot::verify_snapshot`: sizes, bounded zstd, canonical encoding, the
//! announced BLAKE3 hash), then installs the **server's** registry as `Blocks`, resolves its
//! local appearance files against it ([`PackLooks`]: a block it has no file for keeps the
//! server's flags and shows the tinted missing texture; what a file says that its block has not is
//! logged once, [`LookFiles`]), and answers `Ready`. Single player
//! does the same over its in-memory link. A snapshot that fails a check disconnects the client
//! with the reason, and nothing of it is used.
//!
//! `Blocks` exists only while [`ClientPhase::InGame`]: everything that reads it (the world's
//! messages, meshing, the camera, the edits, `game_sim`'s movement) runs only once installed,
//! and it is removed whenever the phase is not `InGame`.
//!
//! Every pre-game message is read every frame (lightyear warns once per frame for an unread
//! one), in game too: a login may be refused after `Ready`, while the server loads the player. On
//! `Refused`, and when the content or then the player does not arrive within
//! `ConnectionSettings::pre_game_timeout_ms`, the client disconnects itself and the title says
//! why: lightyear 0.31.0 cannot disconnect a single client from the server side (#1812).

use std::collections::BTreeSet;
use std::time::Duration;

use bevy::prelude::*;
use bevy::tasks::{IoTaskPool, Task, futures::check_ready};
use game_content::{ContentHash, assets::AssetManifest, snapshot::verify_snapshot};
use game_net::PreGameChannel;
use game_protocol::{PreGameToClient, PreGameToServer, RefusalReason, WireContentHash};
use game_sim::{Blocks, Bodies, GameModes, GaugeNames, Items, Recipes, Skies};
use lightyear::prelude::client::{Client, Connected, Connecting, Disconnect};
use lightyear::prelude::{MessageReceiver, MessageSender, MessageSystems};

use super::connection::ConnectionSettings;
use super::inventory::ServerScreens;
use super::server_files::{Fetch, FetchError, ServerFiles, SessionFolder, Store};
use crate::app_state::AppState;
use crate::block_textures::look_files::LookFiles;
use crate::local_player::LocalPlayer;
use crate::skies::looks::WorldPacks;
use crate::terrain::chunks::{Appearances, PackLooks};
use crate::texts::Said;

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

/// The announced content hash (only the snapshot it names is accepted, once), how far the
/// server's files are, and whether this connection's handshake failed (a snapshot refused, or
/// `Refused`): then nothing more is read from it until it ends.
#[derive(Resource, Debug, Default)]
struct RequestedSnapshot {
    hash: Option<WireContentHash>,
    /// Announced with it.
    packs: BTreeSet<String>,
    files: Files,
    /// The snapshot is asked: only then is one taken.
    asked: bool,
    failed: bool,
}

/// How far the server's files are.
#[derive(Debug, Default)]
enum Files {
    /// None asked: the server sends none, or they are all here.
    #[default]
    Done,
    /// The list of them is asked; its hash was announced.
    List(WireContentHash, Option<Store>),
    /// What of the list is missing is being read, on the I/O pool.
    Planning(Task<Box<Fetch>>, Option<Store>),
    Parts(Box<Fetch>, Store),
    /// The session folder is being written, on the I/O pool.
    Building(Task<Result<Option<SessionFolder>, FetchError>>),
}

/// The bytes of the server's files received, of those asked, while they come.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Downloading(pub Option<(u64, u64)>);

/// The packs the server's world plays with, installed here or not: installed with its registry,
/// gone with it. They choose what players look like (`crate::character`), and the sky
/// ([`WorldPacks`]).
#[derive(Resource, Clone, PartialEq, Eq, Debug)]
pub(crate) struct ServerPacks(pub BTreeSet<String>);

/// When the wait for the server ends for good: the client disconnects itself past it. Set from
/// the connection until the local player is in the world.
#[derive(Resource, Clone, Copy, Debug, Default)]
struct PreGameDeadline(Option<Duration>);

pub fn plugin(app: &mut App) {
    // After `app_state::plugin` (the source state must exist first).
    app.add_sub_state::<ClientPhase>()
        .init_resource::<RequestedSnapshot>()
        .init_resource::<PreGameDeadline>()
        .init_resource::<Downloading>()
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
                .run_if(in_state(AppState::Session))
                .in_set(crate::schedule::ClientSet::Session),
        );
    crate::session::reset_on_leave::<RequestedSnapshot>(app);
    crate::session::reset_on_leave::<PreGameDeadline>(app);
    crate::session::reset_on_leave::<Downloading>(app);
    app.add_systems(
        OnExit(AppState::Session),
        forget_packs.in_set(crate::session::SessionReset),
    );
}

fn forget_packs(mut commands: Commands<'_, '_>) {
    commands.remove_resource::<ServerPacks>();
}

/// The phase, read from the connection, the request and the registry every frame (never set
/// by events that could race: the server's `Announce` often arrives in the frame the
/// connection does). The `pre_game_timeout_ms` deadline starts when the connection does and
/// covers the whole entry: the announcement, the snapshot, then the player
/// ([`leave_a_silent_server`] ends it once the player is there).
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
        commands.remove_resource::<Items>();
        commands.remove_resource::<ServerPacks>();
    }
    if !connected {
        *requested = RequestedSnapshot::default();
    }
    if *phase.get() == now {
        return;
    }
    let entering = matches!(
        now,
        ClientPhase::AwaitingAnnounce | ClientPhase::LoadingContent | ClientPhase::InGame
    );
    deadline.0 = if entering {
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
    mut look_files: Option<ResMut<'_, LookFiles>>,
    mut requested: ResMut<'_, RequestedSnapshot>,
    mut appearances: ResMut<'_, Appearances>,
    mut commands: Commands<'_, '_>,
    server_files: Option<Res<'_, ServerFiles>>,
    (mut downloading, mut deadline): (ResMut<'_, Downloading>, ResMut<'_, PreGameDeadline>),
    (settings, time): (Res<'_, ConnectionSettings>, Res<'_, Time<Real>>),
) {
    // Updated as this frame installs: a second `Announce` or `Snapshot` in the same frame is
    // out of turn.
    let mut installed = installed.is_some();
    for (client, mut receiver, mut sender, connected) in &mut clients {
        if connected && !requested.failed {
            match advance_files(
                &mut requested.files,
                server_files.as_deref(),
                cache_budget(&settings),
            ) {
                Ok(Some(Step::Ask(message))) => {
                    sender.send::<PreGameChannel>(message);
                }
                Ok(Some(Step::Ready(folder))) => {
                    if let Some(folder) = folder {
                        // Applied before the next frame: the snapshot, whose looks these
                        // files are, cannot come sooner.
                        commands.trigger(FilesReady(Some(folder)));
                    }
                    requested.asked = true;
                    sender.send::<PreGameChannel>(PreGameToServer::RequestSnapshot);
                }
                Ok(None) => {}
                Err(error) => fail_files(&mut commands, &mut requested, client, &error),
            }
        }
        let now = match &requested.files {
            Files::Parts(fetch, _) => Some(fetch.progress()),
            _ => None,
        };
        if downloading.0 != now {
            downloading.0 = now;
        }
        for message in receiver.receive() {
            // A failed handshake is over: what follows is read and ignored until the
            // disconnection ends this connection.
            if requested.failed {
                continue;
            }
            match message {
                PreGameToClient::Announce {
                    content_hash,
                    packs,
                    assets,
                } => {
                    if installed || !connected || requested.hash.is_some() {
                        debug!("an announcement out of turn ignored");
                        continue;
                    }
                    requested.hash = Some(content_hash);
                    let ids = packs.as_slice().iter();
                    requested.packs = ids.map(|id| id.as_str().to_owned()).collect();
                    // A client without the program's content folder draws nothing: it asks for
                    // no file.
                    let (Some(list), Some(files)) = (assets, server_files.as_ref()) else {
                        requested.asked = true;
                        sender.send::<PreGameChannel>(PreGameToServer::RequestSnapshot);
                        continue;
                    };
                    let store = files.store.clone().map(Store::new);
                    requested.files = Files::List(list, store);
                    sender.send::<PreGameChannel>(PreGameToServer::RequestManifest);
                }
                message @ (PreGameToClient::Manifest(_) | PreGameToClient::AssetPart { .. }) => {
                    let Some(files) = server_files.as_ref().filter(|_| connected) else {
                        continue;
                    };
                    match take_files(
                        &mut requested.files,
                        message,
                        files,
                        cache_budget(&settings),
                    ) {
                        Ok(true) => {
                            // The server is there and sending what was asked: the wait
                            // starts again.
                            let wait = Duration::from_millis(settings.pre_game_timeout_ms);
                            deadline.0 = Some(time.elapsed() + wait);
                        }
                        Ok(false) => debug!("a file or a list out of turn ignored"),
                        Err(error) => {
                            fail_files(&mut commands, &mut requested, client, &error);
                        }
                    }
                }
                PreGameToClient::Snapshot(snapshot) => {
                    let asked = requested.asked && !installed && connected;
                    let Some(announced) = requested.hash.filter(|_| asked) else {
                        debug!("an unrequested registry snapshot ignored");
                        continue;
                    };
                    // Nothing of the snapshot is used before every check passed; its declared
                    // size only bounds the decompression inside `verify_snapshot`.
                    // Its bodies must be ones this game can move (ADR 0055), as the server's own
                    // start asks.
                    let verified = verify_snapshot(
                        ContentHash(announced.0),
                        snapshot.decompressed_len,
                        snapshot.payload.as_bytes(),
                    )
                    .map_err(|error| error.to_string())
                    .and_then(|verified| {
                        let bodies = Bodies::of_packs(verified.bodies());
                        Ok((verified, bodies.map_err(|error| error.to_string())?))
                    });
                    let (verified, bodies) = match verified {
                        Ok(verified) => verified,
                        Err(error) => {
                            error!(%error, "the server's registry snapshot is invalid: disconnecting");
                            crate::session::notify(
                                &mut commands,
                                Said::with("mossholm.lost.bad_content", &[&error]),
                            );
                            requested.failed = true;
                            commands.trigger(Disconnect { entity: client });
                            continue;
                        }
                    };
                    let (registry, items, _, screens, skies, gauges, recipes, modes) =
                        verified.into_parts();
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
                        if resolved.blocks.moving().is_crowded() {
                            warn!(
                                "the blocks have more moving parts than can be drawn: some show \
                                 their shape alone"
                            );
                        }
                        if resolved.blocks.models().is_crowded() {
                            warn!(
                                "the blocks have more different model faces than can be drawn: \
                                 some show their shape alone"
                            );
                        }
                        let untinted = resolved.blocks.untinted();
                        if untinted > 0 {
                            warn!(
                                untinted,
                                most = game_voxel::appearance::MAX_TINTS,
                                "the server's blocks have too many tints: some are drawn white"
                            );
                        }
                        *appearances = Appearances::new(resolved.blocks);
                    }
                    if let Some(files) = look_files.as_mut() {
                        files.tell_against_server(&registry);
                    }
                    info!(
                        blocks = registry.len(),
                        "the server's block registry is installed"
                    );
                    commands.insert_resource(Blocks(registry));
                    commands.insert_resource(Items(items));
                    let packs = std::mem::take(&mut requested.packs);
                    commands.insert_resource(WorldPacks(Some(packs.clone())));
                    commands.insert_resource(ServerPacks(packs));
                    commands.insert_resource(ServerScreens(screens));
                    commands.insert_resource(Skies(skies));
                    commands.insert_resource(GaugeNames(gauges));
                    commands.insert_resource(Recipes(recipes));
                    commands.insert_resource(GameModes(modes));
                    commands.insert_resource(bodies);
                    installed = true;
                    sender.send::<PreGameChannel>(PreGameToServer::Ready {
                        content_hash: announced,
                    });
                }
                PreGameToClient::Refused(reason) => {
                    error!(?reason, "the server refused this client: disconnecting");
                    crate::session::notify(&mut commands, Said::text(refusal_key(reason)));
                    requested.failed = true;
                    commands.trigger(Disconnect { entity: client });
                }
            }
        }
    }
}

/// The bytes the files kept may take.
fn cache_budget(settings: &ConnectionSettings) -> u64 {
    settings.server_files_cache_mb.saturating_mul(1 << 20)
}

/// What the work on the server's files leads to.
enum Step {
    Ask(PreGameToServer),
    /// Every file is here: the folder to draw from, when it is not the program's.
    Ready(Option<SessionFolder>),
}

/// Takes a `Manifest` or an `AssetPart`: `false` for one `files` does not expect.
fn take_files(
    files: &mut Files,
    message: PreGameToClient,
    server_files: &ServerFiles,
    budget: u64,
) -> Result<bool, FetchError> {
    match (std::mem::take(files), message) {
        (Files::List(hash, store), PreGameToClient::Manifest(bytes)) => {
            let manifest = AssetManifest::decode(bytes.as_bytes())?;
            if manifest.hash() != hash.0 {
                return Err(FetchError::OutOfOrder);
            }
            let (program, kept) = (server_files.program.clone(), store.clone());
            let planning = IoTaskPool::get().spawn(async move {
                let fetch = Box::new(Fetch::new(manifest, &program, kept.as_ref()));
                // Before anything more is kept: what earlier servers sent without ever
                // finishing must not fill the disk.
                if let Some(store) = &kept {
                    store.prune(budget, fetch.manifest());
                }
                fetch
            });
            *files = Files::Planning(planning, store);
            Ok(true)
        }
        (
            Files::Parts(mut fetch, store),
            PreGameToClient::AssetPart {
                file,
                offset,
                bytes,
            },
        ) => {
            if let Some((entry, contents)) = fetch.part(file, offset, bytes.as_bytes())? {
                let store = store.clone();
                IoTaskPool::get()
                    .spawn(async move { store.keep(entry, &contents) })
                    .detach();
            }
            *files = Files::Parts(fetch, store);
            Ok(true)
        }
        (before, _) => {
            *files = before;
            Ok(false)
        }
    }
}

/// Every frame: takes what a task finished, and builds the folder once every file is here.
fn advance_files(
    files: &mut Files,
    server_files: Option<&ServerFiles>,
    budget: u64,
) -> Result<Option<Step>, FetchError> {
    let Some(server_files) = server_files else {
        return Ok(None);
    };
    match std::mem::take(files) {
        Files::Planning(mut task, store) => {
            let Some(fetch) = check_ready(&mut task) else {
                *files = Files::Planning(task, store);
                return Ok(None);
            };
            match (fetch.request(), store) {
                (Some(set), Some(store)) => {
                    *files = Files::Parts(fetch, store);
                    Ok(Some(Step::Ask(PreGameToServer::RequestAssets(set))))
                }
                (Some(_), None) => Err(FetchError::NoFolder),
                (None, store) => {
                    *files = build(fetch, store, server_files, budget);
                    Ok(None)
                }
            }
        }
        Files::Parts(fetch, store) if fetch.is_done() => {
            *files = build(fetch, Some(store), server_files, budget);
            Ok(None)
        }
        Files::Building(mut task) => match check_ready(&mut task) {
            Some(folder) => Ok(Some(Step::Ready(folder?))),
            None => {
                *files = Files::Building(task);
                Ok(None)
            }
        },
        before => {
            *files = before;
            Ok(None)
        }
    }
}

fn build(
    fetch: Box<Fetch>,
    store: Option<Store>,
    server_files: &ServerFiles,
    budget: u64,
) -> Files {
    let program = server_files.program.clone();
    Files::Building(IoTaskPool::get().spawn(async move {
        let folder = fetch.session_folder(&program, store.as_ref());
        // Whatever the folder: a server that never finishes must not fill the disk.
        if let Some(store) = &store {
            store.prune(budget, fetch.manifest());
        }
        folder
    }))
}

fn fail_files(
    commands: &mut Commands<'_, '_>,
    requested: &mut RequestedSnapshot,
    client: Entity,
    error: &FetchError,
) {
    error!(%error, "the server's files cannot be used: disconnecting");
    let notice = match error {
        FetchError::NoFolder => Said::text("mossholm.lost.no_files_folder"),
        _ => Said::with("mossholm.lost.bad_files", &[error]),
    };
    crate::session::notify(commands, notice);
    requested.failed = true;
    requested.files = Files::Done;
    commands.trigger(Disconnect { entity: client });
}

/// Every file of the server's is here, in this folder: the session is to be drawn from it, before the next
/// frame. Whoever does takes it; dropped, it goes from the disk.
#[derive(Event, Debug)]
pub(crate) struct FilesReady(pub(crate) Option<SessionFolder>);

/// The server's files are here and cannot be drawn: the connection ends, and the player is told why.
pub(crate) fn end_for_files(world: &mut World, error: &anyhow::Error) {
    error!(%error, "the server's files cannot be drawn: disconnecting");
    let notice = Said::with("mossholm.lost.bad_files", &[&format!("{error:#}")]);
    let clients: Vec<Entity> = world
        .query_filtered::<Entity, With<Client>>()
        .iter(world)
        .collect();
    let mut commands = world.commands();
    crate::session::notify(&mut commands, notice);
    for entity in clients {
        commands.trigger(Disconnect { entity });
    }
    world.resource_mut::<RequestedSnapshot>().failed = true;
}

/// The text for a player the server refused: what happened, and what to do about it.
fn refusal_key(reason: RefusalReason) -> &'static str {
    match reason {
        RefusalReason::Timeout => "mossholm.refused.timeout",
        RefusalReason::Violation => "mossholm.refused.violation",
        RefusalReason::Stopping => "mossholm.refused.stopping",
        RefusalReason::HashMismatch => "mossholm.refused.other_content",
        RefusalReason::NoIdentity => "mossholm.refused.no_identity",
        RefusalReason::AlreadyPlaying => "mossholm.refused.already_playing",
        RefusalReason::NotSaving => "mossholm.refused.not_saving",
        RefusalReason::PlayerUnavailable => "mossholm.refused.player_unavailable",
        RefusalReason::PlayerLoadTimeout => "mossholm.refused.player_timeout",
    }
}

/// A server whose content, or then whose player, never comes (another game, a stuck server):
/// the client gives up at the deadline instead of waiting for ever. The wait is over once the
/// local player is there: nothing sets the deadline again before another connection.
fn leave_a_silent_server(
    clients: Query<'_, '_, Entity, (With<Client>, With<Connected>)>,
    players: Query<'_, '_, (), With<LocalPlayer>>,
    phase: Res<'_, State<ClientPhase>>,
    time: Res<'_, Time<Real>>,
    mut deadline: ResMut<'_, PreGameDeadline>,
    mut commands: Commands<'_, '_>,
) {
    let Some(at) = deadline.0 else {
        return;
    };
    if !players.is_empty() {
        deadline.0 = None;
        return;
    }
    if time.elapsed() < at {
        return;
    }
    let notice = if *phase.get() == ClientPhase::InGame {
        "mossholm.lost.no_player"
    } else {
        "mossholm.lost.no_content"
    };
    error!(phase = ?phase.get(), "the server took too long: disconnecting");
    crate::session::notify(&mut commands, Said::text(notice));
    deadline.0 = None;
    for client in &clients {
        commands.trigger(Disconnect { entity: client });
    }
}
