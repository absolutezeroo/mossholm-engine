//! Open to LAN in the `game` binary (step LAN-1, ADR 0018 amendment of 2026-12-12): the
//! client's pause menu asks (`game_client::OpenLan`), the server thread opens its started
//! netcode server to UDP on the machine's LAN address (`game_server::lan::open_lan`) and
//! answers; the connection filter ([`LanGate`]) then lets guests through. Both sides talk over
//! two small channels and never wait for each other.

use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use bevy::log::{debug, info, warn};
use bevy::prelude::{
    App, Commands, Entity, IntoScheduleConfigs as _, On, OnExit, Res, ResMut, Resource, Update,
    World, resource_exists,
};
use crossbeam_channel::{Receiver, Sender, TrySendError};
use game_client::{AppState, LanStatus, OpenLan, SessionReset};
use lightyear::connection::shared::{ConnectionRequestHandler, DeniedReason};
use lightyear::prelude::PeerId;

/// What the client asks the server thread.
pub(crate) enum LanCommand {
    Open,
}

/// What the server thread answers.
pub(crate) enum LanReply {
    Opened(SocketAddr),
    Failed(String),
}

/// The integrated server's connection filter: the host's netcode id always connects, another
/// only once the world is open to LAN (defence in depth: a guest also needs a token signed
/// with the per-session key, from step LAN-2).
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

/// The server thread's end, with what opening needs.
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
    if matches!(*status, LanStatus::Opening | LanStatus::Open(_)) {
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
            LanReply::Opened(address) => LanStatus::Open(address),
            LanReply::Failed(reason) => LanStatus::Failed(reason),
        };
    }
}

fn forget_lan_client(mut commands: Commands<'_, '_>) {
    commands.remove_resource::<LanClient>();
}

/// The server thread: answers the client's requests (exclusive: opening binds the socket on
/// the server entity). A bind is one system call: never blocks the tick for long.
pub(crate) fn serve_lan_commands(world: &mut World) {
    let Some(lan) = world.get_resource::<LanServer>() else {
        return;
    };
    let commands: Vec<LanCommand> = lan.commands.try_iter().collect();
    for LanCommand::Open in commands {
        let Some(lan) = world.get_resource::<LanServer>() else {
            return;
        };
        let (server, port, ip_override, gate, replies) = (
            lan.server,
            lan.port,
            lan.ip,
            Arc::clone(&lan.gate),
            lan.replies.clone(),
        );
        let opened = ip_override
            .map_or_else(game_server::lan::lan_ip, Ok)
            .and_then(|ip| game_server::lan::open_lan(world, server, SocketAddr::new(ip, port)));
        let reply = match opened {
            Ok(address) => {
                gate.store(true, Ordering::Release);
                // The address only at the host's own screen: not in `info` logs.
                info!("the world is open to LAN");
                LanReply::Opened(address)
            }
            // Already open: the client shows the address again.
            Err(game_server::lan::LanError::AlreadyOpen(address)) => LanReply::Opened(address),
            Err(error) => {
                // Never an address above `debug` (a public one would name the machine).
                warn!("could not open the world to LAN: {}", error.kind());
                debug!("could not open the world to LAN: {error}");
                LanReply::Failed(error.to_string())
            }
        };
        // The client may be gone (leaving): nothing to tell then.
        let _ = replies.try_send(reply);
    }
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
}
