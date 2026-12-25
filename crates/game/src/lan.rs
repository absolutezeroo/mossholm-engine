//! Open to LAN in the `game` binary (steps LAN-1 and LAN-2, ADR 0018 amendment of
//! 2026-12-12): the client's pause menu asks (`game_client::OpenLan`), the server thread
//! reserves the invitation port (TCP), opens its started netcode server to UDP on the same
//! port number (`game_server::lan::open_lan`), starts the token service with a fresh access
//! code and answers with the address and the code; the connection filter ([`LanGate`]) then
//! lets guests through. Both sides talk over two small channels and never wait for each other.

use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use bevy::log::{debug, info, warn};
use bevy::prelude::{
    App, Commands, Entity, IntoScheduleConfigs as _, Mut, On, OnExit, Res, ResMut, Resource,
    Update, World, resource_exists,
};
use crossbeam_channel::{Receiver, Sender, TrySendError};
use game_client::{AppState, LanStatus, OpenLan, SessionReset};
use game_server::lan::{
    Announcer, AnnouncerConfig, LanError, TokenLimits, TokenListener, TokenService,
    TokenServiceConfig, access_code,
};
use lightyear::connection::shared::{ConnectionRequestHandler, DeniedReason};
use lightyear::netcode::Key;
use lightyear::prelude::PeerId;

/// What the client asks the server thread.
pub(crate) enum LanCommand {
    Open,
}

/// What the server thread answers.
pub(crate) enum LanReply {
    /// Open on this UDP address; guests ask for a token with this code.
    Opened {
        address: SocketAddr,
        code: u32,
    },
    Failed(String),
}

/// The integrated server's connection filter: the host's netcode id always connects, another
/// only once the world is open to LAN (defence in depth: a guest also needs a token signed
/// with the per-session key, which only the token service hands out).
#[derive(Debug)]
pub(crate) struct LanGate {
    pub host: u64,
    pub open: Arc<AtomicBool>,
}

impl ConnectionRequestHandler for LanGate {
    fn handle_request(&self, client_id: PeerId) -> Option<DeniedReason> {
        let allowed = client_id == PeerId::Netcode(self.host) || self.open.load(Ordering::Acquire);
        (!allowed).then(|| DeniedReason::Custom("this world is not open to LAN".to_owned()))
    }
}

/// The client's end of the channels, for the session's world (removed when it ends).
#[derive(Resource)]
pub(crate) struct LanClient {
    pub commands: Sender<LanCommand>,
    pub replies: Receiver<LanReply>,
}

/// The server thread's end, with what opening needs and what it opened.
#[derive(Resource)]
pub(crate) struct LanServer {
    pub commands: Receiver<LanCommand>,
    pub replies: Sender<LanReply>,
    pub gate: Arc<AtomicBool>,
    /// The netcode server entity.
    pub server: Entity,
    /// `lan_port` (0: the OS picks).
    pub port: u16,
    /// Tests: open on this address instead of the machine's LAN address.
    pub ip: Option<IpAddr>,
    /// The session's netcode key, which signs the guests' tokens.
    pub key: Key,
    pub limits: TokenLimits,
    /// The UDP address once opened: an opening cannot be undone, so a later failure (the
    /// token service) is retried on it.
    pub udp: Option<SocketAddr>,
    /// The running token service and its code, once open. Dropped with the server app (the
    /// service's thread is joined then).
    pub invitations: Option<(TokenService, u32)>,
    /// The discovery announcer once open (step LAN-3b; none on an IPv6 LAN address, or when
    /// it could not start: guests then type the address).
    pub announcer: Option<Announcer>,
    /// The world's display name, which it announces.
    pub world_name: String,
    pub announce_interval: Duration,
}

/// The client side: asks on `OpenLan`, follows the answers, forgets them with the session.
pub fn client_plugin(app: &mut App) {
    app.add_observer(ask_to_open)
        .add_systems(Update, follow_replies.run_if(resource_exists::<LanClient>))
        .add_systems(
            OnExit(AppState::Session),
            forget_lan_client.in_set(SessionReset),
        );
}

fn ask_to_open(
    _: On<'_, '_, OpenLan>,
    client: Option<Res<'_, LanClient>>,
    mut status: ResMut<'_, LanStatus>,
) {
    let Some(client) = client else {
        return;
    };
    if matches!(*status, LanStatus::Opening | LanStatus::Open { .. }) {
        return;
    }
    *status = match client.commands.try_send(LanCommand::Open) {
        Ok(()) => LanStatus::Opening,
        Err(TrySendError::Full(_) | TrySendError::Disconnected(_)) => {
            LanStatus::Failed("the world's server does not answer".to_owned())
        }
    };
}

fn follow_replies(client: Res<'_, LanClient>, mut status: ResMut<'_, LanStatus>) {
    while let Ok(reply) = client.replies.try_recv() {
        *status = match reply {
            LanReply::Opened { address, code } => LanStatus::Open { address, code },
            LanReply::Failed(reason) => LanStatus::Failed(reason),
        };
    }
}

fn forget_lan_client(mut commands: Commands<'_, '_>) {
    commands.remove_resource::<LanClient>();
}

/// The server thread: answers the client's requests (exclusive: opening binds the socket on
/// the server entity). Two binds and a thread spawn: never blocks the tick for long.
pub(crate) fn serve_lan_commands(world: &mut World) {
    let Some(lan) = world.get_resource::<LanServer>() else {
        return;
    };
    let commands: Vec<LanCommand> = lan.commands.try_iter().collect();
    for LanCommand::Open in commands {
        world.resource_scope(|world, mut lan: Mut<'_, LanServer>| {
            let reply = match open(world, &mut lan) {
                Ok((address, code)) => LanReply::Opened { address, code },
                Err(error) => {
                    // Never an address above `debug` (a public one would name the machine).
                    warn!("could not open the world to LAN: {}", error.kind());
                    debug!("could not open the world to LAN: {error}");
                    LanReply::Failed(error.to_string())
                }
            };
            // The client may be gone (leaving): nothing to tell then.
            let _ = lan.replies.try_send(reply);
        });
    }
}

/// Announces the world open on `udp` to the local network: never a reason to close LAN when
/// it fails (guests can still type the address the host shows).
fn announce(lan: &LanServer, udp: SocketAddr) -> Option<Announcer> {
    let IpAddr::V4(source) = udp.ip() else {
        info!("the world is not announced: discovery needs an IPv4 address");
        return None;
    };
    let config = AnnouncerConfig::new(source, udp.port(), &lan.world_name, lan.announce_interval);
    Announcer::start(config)
        .inspect_err(|error| warn!("the world is not announced: {}", error.kind()))
        .ok()
}

/// The server stops: no more invitations, and the gate closes (a token handed out now could
/// not be used: netcode is stopping). Never waits: the service's thread is joined when the
/// server app is dropped.
pub(crate) fn close_lan_on_stop(lan: Option<ResMut<'_, LanServer>>) {
    let Some(lan) = lan else {
        return;
    };
    if let Some((service, _)) = lan.invitations.as_ref() {
        service.stop();
    }
    if let Some(announcer) = lan.announcer.as_ref() {
        announcer.stop();
    }
    lan.gate.store(false, Ordering::Release);
}

/// Opens the world to LAN, or answers what is already open: the invitation port first (it
/// may be taken, and the UDP opening cannot be undone), then UDP on the same port number,
/// then the token service with a fresh code, and last the gate.
fn open(world: &mut World, lan: &mut LanServer) -> Result<(SocketAddr, u32), LanError> {
    if let (Some(udp), Some((_, code))) = (lan.udp, lan.invitations.as_ref()) {
        return Ok((udp, *code));
    }
    // First, so that it cannot fail after the UDP opening (which cannot be undone).
    let code = access_code()?;
    let listener = match lan.udp {
        // UDP opened by an earlier attempt whose token service failed: same port.
        Some(udp) => TokenListener::bind(udp)?,
        None => {
            let ip = lan.ip.map_or_else(game_server::lan::lan_ip, Ok)?;
            TokenListener::bind(SocketAddr::new(ip, lan.port))?
        }
    };
    let udp = match lan.udp {
        Some(udp) => udp,
        None => {
            let address = listener.address();
            let udp = game_server::lan::open_lan(world, lan.server, address)?;
            lan.udp = Some(udp);
            udp
        }
    };
    let service = TokenService::start(
        listener,
        TokenServiceConfig {
            udp_address: udp,
            key: lan.key,
            protocol_id: game_net::PROTOCOL_ID,
            access_code: code,
            limits: lan.limits,
        },
    )?;
    lan.invitations = Some((service, code));
    lan.gate.store(true, Ordering::Release);
    lan.announcer = announce(lan, udp);
    // The address and the code only on the host's own screen: not in `info` logs.
    info!("the world is open to LAN");
    Ok((udp, code))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_lets_the_host_in_and_guests_only_once_open() {
        let open = Arc::new(AtomicBool::new(false));
        let gate = LanGate {
            host: 1,
            open: Arc::clone(&open),
        };
        assert!(gate.handle_request(PeerId::Netcode(1)).is_none());
        assert!(gate.handle_request(PeerId::Netcode(2)).is_some());
        open.store(true, Ordering::Release);
        assert!(gate.handle_request(PeerId::Netcode(2)).is_none());
    }

    /// Review of step LAN-2c: once the server stops, the gate closes and the token service
    /// hands nothing out any more (netcode is stopping: a token would be useless), without
    /// the system waiting for its thread.
    #[test]
    fn stopping_closes_the_gate_and_the_invitations() {
        use std::io::{Read, Write};
        use std::time::{Duration, Instant};

        use bevy::prelude::resource_added;
        use game_server::shutdown::Stopping;

        let listener =
            TokenListener::bind(SocketAddr::from((std::net::Ipv4Addr::LOCALHOST, 0))).unwrap();
        let address = listener.address();
        let service = TokenService::start(
            listener,
            TokenServiceConfig {
                udp_address: address,
                key: [1; 32],
                protocol_id: game_net::PROTOCOL_ID,
                access_code: 42,
                limits: TokenLimits::default(),
            },
        )
        .unwrap();
        let (_commands_tx, commands) = crossbeam_channel::bounded(1);
        let (replies, _replies_rx) = crossbeam_channel::bounded(1);
        let gate = Arc::new(AtomicBool::new(true));
        let mut app = App::new();
        app.insert_resource(LanServer {
            commands,
            replies,
            gate: Arc::clone(&gate),
            server: Entity::PLACEHOLDER,
            port: 0,
            ip: None,
            key: [1; 32],
            limits: TokenLimits::default(),
            udp: Some(address),
            invitations: Some((service, 42)),
            announcer: None,
            world_name: "World".to_owned(),
            announce_interval: Duration::from_secs(1),
        })
        .add_systems(Update, close_lan_on_stop.run_if(resource_added::<Stopping>));
        app.update();
        assert!(gate.load(Ordering::Acquire), "open while running");
        app.insert_resource(Stopping);
        let started = Instant::now();
        app.update();
        // `threads-required` in `.config/nextest.toml` gives this test the machine to itself.
        assert!(started.elapsed() < Duration::from_millis(40), "never waits");
        assert!(!gate.load(Ordering::Acquire));
        assert!(
            app.world().resource::<LanServer>().invitations.is_some(),
            "waiting for the service's thread is for the app's drop"
        );

        // The service's thread ends within its poll: no token for the right code.
        let request = game_protocol::encode_request(&game_protocol::TokenRequest::new(
            42,
            game_protocol::DeviceId([2; 16]),
        ))
        .unwrap();
        let answered = || {
            std::net::TcpStream::connect(address).is_ok_and(|mut stream| {
                let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                let mut frame = u16::try_from(request.len()).unwrap().to_be_bytes().to_vec();
                frame.extend_from_slice(&request);
                let mut reply = Vec::new();
                stream.write_all(&frame).is_ok()
                    && stream.read_to_end(&mut reply).is_ok()
                    && !reply.is_empty()
            })
        };
        let deadline = Instant::now() + Duration::from_secs(60);
        while answered() {
            assert!(Instant::now() < deadline, "no invitation once stopping");
        }
    }
}
