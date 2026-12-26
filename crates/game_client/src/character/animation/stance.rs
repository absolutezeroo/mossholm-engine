//! Where a character's hips, torso and head point (ADR 0074's look layer): the hips follow the
//! movement, the torso and the head the look. Code, not clips: laid over them all.
//!
//! Angles are radians in `Quat::from_rotation_y`'s convention (0 faces -Z, positive to the left),
//! pitches positive up.

use std::f32::consts::{FRAC_PI_2, PI};

use bevy::prelude::*;
use game_content::animations::{CharacterAnimations, Poise};

use super::clips::{Pose, Skeleton};

/// Stepping round ends this near the look.
const ROUND: f32 = 2.0 * PI / 180.0;
/// How far past the side a movement has to go for the legs to change between forward and
/// backward: walking straight to the side, they keep to one.
const EITHER_WAY: f32 = 10.0 * PI / 180.0;

/// How far a character turns to its look, as its packs say ([`Poise`]), in radians.
#[derive(Clone, Copy, Debug)]
pub struct Turns {
    hips_most: f32,
    planted: f32,
    torso_share: f32,
    torso_most: f32,
    head_most: f32,
    pitch_most: f32,
    head_rate: f32,
}

impl Turns {
    pub fn of(said: &CharacterAnimations) -> Self {
        let angle = |poise| said.holds(poise).to_radians();
        Self {
            hips_most: angle(Poise::HipsMost),
            planted: angle(Poise::FeetPlanted),
            torso_share: said.holds(Poise::TorsoShare),
            torso_most: angle(Poise::TorsoMost),
            head_most: angle(Poise::HeadMost),
            pitch_most: angle(Poise::HeadUpMost),
            head_rate: said.holds(Poise::HeadRate),
        }
    }
}

/// Where a player looks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub yaw: f32,
    pub pitch: f32,
}

/// What a character stands on and turns to, for [`Stance::follow`].
#[derive(Clone, Copy, Debug)]
pub struct Bearing {
    /// Where it moves to; `None` when it stands or barely moves.
    pub heading: Option<f32>,
    /// `None` when nobody told where it looks: it looks where it goes.
    pub look: Option<Look>,
    /// Upright: lying along its movement, a body turns whole.
    pub upright: bool,
}

/// How a character stands: where its hips point, and its look from there.
#[derive(Clone, Copy, Debug, Default)]
pub struct Stance {
    hips: f32,
    /// From the hips to the look, as far as the torso and the head can go.
    twist: f32,
    pitch: f32,
    /// Its legs walk backward.
    backward: bool,
    /// It is stepping round, having looked too far to the side.
    stepping: bool,
    /// Faced something once: the first time it does so at once.
    placed: bool,
}

impl Stance {
    /// The way the model faces: its hips'.
    pub fn facing(&self) -> Quat {
        Quat::from_rotation_y(self.hips)
    }

    pub fn backward(&self) -> bool {
        self.backward
    }

    /// Goes on by `seconds`, the hips joining where they should point at `rate` (1/s).
    pub fn follow(&mut self, seconds: f32, bearing: Bearing, rate: f32, turns: &Turns) {
        let look = bearing.look.filter(|_| bearing.upright);
        let target = match (bearing.heading, look) {
            (Some(heading), Some(look)) => {
                self.stepping = false;
                self.walking(heading, look.yaw, turns)
            }
            (Some(heading), None) => {
                self.backward = false;
                heading
            }
            (None, Some(look)) => {
                self.backward = false;
                self.standing(look.yaw, turns)
            }
            (None, None) => self.hips,
        };
        let part = |rate: f32| {
            if self.placed {
                1.0 - (-rate * seconds).exp()
            } else {
                1.0
            }
        };
        let (hips, head) = (part(rate), part(rate * turns.head_rate));
        self.placed |= bearing.heading.is_some() || look.is_some();
        self.hips = wrapped(self.hips + wrapped(target - self.hips) * hips);

        // Held within what the neck allows before it is eased: looking right behind, from one side
        // to the other, the head comes round through the front.
        let most = turns.torso_most + turns.head_most;
        let (twist, pitch) = look.map_or((0.0, 0.0), |look| {
            let twist = wrapped(look.yaw - self.hips).clamp(-most, most);
            (twist, look.pitch.clamp(-turns.pitch_most, turns.pitch_most))
        });
        self.twist += (twist - self.twist) * head;
        self.pitch += (pitch - self.pitch) * head;
    }

    /// Where the hips point, moving to `heading` while looking to `look`.
    fn walking(&mut self, heading: f32, look: f32, turns: &Turns) -> f32 {
        let aside = wrapped(heading - look);
        let side = if self.backward {
            FRAC_PI_2 - EITHER_WAY
        } else {
            FRAC_PI_2 + EITHER_WAY
        };
        self.backward = aside.abs() > side;
        let legs = if self.backward {
            wrapped(aside + PI)
        } else {
            aside
        };
        look + legs.clamp(-turns.hips_most, turns.hips_most)
    }

    /// Where the hips point, standing while looking to `look`.
    fn standing(&mut self, look: f32, turns: &Turns) -> f32 {
        let aside = wrapped(look - self.hips).abs();
        self.stepping = aside > if self.stepping { ROUND } else { turns.planted };
        if self.stepping { look } else { self.hips }
    }

    /// The torso's and the head's turns, each from the bone under it.
    fn shares(&self, turns: &Turns) -> (f32, f32) {
        let torso = (self.twist * turns.torso_share).clamp(-turns.torso_most, turns.torso_most);
        let head = (self.twist - torso).clamp(-turns.head_most, turns.head_most);
        (torso, head)
    }

    /// Turns the torso and the head to the look, and the acting arm with them by `acting` (0 to
    /// 1). The legs never tilt.
    pub fn lay(&self, skeleton: &Skeleton, turns: &Turns, acting: f32, pose: &mut Pose) {
        let (torso, head) = self.shares(turns);
        let look = Quat::from_euler(EulerRot::YXZ, head, self.pitch, 0.0);
        pose.turn(skeleton.torso(), Quat::from_rotation_y(torso));
        pose.turn(skeleton.head(), look);
        pose.turn(skeleton.acting_arm(), Quat::IDENTITY.lerp(look, acting));
    }
}

/// `angle` brought between half a turn to the right and half a turn to the left.
fn wrapped(angle: f32) -> f32 {
    (angle + PI).rem_euclid(2.0 * PI) - PI
}

#[cfg(test)]
mod tests;
