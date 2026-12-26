//! A body's weight, laid over its clips (ADR 0074's additions): it leans into a start, a stop and
//! a turn, and folds when it lands from high. Made from its velocity, never from its position: a
//! player moved elsewhere at once does not lean.

use bevy::prelude::*;
use game_content::animations::{CharacterAnimations, Poise};

use super::clips::{Pose, Skeleton};

/// How a character shows its weight, as its packs say ([`Poise`]), angles in radians.
#[derive(Clone, Copy, Debug)]
pub struct Heft {
    /// How fast the speed a body is used to joins its own (1/s): a lean lasts about as long.
    used_to: f32,
    lean_rate: f32,
    /// For each block per second it is not used to yet, and the most.
    lean: f32,
    lean_most: f32,
    /// Downward speeds (blocks/s) at landing: up to the first nothing shows, from the second on all
    /// of it.
    calm: f32,
    hard: f32,
    unfold: f32,
    fold: f32,
    /// How far the torso folds, and how much the head keeps up.
    folded: f32,
    head_keeps: f32,
}

impl Heft {
    pub fn of(said: &CharacterAnimations) -> Self {
        let angle = |poise| said.holds(poise).to_radians();
        Self {
            used_to: said.holds(Poise::LeanOutRate),
            lean_rate: said.holds(Poise::LeanInRate),
            lean: angle(Poise::Lean),
            lean_most: angle(Poise::LeanMost),
            calm: said.holds(Poise::LandCalm),
            hard: said.holds(Poise::LandHard),
            unfold: said.holds(Poise::LandRiseRate),
            fold: said.holds(Poise::LandFoldRate),
            folded: angle(Poise::LandFold),
            head_keeps: said.holds(Poise::HeadKeeps),
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Weight {
    /// The horizontal velocity the body is used to (blocks/s).
    used_to: Vec3,
    /// Which way it leans, and by how much (radians).
    lean: Vec3,
    /// The fastest it fell since it left the ground.
    falling: f32,
    /// What is left of the last landing, and how folded it is, from 0 to 1.
    landing: f32,
    folded: f32,
}

impl Weight {
    /// Goes on by `seconds` at `velocity` (blocks/s).
    pub fn advance(&mut self, seconds: f32, velocity: Vec3, on_ground: bool, heft: &Heft) {
        let part = |rate: f32| 1.0 - (-rate * seconds).exp();
        let across = velocity.with_y(0.0);
        self.used_to += (across - self.used_to) * part(heft.used_to);
        let lean = ((across - self.used_to) * heft.lean).clamp_length_max(heft.lean_most);
        self.lean += (lean - self.lean) * part(heft.lean_rate);

        if on_ground {
            let hit = ((self.falling - heft.calm) / (heft.hard - heft.calm)).clamp(0.0, 1.0);
            self.landing = self.landing.max(hit);
            self.falling = 0.0;
        } else {
            self.falling = self.falling.max(-velocity.y);
        }
        self.folded += (self.landing - self.folded) * part(heft.fold);
        self.landing *= 1.0 - part(heft.unfold);
    }

    /// `facing`: the way the model faces. The torso leans and folds; the head keeps up part of the
    /// way; the feet stay where they are.
    pub fn lay(&self, skeleton: &Skeleton, heft: &Heft, facing: Quat, pose: &mut Pose) {
        let to = facing.inverse() * self.lean;
        let turn = Quat::from_scaled_axis(Vec3::Y.cross(to))
            * Quat::from_rotation_x(-heft.folded * self.folded);
        pose.turn(skeleton.torso(), turn);
        pose.turn(
            skeleton.head(),
            Quat::IDENTITY.lerp(turn.inverse(), heft.head_keeps),
        );
    }
}

#[cfg(test)]
mod tests;
