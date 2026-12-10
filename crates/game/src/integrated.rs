//! The integrated server (ADR 0018): the dedicated server's app, built and run on its own
//! thread, linked to the client app by lightyear's in-memory crossbeam transport.
//!
//! `App` is not `Send` (its runner is a `Box<dyn FnOnce(App) -> AppExit>` without a `Send`
//! bound, bevy_app 0.20.1), so the server app is built inside its thread: only `Send` data
//! crosses (settings, the loaded world with its registry and database client, the server half
//! of the link, the key, the stop flag). The world's closer (its database writer and its lock)
//! stays on this side and is closed after the server thread is joined.

#[cfg(test)]
mod tests;

use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;

use anyhow::Context as _;
use bevy::log::{error, info};
use bevy::prelude::{
    App, AppExit, Commands, IntoScheduleConfigs as _, MessageWriter, Res, Resource, Update,
    default, resource_exists,
};
use crossbeam_channel::{Receiver, Sender, TryRecvError};
use game_client::{ServerConnection, Transport};
use game_net::PROTOCOL_ID;
use game_server::{FlightPolicy, LoadedWorld, OpenedStore, ServerConfig, WorldCloser};
use game_sim::Blocks;
use lightyear::crossbeam::CrossbeamIo;
use lightyear::netcode::{Key, try_generate_key};
use lightyear::prelude::server::NetcodeConfig;
use lightyear::prelude::{Authentication, Link, LinkOf, LinkStart, PeerId};

/// netcode id of the local player. The host picks ids (LAN players will get others).
const LOCAL_CLIENT_ID: u64 = 1;
/// Crossbeam has no socket: tokens name this placeholder and the server does not check it.
const IN_MEMORY_ADDR: SocketAddr = SocketAddr::new(std::net::IpAddr::V4(Ipv4Addr::LOCALHOST), 0);

/// What the server thread needs to make its world.
pub struct WorldSettings {
    /// Limits and spawn area. Its bind address and netcode key are not used: the link is in
    /// memory and the key is generated per session; nor its seed: the world's is in `store`.
    pub config: ServerConfig,
    /// The world, opened (or created), locked, its database open and its block ids resolved by
    /// the caller before the client app is built ([`game_server::open_world`] then
    /// [`game_server::open_world_database`]), so that the client gets the world's registry.
    /// The world goes to the server thread; its closer stays with [`IntegratedServer`].
    pub store: OpenedStore,
}

/// The running server thread. Stop it with [`IntegratedServer::stop`], from the client
/// thread (never from the server thread: it would wait for itself).
#[must_use = "the server thread runs until `stop` is called"]
pub struct IntegratedServer {
    stop: Arc<AtomicBool>,
    thread: JoinHandle<anyhow::Result<()>>,
    /// The world's database writer and lock: closed once the server thread has ended.
    closer: WorldCloser,
}

impl IntegratedServer {
    /// Raises the stop flag and waits for the server thread (a server still generating its
    /// spawn area finishes that first, then stops at its first frame), then closes the world:
    /// its database flushed and closed, its lock released. The world is closed whatever the
    /// thread's outcome; the first error is returned.
    pub fn stop(self) -> anyhow::Result<()> {
        let Self {
            stop,
            thread,
            closer,
        } = self;
        stop.store(true, Ordering::Relaxed);
        let ran = match thread.join() {
            Ok(result) => result,
            Err(_) => Err(anyhow::anyhow!("the integrated server thread panicked")),
        };
        let closed = closer
            .close()
            .context("closing the world's database");
        ran.and(closed)
    }
}

/// Starts the server thread (spawn area generation, then the tick loop, which generates the
/// rest of the world on demand) and makes `client` connect to it once its netcode server is
/// started: before that, connection requests would time out (netcode gives up after 3 s,
/// generation may take longer), and once it is, the chunks around the spawn are ready. If
/// the thread ends before, the client exits with an error.
///
/// Build the client app first (logging, task pools), then call this, then run it.
pub fn start(client: &mut App, settings: WorldSettings) -> anyhow::Result<IntegratedServer> {
    let WorldSettings {
        config,
        store: OpenedStore { world, closer },
    } = settings;
    // A random key per session, kept in memory: never the public dev key, which would let
    // anyone who reaches the server mint tokens (INV-20).
    let key = try_generate_key().context("generating the session's netcode key")?;
    let (client_io, server_io) = CrossbeamIo::new_pair();
    let (started, started_rx) = crossbeam_channel::bounded(1);
    let stop = Arc::new(AtomicBool::new(false));
    let thread = std::thread::Builder::new()
        .name("server".to_owned())
        .spawn({
            let stop = Arc::clone(&stop);
            move || run_server(config, world, server_io, key, stop, started)
        })
        .context("spawning the server thread")?;
    client
        .insert_resource(PendingConnection {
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
        })
        .add_systems(
            Update,
            connect_when_started.run_if(resource_exists::<PendingConnection>),
        );
    Ok(IntegratedServer {
        stop,
        thread,
        closer,
    })
}

/// Client side: the connection to make once the server thread says it has started.
#[derive(Resource)]
struct PendingConnection {
    started: Receiver<()>,
    connection: ServerConnection,
}

fn connect_when_started(
    pending: Res<'_, PendingConnection>,
    mut commands: Commands<'_, '_>,
    mut exit: MessageWriter<'_, AppExit>,
) {
    match pending.started.try_recv() {
        Err(TryRecvError::Empty) => return,
        Ok(()) => commands.insert_resource(pending.connection.clone()),
        Err(TryRecvError::Disconnected) => {
            error!("the integrated server stopped before it started");
            exit.write(AppExit::error());
        }
    }
    commands.remove_resource::<PendingConnection>();
}

/// Server side: raised by [`IntegratedServer::stop`].
#[derive(Resource)]
struct StopFlag(Arc<AtomicBool>);

fn exit_when_stopped(stop: Res<'_, StopFlag>, mut exit: MessageWriter<'_, AppExit>) {
    if stop.0.load(Ordering::Relaxed) {
        exit.write(AppExit::Success);
    }
}

/// The server thread: the dedicated server's app on an in-memory link instead of a socket.
fn run_server(
    config: ServerConfig,
    world: LoadedWorld,
    link: CrossbeamIo,
    key: Key,
    stop: Arc<AtomicBool>,
    started: Sender<()>,
) -> anyhow::Result<()> {
    info!("integrated server thread started");
    let spawn = game_server::generate_world(&config, &world)?;

    let mut app = App::new();
    game_server::add_server_plugins(&mut app, &config)
        // The host may fly whatever `allow_flight` says, at every speed level whatever
        // `max_fly_speed` says (ADR 0026 and its amendment), like "cheats allowed".
        .insert_resource(FlightPolicy {
            host: Some(PeerId::Netcode(LOCAL_CLIENT_ID)),
            ..config.flight_policy()
        })
        // The player's view distance is capped by the code ceiling, not by the default
        // `streaming_radius` (ADR 0014, amendment of 2026-12-10), like Minecraft's single
        // player; an explicitly configured `streaming_radius` still caps it.
        .insert_resource(config.integrated_streaming_limits())
        .insert_resource(StopFlag(stop))
        .add_systems(Update, exit_when_stopped)
        .insert_resource(Blocks(world.registry))
        .insert_resource(world.database);
    spawn.insert_into(&mut app);
    app.finish();
    app.cleanup();
    let server = game_server::start_netcode(
        &mut app,
        NetcodeConfig {
            protocol_id: PROTOCOL_ID,
            private_key: key,
            // Crossbeam has no socket address to check tokens against.
            server_addr_check: false,
            max_clients: 1,
            ..default()
        },
        (),
    );
    // The server-side mirror of the client's link (lightyear_crossbeam's documented setup):
    // a UDP server would spawn it when a new address writes to its socket.
    let world = app.world_mut();
    let mirror = world
        .spawn((LinkOf { endpoint: server }, Link::default(), link))
        .id();
    world.trigger(LinkStart { entity: mirror });
    world.flush();

    // The client may already be gone (window closed during generation).
    let _ = started.send(());
    info!("integrated server started");
    let exit = app.run();
    info!(?exit, "integrated server stopped");
    Ok(())
}
