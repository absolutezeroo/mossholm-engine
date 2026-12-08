//! Connecting to the server. The transport is a parameter of [`spawn_client`]: UDP to a
//! server process ([`udp_transport`]) or an in-memory link to the integrated server of the
//! `game` binary ([`Transport`]). Nothing else in the client knows which transport is used:
//! chunk sync, players and input only see lightyear's client entity and the replicated
//! entities.

use std::hash::{BuildHasher, RandomState};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::time::Duration;

use bevy::prelude::*;
use game_net::DEFAULT_SERVER_PORT;
use lightyear::crossbeam::CrossbeamIo;
use lightyear::prelude::client::{Client, Connect, NetcodeClient};
use lightyear::prelude::{
    Authentication, Connected, Disconnected, DisconnectedReason, LocalAddr, PeerAddr,
    ReplicationReceiver, UdpIo,
};

/// Environment variables read by [`ServerTarget::from_env`].
pub mod env {
    /// Server UDP address, `ip:port` (default `127.0.0.1:` + `DEFAULT_SERVER_PORT`).
    pub const SERVER_ADDR: &str = "VOXEL_SERVER_ADDR";
    /// netcode client id (`u64`, default random): two clients of one server need two ids.
    pub const CLIENT_ID: &str = "VOXEL_CLIENT_ID";
}

/// The server to join over UDP, and the netcode client id to join as.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ServerTarget {
    pub server: SocketAddr,
    pub client_id: u64,
}

impl ServerTarget {
    /// Reads [`env`] through `get` (`None`: variable not set). A set but invalid value is an
    /// error, never a silent fallback to the default.
    pub fn from_env(get: impl Fn(&str) -> Option<String>) -> anyhow::Result<Self> {
        let server = match get(env::SERVER_ADDR) {
            None => SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), DEFAULT_SERVER_PORT),
            Some(value) => value.parse().map_err(|e| {
                anyhow::anyhow!("{}={value:?}: expected ip:port ({e})", env::SERVER_ADDR)
            })?,
        };
        let client_id = match get(env::CLIENT_ID) {
            // `RandomState` is seeded randomly per process: a random id without a new
            // dependency. A clash (2^-64) only refuses the second connection.
            None => RandomState::new().hash_one(std::process::id()),
            Some(value) => value.parse().map_err(|e| {
                anyhow::anyhow!("{}={value:?}: expected a u64 ({e})", env::CLIENT_ID)
            })?,
        };
        Ok(Self { server, client_id })
    }
}

/// How this client proves itself to the server. Real connect tokens (signed by a backend,
/// ADR 0003 amended) do not exist yet, so network play needs the `dev` feature.
#[cfg(not(feature = "dev"))]
pub fn authentication(_target: &ServerTarget) -> anyhow::Result<Authentication> {
    anyhow::bail!(
        "network play needs a connect token, which this build cannot get yet: run the dev \
         client with `cargo run -p game_client --features dev`"
    )
}

/// How this client proves itself to the server. `dev` feature: a token built locally with the
/// public development key, which a dev server accepts (never a server reachable beyond the
/// machine or the LAN, INV-20).
#[cfg(feature = "dev")]
pub fn authentication(target: &ServerTarget) -> anyhow::Result<Authentication> {
    Ok(Authentication::Manual {
        server_addr: target.server,
        client_id: target.client_id,
        private_key: game_net::DEV_PRIVATE_KEY,
        protocol_id: game_net::PROTOCOL_ID,
    })
}

/// The link to the server.
#[derive(Clone)]
pub enum Transport {
    /// UDP to a server process (the standalone client). Retried while the server cannot be
    /// reached (see [`Reconnect`]).
    Udp(SocketAddr),
    /// The in-memory half of a `CrossbeamIo::new_pair()` whose other half is on a server in the
    /// same process (the integrated server of the `game` binary, ADR 0018).
    InProcess(CrossbeamIo),
}

/// What to connect to. Inserting it starts the connection ([`connect`] reads and removes it),
/// so a caller can wait (for an integrated server to start) before inserting it.
#[derive(Resource, Clone)]
pub struct ServerConnection {
    pub auth: Authentication,
    pub transport: Transport,
}

/// First wait before a new UDP connection attempt; it doubles after each failure.
const FIRST_RETRY: Duration = Duration::from_secs(2);
/// Longest wait between two UDP connection attempts.
const MAX_RETRY: Duration = Duration::from_secs(15);

/// A UDP connection that has not succeeded yet: each failure (netcode times out when nobody
/// answers, e.g. the client started before the server) schedules a new client entity.
// ponytail: only until the first connection. Reconnecting after a lost session needs the
// client's world and replicated entities reset; add it with the pre-game handshake (N7).
#[derive(Resource)]
struct Reconnect {
    server: SocketAddr,
    auth: Authentication,
    /// Failed attempts so far.
    failures: u32,
    /// The failed client entity, despawned when the next attempt spawns its own.
    failed: Option<Entity>,
    /// Real time left before the next attempt, while one is scheduled.
    wait: Option<Duration>,
}

/// Wait before the next attempt after `failures` failed ones (1 or more): doubling from
/// [`FIRST_RETRY`], capped at [`MAX_RETRY`].
fn retry_delay(failures: u32) -> Duration {
    let doublings = failures.saturating_sub(1).min(8);
    FIRST_RETRY.saturating_mul(1 << doublings).min(MAX_RETRY)
}

pub fn plugin(app: &mut App) {
    app.add_systems(
        Update,
        (
            connect.run_if(resource_exists::<ServerConnection>),
            retry.run_if(resource_exists::<Reconnect>),
        ),
    )
    .add_observer(log_connected)
    .add_observer(log_disconnected);
}

/// The transport components of a UDP link to `server`, bound to an ephemeral local port of
/// the same address family.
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

/// Spawns lightyear's client entity on `transport` (the IO components of a link: UDP, or an
/// in-memory channel to a server in the same process) and starts connecting.
pub fn spawn_client(
    commands: &mut Commands<'_, '_>,
    auth: Authentication,
    transport: impl Bundle,
) -> Result<Entity> {
    let netcode = NetcodeClient::new(auth, default())?;
    let entity = commands
        .spawn((Client, ReplicationReceiver, netcode, transport))
        .id();
    commands.trigger(Connect { entity });
    Ok(entity)
}

/// Starts the connection described by [`ServerConnection`], then removes it: the in-memory
/// transport then lives on the client entity only (its channel closes with it).
fn connect(mut commands: Commands<'_, '_>, connection: Res<'_, ServerConnection>) -> Result {
    let ServerConnection { auth, transport } = connection.clone();
    commands.remove_resource::<ServerConnection>();
    match transport {
        Transport::Udp(server) => {
            spawn_client(&mut commands, auth.clone(), udp_transport(server))?;
            commands.insert_resource(Reconnect {
                server,
                auth,
                failures: 0,
                failed: None,
                wait: None,
            });
            // Address at debug only: no IP in info logs (INV-13).
            debug!(%server, "connecting over UDP");
        }
        Transport::InProcess(io) => {
            spawn_client(&mut commands, auth, io)?;
        }
    }
    info!("connecting to the server");
    Ok(())
}

/// Counts down a scheduled attempt (real time: virtual time may be paused), then replaces the
/// failed client entity with a new one. A new entity gets a fresh connect token and socket.
fn retry(
    mut commands: Commands<'_, '_>,
    mut reconnect: ResMut<'_, Reconnect>,
    time: Res<'_, Time<Real>>,
) -> Result {
    let Some(wait) = reconnect.wait else {
        return Ok(());
    };
    let wait = wait.saturating_sub(time.delta());
    if !wait.is_zero() {
        reconnect.wait = Some(wait);
        return Ok(());
    }
    reconnect.wait = None;
    if let Some(failed) = reconnect.failed.take() {
        commands.entity(failed).despawn();
    }
    spawn_client(
        &mut commands,
        reconnect.auth.clone(),
        udp_transport(reconnect.server),
    )?;
    info!(attempt = reconnect.failures + 1, "connecting to the server");
    Ok(())
}

fn log_connected(
    trigger: On<'_, '_, Add<Connected>>,
    clients: Query<'_, '_, (), With<Client>>,
    mut commands: Commands<'_, '_>,
) {
    if clients.contains(trigger.entity) {
        info!("connected to the server");
        commands.remove_resource::<Reconnect>();
    }
}

/// `Disconnected` is also inserted, with an unknown reason, when the client entity spawns.
/// Before the first connection over UDP, a failure schedules a new attempt.
fn log_disconnected(
    trigger: On<'_, '_, Add<Disconnected>>,
    clients: Query<'_, '_, &Disconnected, With<Client>>,
    reconnect: Option<ResMut<'_, Reconnect>>,
) {
    let Ok(disconnected) = clients.get(trigger.entity) else {
        return;
    };
    if disconnected.reason == DisconnectedReason::Unknown {
        return;
    }
    let Some(mut reconnect) = reconnect else {
        warn!(reason = %disconnected.reason, "disconnected from the server");
        return;
    };
    reconnect.failures = reconnect.failures.saturating_add(1);
    let delay = retry_delay(reconnect.failures);
    reconnect.failed = Some(trigger.entity);
    reconnect.wait = Some(delay);
    warn!(
        reason = %disconnected.reason,
        attempt = reconnect.failures,
        "could not reach the server (is `cargo run -p game_server` running?); retrying in {}s",
        delay.as_secs()
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn from(vars: &[(&str, &str)]) -> anyhow::Result<ServerTarget> {
        ServerTarget::from_env(|name| {
            vars.iter()
                .find(|(n, _)| *n == name)
                .map(|(_, v)| (*v).to_owned())
        })
    }

    #[test]
    fn defaults_to_the_local_server() {
        let target = from(&[]).unwrap();
        assert_eq!(
            target.server,
            SocketAddr::from(([127, 0, 0, 1], DEFAULT_SERVER_PORT))
        );
    }

    #[test]
    fn reads_address_and_id() {
        let target = from(&[
            (env::SERVER_ADDR, "192.168.1.20:6000"),
            (env::CLIENT_ID, "42"),
        ])
        .unwrap();
        assert_eq!(target.server, SocketAddr::from(([192, 168, 1, 20], 6000)));
        assert_eq!(target.client_id, 42);
    }

    #[test]
    fn invalid_values_are_errors_not_defaults() {
        assert!(from(&[(env::SERVER_ADDR, "localhost")]).is_err());
        assert!(from(&[(env::CLIENT_ID, "-1")]).is_err());
        assert!(from(&[(env::CLIENT_ID, "")]).is_err());
    }

    #[test]
    fn udp_binds_the_server_address_family() {
        let mut world = World::new();
        let v6 = SocketAddr::from((Ipv6Addr::LOCALHOST, 5000));
        let entity = world.spawn(udp_transport(v6)).id();
        let local = world.get::<LocalAddr>(entity).unwrap().0;
        assert!(local.is_ipv6() && local.port() == 0);
        assert_eq!(world.get::<PeerAddr>(entity).unwrap().0, v6);
    }

    #[test]
    fn retry_delay_doubles_then_caps() {
        let secs: Vec<u64> = (1..=6).map(|n| retry_delay(n).as_secs()).collect();
        assert_eq!(secs, [2, 4, 8, 15, 15, 15]);
        assert_eq!(retry_delay(u32::MAX), MAX_RETRY);
    }

    /// The reconnect logic alone: no lightyear plugin, so nothing binds a socket or talks
    /// netcode; failures are `Disconnected` inserted by hand, time advances 100 ms a frame.
    #[test]
    fn udp_retries_until_the_first_connection() {
        use lightyear::prelude::{Connecting, PeerId, RemoteId};

        let mut app = App::new();
        app.add_plugins((MinimalPlugins, plugin))
            // Read by the hooks of lightyear's connection markers.
            .init_resource::<lightyear::prelude::NetworkingMetadata>()
            .insert_resource(bevy::time::TimeUpdateStrategy::ManualDuration(
                Duration::from_millis(100),
            ))
            .insert_resource(ServerConnection {
                auth: Authentication::Manual {
                    server_addr: SocketAddr::from(([127, 0, 0, 1], DEFAULT_SERVER_PORT)),
                    client_id: 1,
                    private_key: [0; 32],
                    protocol_id: 0,
                },
                transport: Transport::Udp(SocketAddr::from(([127, 0, 0, 1], DEFAULT_SERVER_PORT))),
            });
        let clients = |app: &mut App| {
            app.world_mut()
                .query_filtered::<Entity, With<Client>>()
                .iter(app.world())
                .collect::<Vec<_>>()
        };
        // What netcode does: `Connecting` on `Connect` (its hook removes the spawn-time
        // `Disconnected`), then `Disconnected` when the request times out.
        let fail = |app: &mut App, entity: Entity| {
            let world = app.world_mut();
            world.entity_mut(entity).insert(Connecting);
            // The hook removes through commands.
            world.flush();
            world.entity_mut(entity).insert(Disconnected {
                reason: DisconnectedReason::TransportError("ConnectionRequestTimedOut".into()),
            });
        };
        app.update();
        assert!(!app.world().contains_resource::<ServerConnection>());
        let [first] = clients(&mut app)[..] else {
            panic!("one client entity");
        };

        // First failure: a new attempt after 2 s, the failed entity kept until then.
        fail(&mut app, first);
        for _ in 0..15 {
            app.update();
        }
        assert_eq!(clients(&mut app), [first]);
        for _ in 0..10 {
            app.update();
        }
        let [second] = clients(&mut app)[..] else {
            panic!("the failed client is replaced");
        };
        assert_ne!(second, first);
        assert_eq!(app.world().resource::<Reconnect>().failures, 1);

        // Connected: no retry after a later disconnection.
        // As netcode inserts it: `Connected` requires the peer's id.
        app.world_mut()
            .entity_mut(second)
            .insert((RemoteId(PeerId::Server), Connected));
        app.update();
        assert!(!app.world().contains_resource::<Reconnect>());
        fail(&mut app, second);
        for _ in 0..200 {
            app.update();
        }
        assert_eq!(clients(&mut app), [second]);
    }

    #[cfg(not(feature = "dev"))]
    #[test]
    fn without_dev_there_is_no_way_to_authenticate() {
        assert!(authentication(&from(&[]).unwrap()).is_err());
    }
}
