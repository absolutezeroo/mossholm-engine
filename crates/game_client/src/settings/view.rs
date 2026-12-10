//! What the player sees of the world.

use bevy::prelude::*;
use game_protocol::{VIEW_DISTANCE_MAX, VIEW_DISTANCE_MIN};

/// The view distance the player asks for: the horizontal radius, in chunks, of the world the
/// server streams around the player (Minecraft's render distance; sent as
/// `ClientIntent::SetViewDistance`, ADR 0014 amendment of 2026-12-10). Range 2 to 32
/// (`game_protocol::VIEW_DISTANCE_MIN..=VIEW_DISTANCE_MAX`): a value outside is clamped when
/// sent. The server grants at most its own cap (a dedicated server's `streaming_radius`, the
/// code ceiling in single player) and answers with what it grants, which the fog follows.
/// Default 8, the default `streaming_radius`.
#[derive(Resource, Clone, Copy, PartialEq, Eq, Debug)]
pub struct ViewDistance {
    pub chunks: u8,
}

impl Default for ViewDistance {
    fn default() -> Self {
        Self { chunks: 8 }
    }
}

impl ViewDistance {
    /// `chunks` within the protocol's range: what is sent to the server.
    pub fn clamped(self) -> u8 {
        self.chunks.clamp(VIEW_DISTANCE_MIN, VIEW_DISTANCE_MAX)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_request_is_clamped_to_the_protocol_range() {
        assert_eq!(ViewDistance::default().clamped(), 8);
        assert_eq!(ViewDistance { chunks: 0 }.clamped(), VIEW_DISTANCE_MIN);
        assert_eq!(ViewDistance { chunks: 200 }.clamped(), VIEW_DISTANCE_MAX);
    }
}
