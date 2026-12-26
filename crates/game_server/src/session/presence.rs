//! Whether the world's time passes: while someone plays, and in an empty server only where
//! `world_clock_runs_when_empty` asks for it (ADR 0052), so that players find the world as the last
//! of them left it.

use bevy::prelude::*;

use super::Sessions;
use crate::world::WorldLimits;

#[cfg(test)]
mod tests;

/// The condition the world's clock advances under. A player counts from its spawn to the end of its
/// session: one that is still loading does not.
pub(crate) fn time_passes(limits: Res<'_, WorldLimits>, sessions: Res<'_, Sessions>) -> bool {
    limits.world_clock_runs_when_empty || sessions.online() > 0
}
