//! What the player says of particles, whatever the packs give off ([`ParticleSettings`]).

use bevy::prelude::*;

use super::pool::MOST;
use crate::settings::fields::choices;

choices! {
    /// How many particles are shown.
    pub enum Amount {
        Off = "off";
        Reduced = "reduced";
        #[default]
        Full = "full";
    }
}

impl Amount {
    /// The share of what the packs ask for.
    #[must_use]
    pub fn share(self) -> f32 {
        match self {
            Self::Off => 0.0,
            Self::Reduced => 0.35,
            Self::Full => 1.0,
        }
    }
}

/// The `particles` section (INV-22): `Default` is the code default.
#[derive(Resource, Clone, Debug, PartialEq)]
pub struct ParticleSettings {
    pub amount: Amount,
    /// The most at once: the next ones do not come.
    pub most: usize,
    /// Blocks a player goes between two steps that are seen and heard.
    pub step_blocks: f32,
    /// How fast a player reaches the ground for it to be a landing, in blocks a second.
    pub landing_speed: f32,
    /// Milliseconds between two strikes on a block being mined.
    pub struck_ms: u32,
}

impl Default for ParticleSettings {
    fn default() -> Self {
        Self {
            amount: Amount::default(),
            most: MOST,
            step_blocks: 1.6,
            // Under a jump on the spot.
            landing_speed: 7.0,
            struck_ms: 200,
        }
    }
}
