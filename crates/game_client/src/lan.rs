//! Open to LAN on the client side (steps LAN-1 and LAN-2c, ADR 0018 amendment of
//! 2026-12-12): the pause menu asks ([`OpenLan`]) and shows [`LanStatus`] (the address and
//! the access code guests type in their Multiplayer screen, any build); the `game` binary,
//! whose server thread owns the world, opens it and writes the status. The client never opens
//! a socket itself to host.

use std::net::SocketAddr;

use bevy::prelude::*;

/// The pause menu's "Open to LAN": the binary that runs the world opens it.
#[derive(Event, Clone, Copy, Debug, Default)]
pub struct OpenLan;

/// Whether the session's world is open to LAN (written by the `game` binary).
#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub enum LanStatus {
    #[default]
    Closed,
    /// Asked; the server thread has not answered yet.
    Opening,
    /// Open on this address, guests asking with this six-digit access code (both shown to
    /// the host, who gives them to the guests; step LAN-2).
    Open { address: SocketAddr, code: u32 },
    /// Could not open (the reason); it can be asked again.
    Failed(String),
}

impl LanStatus {
    /// The pause menu's line, `None` while closed.
    pub fn line(&self) -> Option<String> {
        match self {
            Self::Closed => None,
            Self::Opening => Some("Opening to LAN...".to_owned()),
            Self::Open { address, code } => Some(format!(
                "Open to LAN on {address}, access code {code:06}\n\
                 Give them only to people on your network: anyone on it can read them.\n\
                 The world's name is announced on your network.\n\
                 Guests cannot join? Allow the game in your firewall for private networks, \
                 and set this network's profile to private."
            )),
            Self::Failed(reason) => Some(format!("Could not open to LAN: {reason}")),
        }
    }
}

pub fn plugin(app: &mut App) {
    app.init_resource::<LanStatus>();
    // A session's world: closed again when the session ends (ADR 0028).
    crate::session::reset_on_leave::<LanStatus>(app);
}
