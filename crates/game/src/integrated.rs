//! The integrated server (ADR 0018): the dedicated server's app, built and run on its own
//! thread, linked to the client app by lightyear's in-memory crossbeam transport.
//!
//! `App` is not `Send` (its runner is a `Box<dyn FnOnce(App) -> AppExit>` without a `Send`
//! bound, bevy_app 0.20.1), so the server app is built inside its thread: only `Send` data
//! crosses (settings, the content folder, the server half of the link, the key, the stop flag, the
//! publishing end of the server metrics mailbox, the LAN channels and gate). The thread owns its world from open to
//! close (ADR 0018 amendment of 2026-12-12): it loads its packs, opens it (lock, database),
//! generates the spawn area, runs, saves and closes it, so its end means "saved, closed and
//! unlocked", and no blocking work happens on the client's thread. It reports its progress on
//! a channel; an error before it started reaches the client, which goes back to the title with
//! a [`game_client::MenuNotice`] instead of exiting.
//!
//! Runtime stop (ADR 0028): the thread's handle is an entity of the client app,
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
//! blocks; the client app reads it once per frame (`game_client::server_metrics`: its graph,
//! overlay, `game/status`, telemetry).

#[cfg(test)]
mod tests;

mod metrics;
mod slot;
mod thread;

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, PoisonError};

use anyhow::Context as _;
use bevy::log::error;
use bevy::prelude::{
    App, Commands, Component, Entity, IntoScheduleConfigs as _, NextState, OnEnter, OnExit, Query,
    Res, ResMut, Resource, State, Update, With, World, in_state, resource_exists,
};
use crossbeam_channel::{Receiver, Sender, TryRecvError};
use game_client::block_reports::{BlockReportPublisher, BlockWanted, block_reports_feed};
use game_client::edit_decisions::{EditDecisionPublisher, edit_decisions_feed};
use game_client::server_metrics::{server_metrics_feed, show_server_metrics};
use game_client::{
    AppState, LeaveSession, LeavingWork, LocalWorld, Said, ServerConnection, SessionReset,
    Transport, WorldPicture, notify,
};
use game_content::missing::ConsentToken;
use game_net::PROTOCOL_ID;
use game_server::{ServerConfig, StartConsents};
use lightyear::crossbeam::CrossbeamIo;
use lightyear::netcode::{Key, try_generate_key};
use lightyear::prelude::Authentication;

use crate::contents::Contents;
use crate::lan::{LanClient, LanCommand, LanReply};

pub use slot::{ServerSlot, ServerSlots};
use slot::{SlotInner, SlotState};
use thread::{Progress, run_server};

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
    /// The content folder: the thread loads the world's own packs from it (ADR 0072), and opens
    /// (or creates) the world with them.
    pub contents: Contents,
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
    /// Go on with this build's land where nobody went.
    AcceptNewLand(ConsentToken),
}

impl Consent {
    fn to_remove(&self) -> Option<&ConsentToken> {
        match self {
            Self::RemoveMissing(token) => Some(token),
            Self::RegenerateSpawn(_) | Self::AcceptNewLand(_) => None,
        }
    }

    /// What the world's start is given.
    fn to_start(&self) -> StartConsents<'_> {
        let mut consents = StartConsents::default();
        match self {
            Self::RegenerateSpawn(token) => consents.regenerate = Some(token),
            Self::AcceptNewLand(token) => consents.new_land = Some(token),
            Self::RemoveMissing(_) => {}
        }
        consents
    }
}

/// What links the server thread to the client: the server half of the in-memory link, the
/// per-session key, the LAN channels, the mailbox of the host's edit decisions, and the places of
/// the process.
struct ThreadLinks {
    link: CrossbeamIo,
    key: Key,
    lan_commands: Receiver<LanCommand>,
    lan_replies: Sender<LanReply>,
    lan_gate: Arc<AtomicBool>,
    edit_decisions: EditDecisionPublisher,
    /// The block the host aims at, and where what is said of it goes.
    block_wanted: BlockWanted,
    block_reports: BlockReportPublisher,
    /// Those the client's own work behind the frame shares (ADR 0089).
    places: game_client::WorkPlaces,
    /// Where the client leaves the world's picture, kept as the world is closed.
    picture: WorldPicture,
}

/// The running server thread, an entity of the client app with `LeavingWork`.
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

/// The client side of the integrated server, added once to the client app (`start` may run once per
/// session).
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

/// Starts the world `id` of the worlds folder and enters its session (the Solo screen's
/// Play): only on the title and when no server thread runs (a Play repeated
/// before the state changed starts nothing more). A failure shows the title again with the
/// reason.
pub fn play(
    world: &mut World,
    config: anyhow::Result<ServerConfig>,
    contents: Contents,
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
        contents,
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
        let reason = failure
            .map(Said::from)
            .or_else(|| in_session.then(|| Said::text("mossholm.lost.local_server")));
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
    // The host's edit decisions, for its block inspector.
    let (edit_decisions, edit_decisions_feed) = edit_decisions_feed();
    // Why the block it aims at did what it did, for the same inspector.
    let (block_wanted, block_reports, block_reports_feed) = block_reports_feed();
    // "Open to LAN": requests one way, answers the other, never waited on.
    let (lan_commands, lan_commands_rx) = crossbeam_channel::bounded(4);
    let (lan_replies_tx, lan_replies) = crossbeam_channel::bounded(4);
    // A new one each session: a picture that comes late is never another world's.
    let picture = WorldPicture::default();
    let links = ThreadLinks {
        picture: picture.clone(),
        link: server_io,
        key,
        lan_commands: lan_commands_rx,
        lan_replies: lan_replies_tx,
        lan_gate: Arc::new(AtomicBool::new(false)),
        edit_decisions,
        block_wanted,
        block_reports,
        // None in the tests whose client draws nothing: no limit then.
        places: client
            .get_resource::<game_client::WorkPlaces>()
            .cloned()
            .unwrap_or_default(),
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
    client.insert_resource(block_reports_feed);
    // This session plays a world in this process: the pause menu saves and quits rather than
    // disconnects (removed with the session's other state, `SessionReset`).
    client.insert_resource(LocalWorld);
    client.insert_resource(picture);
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
        Ok(Progress::Failed(reason)) => Some(Said::from(reason)),
        Err(TryRecvError::Disconnected) => Some(Said::text("mossholm.lost.local_server_start")),
    };
    commands.remove_resource::<PendingConnection>();
    if let Some(reason) = failure {
        // Back to the title with the reason, never an exit (ADR 0028), through `Leaving`,
        // which collects the ended thread.
        notify(&mut commands, reason);
        next.set_if_different(AppState::Leaving);
    }
}
