//! The integrated server (ADR 0018): the dedicated server's app, built and run on its own
//! thread, linked to the client app by lightyear's in-memory crossbeam transport.
//!
//! `App` is not `Send` (its runner is a `Box<dyn FnOnce(App) -> AppExit>` without a `Send`
//! bound, bevy_app 0.20.1), so the server app is built inside its thread: only `Send` data
//! crosses (settings, the content, the server half of the link, the key, the stop flag, the
//! publishing end of the server metrics mailbox, the LAN channels and gate). The thread owns its world from open to
//! close (ADR 0018 amendment of 2026-12-12, step M0-3a): it opens it (lock, database),
//! generates the spawn area, runs, saves and closes it, so its end means "saved, closed and
//! unlocked", and no blocking work happens on the client's thread. It reports its progress on
//! a channel; an error before it started reaches the client, which goes back to the title with
//! a [`game_client::MenuNotice`] instead of exiting.
//!
//! Runtime stop (step M0-3b, ADR 0028): the thread's handle is an entity of the client app,
//! [`IntegratedServer`] with `game_client::LeavingWork`. Entering `AppState::Leaving` raises
//! its stop flag; `collect_servers` polls `JoinHandle::is_finished` every frame (never a
//! blocking join on the main thread), joins the finished thread, turns its error into the
//! title's notice and despawns the entity, which lets the client reach the title. A thread
//! that ends on its own during a session ends the session the same way, with a notice. When
//! the client app is dropped (the window closed), `Drop` joins on the main thread, and `main`
//! still holds the thread's [`ServerSlot`]: it joins a thread nothing collected and returns
//! the first error the title did not show.
//!
//! Server metrics (step D4 of `reports/Debug tooling.md`): the server app hands each tick's
//! `game_server::ServerMetrics` to `game_server::publish_metrics`, whose sink converts it
//! into the client's `ServerMetricsSample` and puts it in a latest-wins mailbox that never
//! blocks; the client app reads it once per frame (`game_client::server_metrics`: F3+2,
//! overlay, `game/status`, telemetry).

#[cfg(test)]
mod tests;

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;

use anyhow::Context as _;
use bevy::log::{error, info};
use bevy::prelude::{
    App, AppExit, Commands, Component, Entity, IntoScheduleConfigs as _, NextState, OnEnter,
    OnExit, Query, Res, ResMut, Resource, State, Update, With, World, default, in_state,
    resource_exists,
};
use crossbeam_channel::{Receiver, Sender, TryRecvError};
use game_client::edit_decisions::{
    EditDecisionPublisher, ObservedCell, ServerEditDecision, edit_decisions_feed,
};
use game_client::server_metrics::{
    ServerMetricsPublisher, ServerMetricsSample, ServerTickTimes, server_metrics_feed,
    show_server_metrics,
};
use game_client::{
    AppState, LeaveSession, LeavingWork, LocalWorld, ServerConnection, SessionReset, Transport,
    notify,
};
use game_content::ConsentToken;
use game_net::PROTOCOL_ID;
use game_server::{
    EditDecision, HostLink, LoadedWorld, OpenedStore, PackWorldgen, ServerConfig, ServerMetrics,
};
use game_voxel::BlockRegistry;

use crate::lan::{
    LanClient, LanCommand, LanGate, LanReply, LanServer, close_lan_on_stop, serve_lan_commands,
};
use lightyear::crossbeam::CrossbeamIo;
use lightyear::netcode::{Key, try_generate_key};
use lightyear::prelude::server::NetcodeConfig;
use lightyear::prelude::{Authentication, Link, LinkOf, LinkStart};

/// netcode id of the local player. The host picks ids (LAN players will get others).
const LOCAL_CLIENT_ID: u64 = 1;
/// Crossbeam has no socket: tokens name this placeholder and the server does not check it.
const IN_MEMORY_ADDR: SocketAddr = SocketAddr::new(std::net::IpAddr::V4(Ipv4Addr::LOCALHOST), 0);

/// What the server thread needs to open and make its world.
pub struct WorldSettings {
    /// Which world (`worlds_dir`, `world_name`), its seed if new, limits and spawn area. Its
    /// bind address and netcode key are not used: the link is in memory and the key is
    /// generated per session.
    pub config: ServerConfig,
    /// The content's registry and the pack's generator settings
    /// ([`game_server::load_content`]): the thread opens (or creates) the world with them.
    pub content: Content,
    /// Open only, never create (a world chosen in the world list, perhaps deleted since).
    pub existing_only: bool,
    /// Tests only: "Open to LAN" opens on this address instead of the machine's LAN address
    /// (`game_server::lan::lan_ip`). Always `None` in the game (`play`); `open_lan` refuses a
    /// public address whatever is set here.
    pub lan_ip: Option<IpAddr>,
    /// What the player agreed to on the Solo screen's panel; `None` otherwise.
    pub consent: Option<Consent>,
}

/// What a world that does not open as it is needs from the player (ADR 0037), with the token
/// the list showed: the server refuses any other.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Consent {
    /// Remove its missing content.
    RemoveMissing(ConsentToken),
    /// Generate again its unreadable chunks around the spawn point.
    RegenerateSpawn(ConsentToken),
}

impl Consent {
    fn to_remove(&self) -> Option<&ConsentToken> {
        match self {
            Self::RemoveMissing(token) => Some(token),
            Self::RegenerateSpawn(_) => None,
        }
    }

    fn to_regenerate(&self) -> Option<&ConsentToken> {
        match self {
            Self::RegenerateSpawn(token) => Some(token),
            Self::RemoveMissing(_) => None,
        }
    }
}

/// What links the server thread to the client: the server half of the in-memory link, the
/// per-session key, the LAN channels, and the mailbox of the host's edit decisions.
struct ThreadLinks {
    link: CrossbeamIo,
    key: Key,
    lan_commands: Receiver<LanCommand>,
    lan_replies: Sender<LanReply>,
    lan_gate: Arc<AtomicBool>,
    edit_decisions: EditDecisionPublisher,
}

/// The content's registry and the pack's generator settings ([`game_server::load_content`]).
pub type Content = (BlockRegistry, PackWorldgen);

/// The server thread, shared by its entity in the client app and by `main` (ADR 0028: `main`
/// keeps a slot to stop a server still running when the window closes, whatever the runner
/// does with the app). Joined once, by whoever comes first. Its error is kept for `main` only
/// when no title can show it any more (the window closed): a failure the player was told of, and
/// played on after, is not the game's.
#[derive(Clone)]
pub struct ServerSlot(Arc<SlotInner>);

struct SlotInner {
    stop: Arc<AtomicBool>,
    state: Mutex<SlotState>,
}

#[derive(Default)]
struct SlotState {
    /// `None` once joined.
    thread: Option<JoinHandle<anyhow::Result<()>>>,
    error: Option<anyhow::Error>,
}

impl ServerSlot {
    fn state(&self) -> std::sync::MutexGuard<'_, SlotState> {
        self.0.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Asks the thread to stop: a server still opening or generating its world finishes that
    /// first, then stops at its first frame; it saves and closes the world whatever happened.
    fn request_stop(&self) {
        self.0.stop.store(true, Ordering::Relaxed);
    }

    /// Whether the thread ended (or was joined): joining it then does not wait.
    fn is_finished(&self) -> bool {
        self.state()
            .thread
            .as_ref()
            .is_none_or(JoinHandle::is_finished)
    }

    /// Raises the stop flag and joins the thread, once; its error, logged, if it failed.
    fn join(&self) -> Option<anyhow::Error> {
        self.request_stop();
        let mut state = self.state();
        let error = match state.thread.take().map(JoinHandle::join)? {
            Ok(Ok(())) => return None,
            Ok(Err(error)) => error,
            Err(_) => anyhow::anyhow!("the integrated server thread panicked"),
        };
        error!("integrated server: {error:#}");
        Some(error)
    }

    /// [`join`](Self::join) when no title will show the error: kept for `main`.
    fn join_untold(&self) {
        if let Some(error) = self.join() {
            self.state().error = Some(error);
        }
    }

    /// For `main` once the client app returned: stops and joins the thread if nothing did
    /// (the world is then saved, closed and unlocked), and returns the error no title showed.
    pub fn finish(&self) -> anyhow::Result<()> {
        self.join_untold();
        self.state().error.take().map_or(Ok(()), Err)
    }
}

/// The running server thread, an entity of the client app with `LeavingWork` (step M0-3b).
/// Entering `AppState::Leaving` stops it and `collect_servers` joins it once finished; never
/// join it from the server thread (it would wait for itself). Dropped first (the client app
/// dropped, or panicked), it still stops and joins the thread. The thread closes its world
/// itself: once joined, the world is saved, closed and unlocked.
#[derive(Component)]
pub struct IntegratedServer {
    slot: ServerSlot,
}

impl IntegratedServer {
    /// Stops the thread and waits for it (tests: the game never waits on its main thread).
    #[cfg(test)]
    pub fn stop(self) -> anyhow::Result<()> {
        self.slot.finish()
    }
}

impl Drop for IntegratedServer {
    /// Only when the thread was not collected (the client app dropped): stops and joins it.
    fn drop(&mut self) {
        self.slot.join_untold();
    }
}

/// The client side of the integrated server, added once to the client app (`start` may run
/// once per session from step M0-6).
pub fn plugin(app: &mut App) {
    show_server_metrics(app);
    app.init_resource::<ServerSlots>()
        .add_systems(
        Update,
        (
            // First: a start failure's reason is the notice `collect_servers` then keeps. Only
            // once the session began: a thread that fails in the frame of Play would send the
            // title straight to `Leaving`, and the end of a session is what forgets the
            // resources `start` inserted.
            connect_when_started
                .run_if(in_state(AppState::Session))
                .run_if(resource_exists::<PendingConnection>),
            collect_servers,
        )
            .chain(),
    )
    // A session left while the server starts never connects later (ADR 0028).
    .add_systems(
        OnExit(AppState::Session),
        forget_pending_connection.in_set(SessionReset),
    )
    .add_systems(OnEnter(AppState::Leaving), stop_servers);
}

/// Every server thread started in this process, for `main` once the client app returned
/// (ADR 0028: `main` keeps a slot to stop a server still running when the window closes).
#[derive(Resource, Clone, Default)]
pub struct ServerSlots(Arc<Mutex<Vec<ServerSlot>>>);

impl ServerSlots {
    /// Stops and joins every thread nothing collected, and returns the first error no title
    /// showed.
    pub fn finish(&self) -> anyhow::Result<()> {
        let slots = std::mem::take(&mut *self.0.lock().unwrap_or_else(PoisonError::into_inner));
        slots
            .iter()
            .map(ServerSlot::finish)
            .fold(Ok(()), anyhow::Result::and)
    }
}

/// Starts the world `id` of the worlds folder and enters its session (the Solo screen's
/// Play, step M0-6): only on the title and when no server thread runs (a Play repeated
/// before the state changed starts nothing more). A failure shows the title again with the
/// reason.
pub fn play(
    world: &mut World,
    config: anyhow::Result<ServerConfig>,
    content: Content,
    consent: Option<Consent>,
) {
    let on_title = world
        .get_resource::<State<AppState>>()
        .is_some_and(|state| *state.get() == AppState::Title);
    let running = world
        .query_filtered::<(), With<IntegratedServer>>()
        .iter(world)
        .next()
        .is_some();
    if !on_title || running {
        return;
    }
    let settings = |config| WorldSettings {
        config,
        content,
        existing_only: true,
        lan_ip: None,
        consent,
    };
    match config.and_then(|config| start(world, settings(config))) {
        Ok(_) => world
            .resource_mut::<NextState<AppState>>()
            .set_if_different(AppState::Session),
        Err(error) => {
            error!("integrated server: {error:#}");
            world.insert_resource(game_client::MenuNotice(format!("{error:#}")));
            // The title's main screen, which shows the reason, with every button enabled
            // again. Its sub-state must be set: entering `Title` again (`NextState::set`)
            // would keep the Solo screen as it was (bevy_state 0.20.1).
            if let Some(mut next) = world.get_resource_mut::<NextState<game_client::MenuScreen>>() {
                next.set(game_client::MenuScreen::Main);
            }
        }
    }
}

/// Entering `Leaving` stops the integrated server (the session's world is saved and closed).
fn stop_servers(servers: Query<'_, '_, &IntegratedServer>) {
    for server in &servers {
        server.slot.request_stop();
    }
}

/// Joins each server thread that ended, without ever waiting: its error becomes the title's
/// notice (the first reason wins), and its entity (the session's `LeavingWork`) goes. One
/// that ended during a session (it failed, or stopped by itself) ends the session with a
/// notice: a lost session never returns to the title silently (ADR 0028).
fn collect_servers(
    servers: Query<'_, '_, (Entity, &IntegratedServer)>,
    state: Res<'_, State<AppState>>,
    mut commands: Commands<'_, '_>,
) {
    for (entity, server) in &servers {
        if !server.slot.is_finished() {
            continue;
        }
        let failure = server.slot.join().map(|error| format!("{error:#}"));
        commands.entity(entity).despawn();
        let in_session = *state.get() == AppState::Session;
        let reason =
            failure.or_else(|| in_session.then(|| "the integrated server stopped".to_owned()));
        if let Some(reason) = reason {
            notify(&mut commands, reason);
        }
        if in_session {
            commands.trigger(LeaveSession);
        }
    }
}

/// Starts the server thread (the world opened, its spawn area generated, then the tick loop,
/// which generates the rest of the world on demand) and makes `client` connect to it once its
/// netcode server is started: before that, connection requests would time out (netcode gives
/// up after 3 s, generation may take longer), and once it is, the chunks around the spawn are
/// ready. If the thread fails before (a world locked by another game, created with other
/// settings, a damaged database), the client goes back to the title with a [`game_client::MenuNotice`].
///
/// The thread's handle becomes an entity of `client` ([`IntegratedServer`]); `main` keeps the
/// returned [`ServerSlot`] and calls [`ServerSlot::finish`] once the client app returned.
///
/// The slot is also kept in [`ServerSlots`] when the client app has it ([`plugin`]).
pub fn start(client: &mut World, settings: WorldSettings) -> anyhow::Result<ServerSlot> {
    // A random key per session, kept in memory: never the public dev key, which would let
    // anyone who reaches the server mint tokens (INV-20).
    let key = try_generate_key().context("generating the session's netcode key")?;
    let (client_io, server_io) = CrossbeamIo::new_pair();
    let (started, started_rx) = crossbeam_channel::bounded(1);
    let stop = Arc::new(AtomicBool::new(false));
    let (metrics, metrics_feed) = server_metrics_feed();
    // The host's edit decisions, for its block inspector (audit D12 O02-c).
    let (edit_decisions, edit_decisions_feed) = edit_decisions_feed();
    // "Open to LAN" (step LAN-1): requests one way, answers the other, never waited on.
    let (lan_commands, lan_commands_rx) = crossbeam_channel::bounded(4);
    let (lan_replies_tx, lan_replies) = crossbeam_channel::bounded(4);
    let links = ThreadLinks {
        link: server_io,
        key,
        lan_commands: lan_commands_rx,
        lan_replies: lan_replies_tx,
        lan_gate: Arc::new(AtomicBool::new(false)),
        edit_decisions,
    };
    let thread = std::thread::Builder::new()
        .name("server".to_owned())
        .spawn({
            let stop = Arc::clone(&stop);
            move || run_server(settings, links, stop, started, metrics)
        })
        .context("spawning the server thread")?;
    client.insert_resource(LanClient {
        commands: lan_commands,
        replies: lan_replies,
    });
    // This session's mailbox (`plugin` registered the diagnostics once).
    client.insert_resource(metrics_feed);
    client.insert_resource(edit_decisions_feed);
    // This session plays a world in this process: the pause menu saves and quits rather than
    // disconnects (removed with the session's other state, `SessionReset`).
    client.insert_resource(LocalWorld);
    client.insert_resource(PendingConnection {
        started: started_rx,
        connection: ServerConnection {
            auth: Authentication::Manual {
                server_addr: IN_MEMORY_ADDR,
                client_id: LOCAL_CLIENT_ID,
                private_key: key,
                protocol_id: PROTOCOL_ID,
            },
            transport: Transport::InProcess(client_io),
        },
    });
    let slot = ServerSlot(Arc::new(SlotInner {
        stop,
        state: Mutex::new(SlotState {
            thread: Some(thread),
            error: None,
        }),
    }));
    client.spawn((IntegratedServer { slot: slot.clone() }, LeavingWork));
    if let Some(slots) = client.get_resource::<ServerSlots>() {
        slots
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(slot.clone());
    }
    Ok(slot)
}

/// What the server thread tells the client before it plays.
enum Progress {
    /// The netcode server is started: the client may connect.
    Started,
    /// Opening, generating or starting failed (the message, every cause on one line).
    Failed(String),
}

/// Server side: the thread's end of the progress channel. Never blocks the server for the
/// client: the channel holds one message, `Started` is the first, and `Failed` is sent only
/// when `Started` was not (after it, the client no longer reads the channel; at step M0-3b
/// the client app outlives the server, and a blocking send would never return).
struct ProgressSender {
    sender: Sender<Progress>,
    started: bool,
}

impl ProgressSender {
    fn started(&mut self) {
        self.started = true;
        // The client may already be gone (window closed during generation).
        let _ = self.sender.try_send(Progress::Started);
    }

    fn failed(&self, reason: String) {
        if !self.started {
            // The client may already be gone (window closed).
            let _ = self.sender.try_send(Progress::Failed(reason));
        }
    }
}

/// Client side: the connection to make once the server thread says it has started.
#[derive(Resource)]
struct PendingConnection {
    started: Receiver<Progress>,
    connection: ServerConnection,
}

fn forget_pending_connection(mut commands: Commands<'_, '_>) {
    commands.remove_resource::<PendingConnection>();
}

fn connect_when_started(
    pending: Res<'_, PendingConnection>,
    mut next: ResMut<'_, NextState<AppState>>,
    mut commands: Commands<'_, '_>,
) {
    let failure = match pending.started.try_recv() {
        Err(TryRecvError::Empty) => return,
        Ok(Progress::Started) => {
            commands.insert_resource(pending.connection.clone());
            None
        }
        Ok(Progress::Failed(reason)) => Some(reason),
        Err(TryRecvError::Disconnected) => {
            Some("the integrated server stopped before it started".to_owned())
        }
    };
    commands.remove_resource::<PendingConnection>();
    if let Some(reason) = failure {
        // Back to the title with the reason, never an exit (ADR 0028), through `Leaving`,
        // which collects the ended thread.
        notify(&mut commands, reason);
        next.set_if_different(AppState::Leaving);
    }
}

/// The names of a world's biomes, in the order of its settings, for the debug overlay.
struct BiomeNames {
    surface: Vec<String>,
    caves: Vec<String>,
}

impl BiomeNames {
    fn new(settings: &game_content::WorldgenSettings) -> Self {
        let caves = settings.caves.iter().flat_map(|caves| &caves.biomes);
        Self {
            surface: settings.biomes.iter().map(|b| b.name.clone()).collect(),
            caves: caves.map(|b| b.name.clone()).collect(),
        }
    }
}

/// The client's view of one server tick's snapshot: `game_client` may not depend on
/// `game_server`, so the binary that assembles both converts.
fn metrics_sample(metrics: &ServerMetrics, names: &BiomeNames) -> ServerMetricsSample {
    let times = metrics.times;
    let name = |names: &[String], index: Option<u8>| names.get(usize::from(index?)).cloned();
    ServerMetricsSample {
        tick: metrics.tick,
        slowest: ServerTickTimes {
            total: times.total,
            period: times.period,
            receive: times.receive,
            simulation: times.simulation,
            update: times.update,
            send: times.send,
            fixed_steps: metrics.work.fixed_steps,
        },
        ticks: 1,
        slow_ticks: metrics.slow_ticks,
        clients: metrics.clients,
        chunks_loaded: metrics.chunks_loaded,
        chunks_generating: metrics.chunks_generating,
        chunks_generated: metrics.chunks_generated,
        chunks_read: metrics.chunks_read,
        chunk_loads_failed: metrics.chunk_loads_failed,
        chunks_quarantined: metrics.chunks_quarantined,
        lookup_waits: metrics.lookup_waits,
        acquire_updates: metrics.acquire_updates,
        chunks_in_flight: metrics.chunks_in_flight,
        chunks_sent: metrics.chunks_sent,
        bytes_sent: metrics.bytes_sent,
        edits_accepted: metrics.edits_accepted,
        edits_rejected: metrics.edits_rejected,
        biome: name(&names.surface, metrics.host_biomes.surface),
        cave_biome: name(&names.caves, metrics.host_biomes.cave),
    }
}

/// The client's view of a server decision on one of its host's edits (audit D12 O02-c):
/// the reason in the server's words, what it read when it decided.
fn host_decision(decision: &EditDecision) -> ServerEditDecision {
    ServerEditDecision {
        seq: decision.seq,
        refusal: decision.refusal.map(|refusal| refusal.to_string()),
        observed: decision.observed.map(|observed| ObservedCell {
            pos: observed.pos,
            cell: observed.cell,
            revision: observed.revision.map(|revision| revision.0),
        }),
    }
}

/// The server thread: opens the world, runs the dedicated server's app on an in-memory link
/// instead of a socket, then closes the world, whatever happened in between. A failure is
/// also sent to the client (`Progress::Failed`): before the netcode server started, nothing
/// else would tell it.
fn run_server(
    WorldSettings {
        config,
        content: (content, worldgen),
        existing_only,
        lan_ip,
        consent,
    }: WorldSettings,
    links: ThreadLinks,
    stop: Arc<AtomicBool>,
    progress: Sender<Progress>,
    metrics: ServerMetricsPublisher,
) -> anyhow::Result<()> {
    info!("integrated server thread started");
    let mut progress = ProgressSender {
        sender: progress,
        started: false,
    };
    let result = open_and_run(
        config,
        existing_only,
        lan_ip,
        consent.as_ref(),
        &content,
        &worldgen,
        links,
        &stop,
        &mut progress,
        metrics,
    );
    if let Err(error) = &result {
        progress.failed(format!("{error:#}"));
    }
    result
}

/// Opens the world (a world another game holds, or one created with other settings, is
/// refused with every reason), runs it, then closes it: its database flushed and closed, its
/// lock released, even when running failed.
#[expect(
    clippy::too_many_arguments,
    reason = "the thread's own inputs, moved in once; a struct would only rename them"
)]
fn open_and_run(
    config: ServerConfig,
    existing_only: bool,
    lan_ip: Option<IpAddr>,
    consent: Option<&Consent>,
    content: &BlockRegistry,
    worldgen: &PackWorldgen,
    links: ThreadLinks,
    stop: &AtomicBool,
    progress: &mut ProgressSender,
    metrics: ServerMetricsPublisher,
) -> anyhow::Result<()> {
    let opened = if existing_only {
        game_server::open_existing_world(&config, content, worldgen)?
    } else {
        game_server::open_world(&config, content, worldgen)?
    };
    // The name LAN discovery announces (step LAN-3b).
    let world_name =
        game_server::world_store::display_name_or(&opened.meta.name, &config.world_name.value)
            .to_owned();
    // Missing content (ADR 0037): opened only with the token of the Solo screen's panel;
    // without it the title says why, and nothing is written to the world.
    let OpenedStore { world, closer } = game_server::missing_content::open_world_store(
        &config,
        opened,
        content,
        consent.and_then(Consent::to_remove),
    )?;
    game_server::log_world(&world);
    let ran = run_world(
        config,
        world,
        world_name,
        consent.and_then(Consent::to_regenerate),
        links,
        lan_ip,
        stop,
        progress,
        metrics,
    );
    let closed = closer.close().context("closing the world's database");
    if let (Err(_), Err(error)) = (&ran, &closed) {
        // Only the first error is returned: the other one is logged.
        error!("integrated server: {error:#}");
    }
    ran.and(closed)
}

/// The world opened: its spawn area generated, the server app built and run until `stop`,
/// then its final save.
#[expect(
    clippy::too_many_arguments,
    reason = "the thread's state, moved in once: each argument is a separate piece of it"
)]
fn run_world(
    config: ServerConfig,
    mut world: LoadedWorld,
    world_name: String,
    regenerate: Option<&ConsentToken>,
    links: ThreadLinks,
    lan_ip: Option<IpAddr>,
    stop: &AtomicBool,
    progress: &mut ProgressSender,
    mut metrics: ServerMetricsPublisher,
) -> anyhow::Result<()> {
    let spawn = game_server::generate_world(&config, &mut world, regenerate)?;
    let rules = world.rules();

    let mut app = App::new();
    // The host is the owner (its link is marked `HostLink`): it flies at every speed level
    // whatever `allow_flight` and `max_fly_speed` say, in a world that allows cheats (ADR 0026
    // folded into ADR 0031's roles, step D5-5d; `insert_world_rules` below).
    game_server::add_server_plugins(&mut app, &config)
        // The player's view distance is capped by the code ceiling, not by the default
        // `streaming_radius` (ADR 0014, amendment of 2026-12-10), like Minecraft's single
        // player; an explicitly configured `streaming_radius` still caps it.
        .insert_resource(config.integrated_streaming_limits())
        // Likewise the far view (ADR 0046): up to the protocol's 128 chunks unless
        // `far_view_radius` is set.
        .insert_resource(config.integrated_far_limits())
        // Fewer automatic generation threads: the client shares the machine.
        .insert_resource(config.integrated_world_limits())
        .insert_resource(world.database)
        .insert_resource(world.clock)
        .insert_resource(world.loads)
        .insert_resource(world.player_loads)
        .insert_resource(world.player_ids)
        // Guests are the devices their tokens name (step LAN-2): every token of this server
        // comes from its own token service, signed with the per-session key. Never on a
        // dedicated server, whose tokens anyone with the dev key mints.
        .insert_resource(game_server::LanIdentities);
    game_server::insert_world_rules(&mut app, rules);
    // The player character looks are resolved against (ADR 0043 amendment): the world's game.
    if let Some(looks) =
        game_server::load_player_looks(&config.content_dir.value, &world.meta.game_pack)?
    {
        app.insert_resource(looks);
    }
    // `admins` is the dedicated server's (ADR 0031): this host is the owner, and one
    // server.ron serves every world of the data folder.
    if !config.initial_admins().is_empty() {
        bevy::log::warn!("admins in server.ron is for a dedicated server: ignored here");
    }
    game_server::insert_world_registry(&mut app, world.registry)
        .context("building the registry snapshot the client receives")?;
    game_server::follow_content_change(&mut app, &world.report);
    game_server::insert_content_rules(
        &mut app,
        world.collapse,
        world.flow,
        world.reverts,
        world.falls,
        world.pushes,
        world.responds,
        world.timed,
        world.spreads,
    );
    let biome_names = BiomeNames::new(&world.worldgen);
    // Never blocks the tick: a latest-wins mailbox (INV-09).
    game_server::publish_metrics(&mut app, move |snapshot| {
        metrics.publish(metrics_sample(snapshot, &biome_names));
    });
    // The host's edit decisions go to its block inspector (audit D12 O02-c); a guest's
    // `seq`s are its own, never shown here. Never blocks the tick either.
    let mut edit_decisions = links.edit_decisions;
    game_server::publish_edit_decisions(&mut app, move |decision| {
        if decision.host {
            edit_decisions.publish(host_decision(decision));
        }
    });
    spawn.insert_into(&mut app);
    app.finish();
    app.cleanup();
    let server = game_server::start_netcode(
        &mut app,
        NetcodeConfig {
            protocol_id: PROTOCOL_ID,
            private_key: links.key,
            // Crossbeam has no socket address to check tokens against; the per-session key is
            // this server's alone (ADR 0018 amendment of 2026-12-12).
            server_addr_check: false,
            // LAN-ready at creation: netcode fixes its size when the server is created, so
            // room for the guests is made now; `LanGate` lets none in until LAN opens.
            max_clients: config.integrated_max_clients(),
            connection_request_handler: Some(Arc::new(LanGate {
                host: LOCAL_CLIENT_ID,
                open: Arc::clone(&links.lan_gate),
            })),
            ..default()
        },
        (),
    );
    // The server-side mirror of the client's link (lightyear_crossbeam's documented setup):
    // a UDP server would spawn it when a new address writes to its socket. Marked as the
    // host's (step S4c-4): the world's `local_host` player, whatever its client id; no UDP
    // link can carry the marker.
    let world = app.world_mut();
    let mirror = world
        .spawn((
            LinkOf { endpoint: server },
            Link::default(),
            links.link,
            HostLink,
        ))
        .id();
    world.trigger(LinkStart { entity: mirror });
    world.flush();
    // "Open to LAN" on request (step LAN-1).
    world.insert_resource(LanServer {
        commands: links.lan_commands,
        replies: links.lan_replies,
        gate: links.lan_gate,
        server,
        port: config.lan_port(),
        ip: lan_ip,
        key: links.key,
        limits: config.token_limits(),
        udp: None,
        invitations: None,
        announcer: None,
        world_name,
        announce_interval: config.lan_announce_interval(),
    });
    // Never while stopping: nothing lets players in then (`game_server::shutdown`).
    app.add_systems(
        Update,
        (
            serve_lan_commands.run_if(game_server::shutdown::running),
            close_lan_on_stop
                .run_if(bevy::prelude::resource_added::<game_server::shutdown::Stopping>),
        ),
    );

    progress.started();
    info!("integrated server started");
    // The dedicated server's loop and final save; `stop` is raised by `stop_servers` (entering
    // `Leaving`) or by the slot's join (window closed), checked after every tick.
    let outcome = game_server::run(app, stop, config.shutdown_settings());
    info!(exit = ?outcome.exit, saved = outcome.save.saved, "integrated server stopped");
    anyhow::ensure!(
        outcome.save.saved,
        "the final save did not complete ({} request(s) failed): {}",
        outcome.save.failed_requests,
        outcome.save.next_start()
    );
    if let Some(AppExit::Error(code)) = outcome.exit {
        anyhow::bail!("the integrated server stopped with error code {code}");
    }
    Ok(())
}
