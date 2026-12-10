//! [`ViewDistance`]: how far around the player this client wants the world, in chunks.

use std::fmt;
use std::ops::RangeInclusive;

use bevy::prelude::*;

/// The view distance the player asked for, in chunks (horizontal radius around the player's
/// chunk), from `client.ron`'s `view_distance` or `VOXEL_VIEW_DISTANCE`. Always within
/// [`ViewDistance::RANGE`]: the only constructor checks it.
///
/// Only a wish: the server streams within its own `streaming_radius` cap whatever the client
/// asks (INV-18, ADR 0020), and the fog follows what is actually drawn. Inserted by
/// [`ClientSettings::insert_into`](super::ClientSettings::insert_into) before any plugin is
/// built; [`Default`] is [`ViewDistance::DEFAULT`] (headless apps and tests).
#[derive(Resource, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ViewDistance(u32);

impl ViewDistance {
    /// 8 chunks (256 blocks): the server's default streaming radius, so by default the
    /// client asks for exactly what a default server sends.
    pub const DEFAULT: Self = Self(8);
    /// 2 chunks keeps the player's neighbourhood meshable (a chunk needs its 26 neighbours);
    /// 32 chunks (1024 blocks) is the server's streaming ceiling (`MAX_STREAMING_RADIUS`).
    pub const RANGE: RangeInclusive<u32> = 2..=32;

    /// `chunks` if it is within [`Self::RANGE`].
    pub fn new(chunks: u32) -> Option<Self> {
        Self::RANGE.contains(&chunks).then_some(Self(chunks))
    }

    /// The distance in chunks, within [`Self::RANGE`].
    pub fn chunks(self) -> u32 {
        self.0
    }

    /// `chunks` brought into [`Self::RANGE`] (the debug chords step through it this way).
    pub fn from_clamped(chunks: u8) -> Self {
        Self(u32::from(chunks).clamp(*Self::RANGE.start(), *Self::RANGE.end()))
    }

    /// What `ClientIntent::SetViewDistance` carries: [`Self::RANGE`] is the protocol's
    /// `VIEW_DISTANCE_MIN..=VIEW_DISTANCE_MAX` (checked by a test), so it always fits.
    pub fn clamped(self) -> u8 {
        u8::try_from(self.0).unwrap_or(game_protocol::VIEW_DISTANCE_MAX)
    }
}

impl Default for ViewDistance {
    fn default() -> Self {
        Self::DEFAULT
    }
}

impl fmt::Display for ViewDistance {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} chunks", self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_documented_range_is_accepted() {
        assert_eq!(ViewDistance::new(1), None);
        assert_eq!(ViewDistance::new(2).map(ViewDistance::chunks), Some(2));
        assert_eq!(ViewDistance::new(32).map(ViewDistance::chunks), Some(32));
        assert_eq!(ViewDistance::new(33), None);
        assert!(ViewDistance::RANGE.contains(&ViewDistance::default().chunks()));
        assert_eq!(ViewDistance::default().chunks(), 8);
    }

    #[test]
    fn the_range_is_the_protocol_range() {
        use game_protocol::{VIEW_DISTANCE_MAX, VIEW_DISTANCE_MIN};
        assert_eq!(*ViewDistance::RANGE.start(), u32::from(VIEW_DISTANCE_MIN));
        assert_eq!(*ViewDistance::RANGE.end(), u32::from(VIEW_DISTANCE_MAX));
        assert_eq!(ViewDistance::from_clamped(0).clamped(), VIEW_DISTANCE_MIN);
        assert_eq!(ViewDistance::from_clamped(200).clamped(), VIEW_DISTANCE_MAX);
        assert_eq!(ViewDistance::from_clamped(12).clamped(), 12);
    }
}
