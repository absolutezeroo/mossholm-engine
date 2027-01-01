//! What the player says of particles, whatever the packs give off ([`ParticleSettings`]).

use bevy::prelude::*;
use game_content::particles::{Effect, Matters};

use crate::fields::choices;
use crate::shading::particles::MAX_DRAWN;

/// The most particles at once.
pub(crate) const MOST: usize = MAX_DRAWN;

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

choices! {
    /// How much particles that shine do.
    pub enum Shine {
        /// None adds its light to what is behind it, nor changes its picture as it goes.
        Steady = "steady";
        /// Half as bright, and pictures that change slowly.
        Soft = "soft";
        #[default]
        Full = "full";
    }
}

impl Shine {
    /// What is left of the light of its own a particle has, `glow` being the share of it.
    #[must_use]
    pub fn glow(self, glow: f32) -> f32 {
        match self {
            Self::Steady => glow.min(0.4),
            Self::Soft => glow * 0.6,
            Self::Full => glow,
        }
    }

    /// What is left of what one that adds its light adds.
    #[must_use]
    pub fn added(self) -> f32 {
        match self {
            Self::Soft => 0.5,
            // Steady, it is drawn over what is behind.
            Self::Steady | Self::Full => 1.0,
        }
    }

    /// How many images a second one goes through, that would `rate`: more than three may harm who is
    /// sensitive to flashes.
    #[must_use]
    pub fn images(self, rate: f32) -> f32 {
        match self {
            Self::Steady => 0.0,
            Self::Soft => rate.min(3.0),
            Self::Full => rate,
        }
    }
}

/// The `particles` section (INV-22): `Default` is the code default.
#[derive(Resource, Clone, Debug, PartialEq)]
pub struct ParticleSettings {
    pub amount: Amount,
    pub shine: Shine,
    /// The most at once: the next ones do not come.
    pub most: usize,
    /// The share of `most` that what only decorates fills, near; half of it at the farthest it is seen from.
    pub decor_share: f32,
    /// The share of `most` that only warnings fill.
    pub kept_for_warnings: f32,
    /// Blocks a player goes between two steps that are seen and heard.
    pub step_blocks: f32,
    /// How fast a player reaches the ground for it to be a landing, in blocks a second.
    pub landing_speed: f32,
    /// Milliseconds between two strikes on a block being mined.
    pub struck_ms: u32,
}

impl ParticleSettings {
    /// The share shown of what the packs ask for: warnings are never thinned, only turned off.
    #[must_use]
    pub fn share(&self, matters: Matters) -> f32 {
        match (self.amount, matters) {
            (Amount::Reduced, Matters::Warning) => 1.0,
            (amount, _) => amount.share(),
        }
    }

    /// How many of `most` there may be for one more of `effect` to come, `away` from the eye.
    #[must_use]
    pub fn room(&self, most: usize, effect: &Effect, away: f32) -> usize {
        let events = 1.0 - self.kept_for_warnings;
        let share = match effect.matters {
            Matters::Warning => 1.0,
            Matters::Event => events,
            Matters::Decor => {
                let far = (away / effect.seen_from.max(1.0)).clamp(0.0, 1.0);
                (self.decor_share * (1.0 - far / 2.0)).min(events)
            }
        };
        (most as f32 * share).round() as usize
    }

    /// Of the places of `most` kept for the warnings, those that are for the first particles of each alone: a third.
    #[must_use]
    pub fn first_signs(&self, most: usize) -> usize {
        (most as f32 * self.kept_for_warnings / 3.0).round() as usize
    }
}

impl Default for ParticleSettings {
    fn default() -> Self {
        Self {
            amount: Amount::default(),
            shine: Shine::default(),
            most: MOST,
            decor_share: 0.6,
            kept_for_warnings: 0.1,
            step_blocks: 1.6,
            // Under a jump on the spot.
            landing_speed: 7.0,
            struck_ms: 200,
        }
    }
}
