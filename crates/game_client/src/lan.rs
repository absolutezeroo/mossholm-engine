//! Open to LAN on the client side (steps LAN-1 and LAN-2c, ADR 0018 amendment of
//! 2026-12-12): the pause menu asks ([`OpenLan`]) and shows [`LanStatus`] (the address and
//! the access code guests type in their Multiplayer screen, any build); the `game` binary,
//! whose server thread owns the world, opens it and writes the status. The client never opens
//! a socket itself to host.

use std::net::SocketAddr;

use bevy::prelude::*;

use crate::texts::{Said, Texts};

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
    Failed(Said),
}

impl LanStatus {
    /// The pause menu's line, `None` while closed.
    pub fn line(&self, texts: &Texts) -> Option<String> {
        Some(match self {
            Self::Closed => return None,
            Self::Opening => texts.get("mossholm.pause.lan_opening"),
            Self::Open { address, code } => texts.say(
                "mossholm.pause.lan_opened",
                &[address, &format!("{code:06}")],
            ),
            Self::Failed(reason) => texts.say("mossholm.pause.lan_failed", &[&reason.word(texts)]),
        })
    }
}

pub fn plugin(app: &mut App) {
    app.init_resource::<LanStatus>();
    // A session's world: closed again when the session ends (ADR 0028).
    crate::session::reset_on_leave::<LanStatus>(app);
}
