//! Connecting to the server. The transport is a parameter of [`spawn_client`]: UDP to a
//! server process today ([`udp_transport`]); an in-process link to an integrated server
//! later. Nothing else in the client knows which transport is used: chunk sync, players and
//! input only see lightyear's client entity and the replicated entities.

use std::hash::{BuildHasher, RandomState};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

use bevy::prelude::*;
use game_net::DEFAULT_SERVER_PORT;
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

/// What `main` decided to connect to: read once by [`connect_on_startup`].
#[derive(Resource, Clone)]
pub struct ServerConnection {
    pub target: ServerTarget,
    pub auth: Authentication,
}

pub fn plugin(app: &mut App) {
    app.add_systems(
        Startup,
        connect_on_startup.run_if(resource_exists::<ServerConnection>),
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

fn connect_on_startup(
    mut commands: Commands<'_, '_>,
    connection: Res<'_, ServerConnection>,
) -> Result {
    let ServerConnection { target, auth } = connection.clone();
    spawn_client(&mut commands, auth, udp_transport(target.server))?;
    // Address and id at debug only: no IP or account id in info logs (INV-13).
    debug!(server = %target.server, client_id = target.client_id, "connecting");
    info!("connecting to the server");
    Ok(())
}

fn log_connected(trigger: On<'_, '_, Add<Connected>>, clients: Query<'_, '_, (), With<Client>>) {
    if clients.contains(trigger.entity) {
        info!("connected to the server");
    }
}

/// `Disconnected` is also inserted, with an unknown reason, when the client entity spawns.
fn log_disconnected(
    trigger: On<'_, '_, Add<Disconnected>>,
    clients: Query<'_, '_, &Disconnected, With<Client>>,
) {
    if let Ok(disconnected) = clients.get(trigger.entity)
        && disconnected.reason != DisconnectedReason::Unknown
    {
        warn!(
            reason = %disconnected.reason,
            "disconnected from the server (is `cargo run -p game_server` running?)"
        );
    }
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

    #[cfg(not(feature = "dev"))]
    #[test]
    fn without_dev_there_is_no_way_to_authenticate() {
        assert!(authentication(&from(&[]).unwrap()).is_err());
    }
}
