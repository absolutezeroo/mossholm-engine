//! Connecting to the server. The transport is a parameter of [`spawn_client`]: UDP to a
//! server process ([`udp_transport`]) or an in-memory link to the integrated server of the
//! `game` binary ([`Transport`]). Nothing else in the client knows which transport is used:
//! chunk sync, players and input only see lightyear's client entity and the replicated
//! entities.

use crate::app_state::AppState;
use std::hash::{BuildHasher, RandomState};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::time::Duration;

use bevy::prelude::*;
use lightyear::crossbeam::CrossbeamIo;
use lightyear::prelude::client::{Client, Connect, NetcodeClient, NetcodeConfig};
use lightyear::prelude::{
    Authentication, Connected, Disconnected, DisconnectedReason, LocalAddr, PeerAddr,
    ReplicationReceiver, UdpIo,
};

/// The server to join over UDP, and the netcode client id to join as.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ServerTarget {
    pub server: SocketAddr,
    pub client_id: u64,
}

impl ServerTarget {
    /// `server` from the client settings (`connect_addr`, `VOXEL_CONNECT_ADDR`), `client_id`
    /// from `VOXEL_CLIENT_ID` if set, else a random id: two clients of one server need two.
    pub fn new(server: SocketAddr, client_id: Option<u64>) -> Self {
        // `RandomState` is seeded randomly per process: a random id without a new dependency.
        // A clash (2^-64) only refuses the second connection.
        let client_id =
            client_id.unwrap_or_else(|| RandomState::new().hash_one(std::process::id()));
        Self { server, client_id }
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

/// Connection tunables (INV-22): `Default` is the code default, the `connection` section of
/// the client's `client.ron` (`crate::settings`) overrides it.
#[derive(Resource, Clone, Debug, PartialEq)]
pub struct ConnectionSettings {
    /// First wait before a new UDP connection attempt, in ms; it doubles after each failure.
    pub first_retry_ms: u64,
    /// Longest wait between two UDP connection attempts, in ms.
    pub max_retry_ms: u64,
    /// Longest wait, once connected, for the server to send its content (step N8-5) and let the
    /// player into the world; past it the client disconnects itself. Network play and single
    /// player alike.
    pub pre_game_timeout_ms: u64,
    /// Longest wait for a LAN host's invitation (its token service, step LAN-2c), in ms:
    /// connecting, sending the code and reading the answer together.
    pub invitation_timeout_ms: u64,
    /// How long a world heard on the LAN stays listed without being heard again, in ms
    /// (hosts announce at least every 2 s, `lan_announce_interval_ms`: three chances at
    /// least; step LAN-3c).
    pub lan_world_expiry_ms: u64,
    /// How long a predicted edit waits for the server's answer before the client undoes it, in
    /// ms (`net::edits`): the server drops some requests without a word.
    pub edit_answer_timeout_ms: u64,
    /// Longest wait, once the player is in the world, for the land around it to be drawn before
    /// the loading screen goes anyway, in ms (`menu::loading`).
    pub land_timeout_ms: u64,
    /// How long the server may stay silent before the game says that it does not answer, in ms
    /// (`net::silence`).
    pub silence_notice_ms: u64,
}

impl Default for ConnectionSettings {
    /// 5 s for an edit's answer: a link silent for 3 s is dead (netcode's timeout), so on one
    /// that lives an edit sent as it fell silent is sent again and answered within those 3 s and
    /// a few round trips. Shorter, an outage the session survives would undo edits, then do them
    /// again; longer, the player goes on in a world the server does not have. 10 s for the land:
    /// a whole view at the default distance arrives in one or two, so past ten something keeps a
    /// chunk away, and the player had better see what there is. 2 s of silence: twenty answers in
    /// a row are missing, which neither loss nor a slow moment of the server does, and the link
    /// is given up after 3 s at the earliest, 15 s on the local network.
    fn default() -> Self {
        Self {
            first_retry_ms: 2_000,
            max_retry_ms: 15_000,
            pre_game_timeout_ms: 60_000,
            invitation_timeout_ms: 5_000,
            lan_world_expiry_ms: 6_000,
            edit_answer_timeout_ms: 5_000,
            land_timeout_ms: 10_000,
            silence_notice_ms: 2_000,
        }
    }
}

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
/// [`ConnectionSettings::first_retry_ms`], capped at [`ConnectionSettings::max_retry_ms`].
fn retry_delay(failures: u32, settings: &ConnectionSettings) -> Duration {
    let doublings = failures.saturating_sub(1).min(8);
    Duration::from_millis(settings.first_retry_ms)
        .saturating_mul(1 << doublings)
        .min(Duration::from_millis(settings.max_retry_ms))
}

pub fn plugin(app: &mut App) {
    app.init_resource::<ConnectionSettings>()
        .add_systems(
            Update,
            (
                connect
                    .pipe(leave_on_error)
                    .run_if(resource_exists::<ServerConnection>),
                retry
                    .pipe(leave_on_error)
                    .run_if(resource_exists::<Reconnect>),
            )
                // A connection belongs to a session (ADR 0028).
                .run_if(in_state(AppState::Session))
                .in_set(crate::schedule::ClientSet::Session),
        )
        .add_systems(
            OnExit(AppState::Session),
            forget_connection.in_set(crate::session::SessionReset),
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
    spawn_client_with(commands, auth, transport, NetcodeConfig::default())
}

/// netcode's settings for a server in the same process: neither side ever drops the other for
/// its silence (the connect token carries the timeout to the server). Silence means a lost peer
/// on a network; in one process it only means that a thread stalled (a loaded machine, a
/// window being dragged, the computer asleep), and netcode's default of 3 s then ended the
/// session, which is never retried. A server thread that really ended is seen by its handle
/// (the `game` binary's `collect_servers`).
fn in_process_config() -> NetcodeConfig {
    NetcodeConfig {
        client_timeout_secs: -1,
        ..default()
    }
}

/// [`spawn_client`] with netcode's settings.
fn spawn_client_with(
    commands: &mut Commands<'_, '_>,
    auth: Authentication,
    transport: impl Bundle,
    config: NetcodeConfig,
) -> Result<Entity> {
    let netcode = NetcodeClient::new(auth, config)?;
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
            if matches!(auth, Authentication::Token(_)) {
                commands.insert_resource(InvitationAttempt);
            } else {
                commands.insert_resource(Reconnect {
                    server,
                    auth,
                    failures: 0,
                    failed: None,
                    wait: None,
                });
            }
            // Address at debug only: no IP in info logs (INV-13).
            debug!(%server, "connecting over UDP");
        }
        Transport::InProcess(io) => {
            spawn_client_with(&mut commands, auth, io, in_process_config())?;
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

/// A connection that cannot even be tried (netcode refuses its token) ends the session: nothing
/// would ever answer, and the player would watch the loading screen for ever.
fn leave_on_error(In(result): In<Result>, mut commands: Commands<'_, '_>) {
    let Err(error) = result else {
        return;
    };
    let error = error.to_string();
    error!("cannot connect to the server: {error}");
    // Its first line: a backtrace may follow.
    let cause = error.lines().next().unwrap_or_default();
    crate::session::notify(
        &mut commands,
        format!("The game could not start a connection to the server: {cause}"),
    );
    commands.trigger(crate::session::LeaveSession);
}

/// A connection with a LAN host's invitation (step LAN-2c), until it is established: never
/// retried (the token is valid for seconds, and a retry would wait for ever on an expired
/// one); its failure ends the session with what to check.
#[derive(Resource)]
struct InvitationAttempt;

/// A session's end forgets its connection: a later one starts from its own
/// [`ServerConnection`].
fn forget_connection(mut commands: Commands<'_, '_>) {
    commands.remove_resource::<ServerConnection>();
    commands.remove_resource::<Reconnect>();
    commands.remove_resource::<InvitationAttempt>();
}

fn log_connected(
    trigger: On<'_, '_, Add<Connected>>,
    clients: Query<'_, '_, (), With<Client>>,
    mut commands: Commands<'_, '_>,
) {
    if clients.contains(trigger.entity) {
        info!("connected to the server");
        commands.remove_resource::<Reconnect>();
        commands.remove_resource::<InvitationAttempt>();
    }
}

/// Why a connection ended, or never came to be, in the player's words; the exact reason is in
/// the log.
/// netcode's own reasons come as the name of its state (lightyear 0.31.0).
fn lost_text(reason: &DisconnectedReason) -> &'static str {
    match reason {
        DisconnectedReason::ByPeer(_) => {
            "You were disconnected: the server closed the connection. It may have stopped."
        }
        DisconnectedReason::TransportError(state) if state == "ConnectionTimedOut" => {
            "You were disconnected: the server stopped answering. Check your network, then join \
             again."
        }
        // The protocol id carries the game's version: a server of another version ignores the
        // request, exactly as an absent one.
        DisconnectedReason::TransportError(state)
            if state == "ConnectionRequestTimedOut" || state == "ChallengeResponseTimedOut" =>
        {
            "Could not reach the server: it did not answer. Check its address, that it is \
             running, and that it has the same version of the game as you."
        }
        DisconnectedReason::TransportError(state) if state == "ConnectionDenied" => {
            "The server refused the connection: it is probably full. Try again later."
        }
        _ => "You were disconnected: the connection to the server was lost.",
    }
}

/// `Disconnected` is also inserted, with an unknown reason, when the client entity spawns.
/// Before the first connection over UDP, a failure schedules a new attempt; after it, a lost
/// connection ends the session (ADR 0028).
fn log_disconnected(
    trigger: On<'_, '_, Add<Disconnected>>,
    clients: Query<'_, '_, &Disconnected, With<Client>>,
    (reconnect, invitation): (
        Option<ResMut<'_, Reconnect>>,
        Option<Res<'_, InvitationAttempt>>,
    ),
    settings: Res<'_, ConnectionSettings>,
    state: Option<Res<'_, State<AppState>>>,
    mut next: Option<ResMut<'_, NextState<AppState>>>,
    requested: Option<Res<'_, crate::session::LeaveRequested>>,
    mut commands: Commands<'_, '_>,
) {
    let Ok(disconnected) = clients.get(trigger.entity) else {
        return;
    };
    if disconnected.reason == DisconnectedReason::Unknown {
        return;
    }
    let Some(mut reconnect) = reconnect else {
        if requested.is_some() {
            info!(reason = %disconnected.reason, "disconnected from the server");
        } else {
            warn!(reason = %disconnected.reason, "disconnected from the server");
        }
        if state.is_some_and(|state| *state.get() == AppState::Session)
            && let Some(next) = next.as_mut()
        {
            // A lost session returns to the title with a notice (ADR 0028); a cause the
            // client found itself (a refusal, invalid data) was noted first and wins.
            if requested.is_none() {
                let notice = if invitation.is_some() {
                    // Never connected with the host's invitation: the host's UDP port blocked
                    // (its firewall), the world full, or the token expired meanwhile.
                    "Could not join the host: check that its firewall lets the game in on \
                     private networks and that its world has room, then join again."
                } else {
                    lost_text(&disconnected.reason)
                };
                crate::session::notify(&mut commands, notice.to_owned());
            }
            next.set_if_different(AppState::Leaving);
        }
        return;
    };
    reconnect.failures = reconnect.failures.saturating_add(1);
    let delay = retry_delay(reconnect.failures, &settings);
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
    use game_net::DEFAULT_SERVER_PORT;

    use super::*;

    #[test]
    fn a_given_client_id_is_kept_else_random() {
        let server = SocketAddr::from(([192, 168, 1, 20], 6000));
        let target = ServerTarget::new(server, Some(42));
        assert_eq!((target.server, target.client_id), (server, 42));
        // Random: two processes differ; here, only that it does not panic and keeps the
        // address.
        assert_eq!(ServerTarget::new(server, None).server, server);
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
        let settings = ConnectionSettings::default();
        let secs: Vec<u64> = (1..=6)
            .map(|n| retry_delay(n, &settings).as_secs())
            .collect();
        assert_eq!(secs, [2, 4, 8, 15, 15, 15]);
        assert_eq!(
            retry_delay(u32::MAX, &settings),
            Duration::from_millis(settings.max_retry_ms)
        );
    }

    /// The reconnect logic alone: no lightyear plugin, so nothing binds a socket or talks
    /// netcode; failures are `Disconnected` inserted by hand, time advances 100 ms a frame.
    /// Step LAN-2c (review): a join with a LAN host's invitation is never retried (its token
    /// lives seconds; retries waited for ever on an expired one): a failed attempt ends the
    /// session with a notice saying what to check. Failed with the retries of a dev join.
    #[test]
    fn an_invitation_join_is_never_retried_and_its_failure_says_why() {
        use lightyear::prelude::Connecting;

        let server = SocketAddr::from(([127, 0, 0, 1], DEFAULT_SERVER_PORT));
        let token = lightyear::netcode::ConnectToken::build(server, 0, 9, [0; 32])
            .generate()
            .unwrap();
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, crate::app_state::plugin, plugin))
            .insert_state(AppState::Session)
            .init_resource::<lightyear::prelude::NetworkingMetadata>()
            .insert_resource(bevy::time::TimeUpdateStrategy::ManualDuration(
                Duration::from_millis(100),
            ))
            .insert_resource(ServerConnection {
                auth: Authentication::Token(token),
                transport: Transport::Udp(server),
            });
        app.update();
        assert!(!app.world().contains_resource::<Reconnect>());
        let first = app
            .world_mut()
            .query_filtered::<Entity, With<Client>>()
            .single(app.world())
            .unwrap();
        let world = app.world_mut();
        world.entity_mut(first).insert(Connecting);
        world.flush();
        world.entity_mut(first).insert(Disconnected {
            reason: DisconnectedReason::TransportError("ConnectionRequestTimedOut".into()),
        });
        for _ in 0..50 {
            app.update();
        }
        let clients = app
            .world_mut()
            .query_filtered::<Entity, With<Client>>()
            .iter(app.world())
            .count();
        assert!(clients <= 1, "no new attempt");
        assert_ne!(
            *app.world().resource::<State<AppState>>().get(),
            AppState::Session
        );
        let notice = app
            .world()
            .get_resource::<crate::session::MenuNotice>()
            .map(|notice| notice.0.clone())
            .unwrap_or_default();
        assert!(notice.contains("firewall"), "{notice:?}");
    }

    /// The title says it in words, never netcode's state names, and a silent server is told from
    /// one that closed.
    #[test]
    fn a_lost_connection_is_told_in_the_players_words() {
        let silent = lost_text(&DisconnectedReason::TransportError(
            "ConnectionTimedOut".to_owned(),
        ));
        let closed = lost_text(&DisconnectedReason::ByPeer(None));
        let other = lost_text(&DisconnectedReason::TransportError(
            "ConnectTokenExpired".to_owned(),
        ));
        assert!(silent.contains("stopped answering"), "{silent}");
        assert!(closed.contains("closed the connection"), "{closed}");
        for text in [silent, closed, other] {
            assert!(text.contains("disconnected"), "{text}");
            assert!(
                !text.contains("TimedOut") && !text.contains("Token"),
                "{text}"
            );
        }
    }

    /// Failed before: a server of another version, or none at the address, was "the connection
    /// was lost", of a connection that never was.
    #[test]
    fn a_connection_that_never_came_to_be_says_what_to_check() {
        let told = |state: &str| lost_text(&DisconnectedReason::TransportError(state.to_owned()));
        for state in ["ConnectionRequestTimedOut", "ChallengeResponseTimedOut"] {
            let text = told(state);
            assert!(text.contains("same version"), "{text}");
            assert!(!text.contains("lost"), "{text}");
        }
        assert!(told("ConnectionDenied").contains("full"));
        // The names are netcode's own.
        use lightyear::netcode::client::ClientState;
        for (state, name) in [
            (
                ClientState::ConnectionRequestTimedOut,
                "ConnectionRequestTimedOut",
            ),
            (
                ClientState::ChallengeResponseTimedOut,
                "ChallengeResponseTimedOut",
            ),
            (ClientState::ConnectionDenied, "ConnectionDenied"),
        ] {
            assert_eq!(format!("{state:?}"), name);
        }
    }

    /// Failed before (audit A74): the error of `connect` went to Bevy's handler, which panics,
    /// and the game closed. netcode refuses no token this client can make, so a system that
    /// fails stands for it.
    #[test]
    fn a_connection_that_cannot_be_tried_goes_back_to_the_title() {
        fn refused() -> Result {
            Err("a token netcode refuses".into())
        }
        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            crate::app_state::plugin,
            crate::session::plugin,
        ))
        .insert_state(AppState::Session)
        .add_systems(
            Update,
            refused
                .pipe(leave_on_error)
                .run_if(in_state(AppState::Session)),
        );
        for _ in 0..10 {
            app.update();
        }
        assert_eq!(
            *app.world().resource::<State<AppState>>().get(),
            AppState::Title
        );
        let notice = app.world().resource::<crate::session::MenuNotice>();
        assert!(notice.0.contains("a token netcode refuses"), "{notice:?}");
    }

    #[test]
    fn udp_retries_until_the_first_connection() {
        use lightyear::prelude::{Connecting, PeerId, RemoteId};

        let mut app = App::new();
        app.add_plugins((MinimalPlugins, crate::app_state::plugin, plugin))
            // A connection belongs to a session (ADR 0028).
            .insert_state(AppState::Session)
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
        let target = ServerTarget::new(
            SocketAddr::from(([127, 0, 0, 1], DEFAULT_SERVER_PORT)),
            None,
        );
        assert!(authentication(&target).is_err());
    }
}
