//! A body's weight, laid over its clips (ADR 0074's additions): it leans into a start, a stop and
//! a turn, and folds when it lands from high. Made from its velocity, never from its position: a
//! player moved elsewhere at once does not lean.

use std::f32::consts::PI;

use bevy::prelude::*;

use super::clips::{Pose, Skeleton};

/// How fast the speed a body is used to joins its own (1/s): a lean lasts about as long.
const USED_TO: f32 = 7.0;
/// How fast the lean follows (1/s).
const LEAN_RATE: f32 = 18.0;
/// Radians of lean for each block per second it is not used to yet, and the most.
const LEAN: f32 = 2.5 * PI / 180.0;
const LEAN_MOST: f32 = 9.0 * PI / 180.0;
/// Downward speeds (blocks/s) at landing: up to the first, that of a jump or of a step of one
/// block, nothing shows; from the second on, all of it.
const CALM: f32 = 9.5;
const HARD: f32 = 25.0;
/// How fast it unfolds, and folds (1/s).
const UNFOLD: f32 = 7.0;
const FOLD: f32 = 30.0;
/// How far the torso folds, and how much the head keeps up.
const FOLDED: f32 = 24.0 * PI / 180.0;
const HEAD_KEEPS: f32 = 0.6;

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
    pub fn advance(&mut self, seconds: f32, velocity: Vec3, on_ground: bool) {
        let part = |rate: f32| 1.0 - (-rate * seconds).exp();
        let across = velocity.with_y(0.0);
        self.used_to += (across - self.used_to) * part(USED_TO);
        let lean = ((across - self.used_to) * LEAN).clamp_length_max(LEAN_MOST);
        self.lean += (lean - self.lean) * part(LEAN_RATE);

        if on_ground {
            let hit = ((self.falling - CALM) / (HARD - CALM)).clamp(0.0, 1.0);
            self.landing = self.landing.max(hit);
            self.falling = 0.0;
        } else {
            self.falling = self.falling.max(-velocity.y);
        }
        self.folded += (self.landing - self.folded) * part(FOLD);
        self.landing *= 1.0 - part(UNFOLD);
    }

    /// `facing`: the way the model faces. The torso leans and folds; the head keeps up part of the
    /// way; the feet stay where they are.
    pub fn lay(&self, skeleton: &Skeleton, facing: Quat, pose: &mut Pose) {
        let to = facing.inverse() * self.lean;
        let turn = Quat::from_scaled_axis(Vec3::Y.cross(to))
            * Quat::from_rotation_x(-FOLDED * self.folded);
        pose.turn(skeleton.torso(), turn);
        pose.turn(
            skeleton.head(),
            Quat::IDENTITY.lerp(turn.inverse(), HEAD_KEEPS),
        );
    }
}

#[cfg(test)]
mod tests;
