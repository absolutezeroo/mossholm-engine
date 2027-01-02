//! How many realms there may be beside the main one, and how long one stays open for nobody.

use bevy::prelude::Resource;
use game_sim::TICK_HZ;

/// Default ticks a realm stays open once nobody is in it nor asks for it: a minute, so that who goes out and back finds it.
pub(crate) const DEFAULT_IDLE_TICKS: u32 = 60 * TICK_HZ;
/// Default realms open at once, those on their way counted.
pub(crate) const DEFAULT_OPEN_MOST: usize = 64;
/// Default realms on their way at once: each has its generator made on the threads that make the players' chunks.
pub(crate) const DEFAULT_OPENING_AT_ONCE: usize = 2;
/// How long before one that the database did not answer for is tried again: a few seconds, as its chunks are.
pub(super) const TRIED_AGAIN_TICKS: u32 = 5 * TICK_HZ;

/// The bounds on the realms beside the main one.
#[derive(Resource, Clone, Copy, PartialEq, Eq, Debug)]
pub struct RealmLimits {
    pub idle_ticks: u32,
    pub open_most: usize,
    pub opening_at_once: usize,
}

impl Default for RealmLimits {
    fn default() -> Self {
        Self {
            idle_ticks: DEFAULT_IDLE_TICKS,
            open_most: DEFAULT_OPEN_MOST,
            opening_at_once: DEFAULT_OPENING_AT_ONCE,
        }
    }
}
