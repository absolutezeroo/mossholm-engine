//! What a player sees of its own body in first person (ADR 0074): the body the others see, under and
//! a little behind its eyes, so that its torso hides neither its legs nor its feet. The camera never
//! follows a bone: the body is put under it.
//!
//! An arm that carries or strikes would be out of sight: it is held from the eyes instead, as its
//! pack's first-person clip says ([`Raised`]), and turns with the look. That arm is also drawn smaller
//! and nearer, by as much: it looks the same, but a wall in front of the player never hides it.

use bevy::math::Affine3A;
use bevy::prelude::*;
use game_sim::BodyMotion;

use super::clips::{BonePose, Clip, Pose, Skeleton};
use super::stance::Look;
use crate::units::to_blocks_f32;

/// How much nearer a raised arm is drawn. Its hand is a little more than a block from the eyes, which
/// come as near to a wall as half a body's width; drawn nearer, they are cut by the near plane
/// (`crate::NEAR_PLANE`).
const NEARER: f32 = 0.25;

/// An arm of a skeleton: its bones' places in a pose.
#[derive(Clone, Copy, Debug)]
pub struct Limb {
    pub upper: usize,
    /// The forearm and the hand.
    pub below: [Option<usize>; 2],
}

/// The eyes a body is seen from.
#[derive(Clone, Copy, Debug)]
pub struct Eyes {
    /// From the character's feet, along the world's axes.
    pub at: Vec3,
    pub look: Look,
    /// How far ahead of the neck, in blocks, as the character's packs say (`Poise::EyesAhead`).
    pub ahead: f32,
}

/// Where a body goes for its own eyes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    /// Of the model, from the character's feet.
    pub offset: Vec3,
    /// How large each arm is drawn, the right one first.
    pub sizes: [f32; 2],
}

/// The arms held from the eyes: where, and how much of it shows, from 0 (as the others see them) to 1.
#[derive(Clone, Debug, Default)]
pub struct Raised {
    /// As a character that stands and looks ahead holds them.
    pose: Pose,
    /// The right arm's first.
    shown: [f32; 2],
}

impl Raised {
    pub fn rest(&mut self, skeleton: &Skeleton) {
        self.pose.rest(skeleton);
        self.shown = [0.0; 2];
    }

    /// `clip` at `time` over what is there, by `weight`, for the arms it keys.
    pub fn over(&mut self, skeleton: &Skeleton, clip: &Clip, time: f32, weight: f32) {
        if weight <= 0.0 {
            return;
        }
        for (limb, shown) in skeleton.arms().into_iter().zip(&mut self.shown) {
            let Some(limb) = limb.filter(|limb| clip.keys(limb.upper)) else {
                continue;
            };
            let after = weight + *shown * (1.0 - weight);
            // Alone, it is the whole pose, however little of it shows.
            for bone in [limb.upper]
                .into_iter()
                .chain(limb.below.into_iter().flatten())
            {
                self.pose.lay_bone(bone, clip, time, weight / after);
            }
            *shown = after;
        }
    }

    /// Moves the arms with the gait by `motion` (0 to 1) of what `gait` turns them from the rest.
    pub fn follow(&mut self, skeleton: &Skeleton, gait: &Pose, motion: f32) {
        for limb in skeleton.arms().into_iter().flatten() {
            let rest = skeleton.rests().nth(limb.upper);
            if let (Some(rest), Some(walks)) = (rest, gait.bones().get(limb.upper)) {
                let turn = rest.rotation.inverse() * walks.rotation;
                self.pose
                    .turn_within(limb.upper, Quat::IDENTITY.lerp(turn, motion));
            }
        }
    }

    /// Something else takes the arms over, by `weight`.
    pub fn give_way(&mut self, weight: f32) {
        for shown in &mut self.shown {
            *shown *= 1.0 - weight;
        }
    }

    /// Puts the body posed as `pose`, facing `facing`, under `eyes`, and its raised arms in front of
    /// them. `acting`: how much the right arm strikes by a clip that was not made for its own player.
    pub fn place(
        &self,
        skeleton: &Skeleton,
        eyes: Eyes,
        facing: Quat,
        acting: f32,
        pose: &mut Pose,
    ) -> Placed {
        let faces = Affine3A::from_quat(facing);
        let neck = skeleton.head().map_or(Vec3::ZERO, |head| {
            faces.transform_point3(skeleton.place(pose.bones(), head).translation.into())
        });
        let behind = Quat::from_rotation_y(eyes.look.yaw) * (Vec3::Z * eyes.ahead);
        // The feet stay on the ground, unless the neck would come over the eyes.
        let offset = (eyes.at + behind - neck).with_y((eyes.at.y - neck.y).min(0.0));
        let model = Affine3A::from_translation(offset) * faces;

        let looks = Quat::from_euler(EulerRot::YXZ, eyes.look.yaw, eyes.look.pitch, 0.0);
        let stands = Vec3::Y * to_blocks_f32(BodyMotion::DEFAULT.eyes);
        let view = Affine3A::from_rotation_translation(looks, eyes.at)
            * Affine3A::from_translation(-stands);
        let rest: Vec<BonePose> = skeleton.rests().copied().collect();
        let mut sizes = [1.0; 2];
        let arms = skeleton.arms().into_iter().zip(self.shown);
        for ((limb, shown), (size, strikes)) in arms.zip(sizes.iter_mut().zip([acting, 0.0])) {
            let Some(limb) = limb.filter(|_| shown > 0.0 || strikes > 0.0) else {
                continue;
            };
            let (Some(&held), Some(&raised)) = (
                pose.bones().get(limb.upper),
                self.pose.bones().get(limb.upper),
            ) else {
                continue;
            };
            let hangs = model * skeleton.under(pose.bones(), limb.upper);
            let (_, turn, place) = (hangs * held.affine()).to_scale_rotation_translation();
            let seen = view * skeleton.under(&rest, limb.upper) * raised.affine();
            let (_, seen_turn, seen_place) = seen.to_scale_rotation_translation();
            let place = place.lerp(seen_place, shown);
            let drawn = Affine3A::from_rotation_translation(
                turn.lerp(seen_turn, shown),
                eyes.at + (place - eyes.at) * NEARER,
            );
            let (_, rotation, translation) =
                (hangs.inverse() * drawn).to_scale_rotation_translation();
            pose.put(
                limb.upper,
                BonePose {
                    rotation,
                    translation,
                },
            );
            // The wrist too: what the others see it do is not what this clip was drawn with.
            for bone in limb.below.into_iter().flatten() {
                pose.mix(bone, &self.pose, shown);
            }
            *size = NEARER;
        }
        Placed { offset, sizes }
    }
}

#[cfg(test)]
mod tests;
