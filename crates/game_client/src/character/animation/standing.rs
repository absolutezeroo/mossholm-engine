//! A body that stands and does nothing, for a picture of it: its pose is its own, never the one the
//! character is in, which its own player's eyes bend in first person ([`super::first_person`]).

use bevy::math::Affine3A;
use game_content::animations::BodySlot;

use super::MID;
use super::clips::{BonePose, Pose};
use super::slots::Clips;

/// The bones of a body that stands, as the first moment of its clip has them.
pub struct Standing<'a> {
    clips: &'a Clips,
    pose: Pose,
}

impl<'a> Standing<'a> {
    pub fn of(clips: &'a Clips) -> Self {
        let mut pose = Pose::default();
        pose.rest(&clips.skeleton);
        pose.lay(&clips.slots.of(BodySlot::Idle).clip, 0.0, 1.0);
        Self { clips, pose }
    }

    /// Where the node `name` is in the model, a bone or the one beside it that turns by half ([`MID`]).
    /// `None` for one the clips do not move: it stays where its parent has it.
    pub fn place(&self, name: &str) -> Option<Affine3A> {
        let skeleton = &self.clips.skeleton;
        let bone_named = |name: &str| skeleton.names().position(|bone| bone == name);
        if let Some(bone) = bone_named(name) {
            return Some(skeleton.place(self.pose.bones(), bone));
        }
        let bone = bone_named(name.strip_suffix(MID)?)?;
        let (held, rest) = (self.pose.bones().get(bone)?, skeleton.rests().nth(bone)?);
        let half = BonePose {
            rotation: rest.rotation.lerp(held.rotation, 0.5),
            translation: held.translation,
        };
        Some(skeleton.under(self.pose.bones(), bone) * half.affine())
    }
}

#[cfg(test)]
mod tests {
    use bevy::prelude::*;

    use super::super::shipped_clips;
    use super::*;

    /// Every bone has a place, its head over its feet; what the clips do not move has none.
    #[test]
    fn a_body_stands_on_its_feet() {
        let clips = shipped_clips();
        let standing = Standing::of(&clips);
        for bone in clips.bones() {
            assert!(standing.place(bone).is_some(), "{bone}");
        }
        let height = |bone: &str| Vec3::from(standing.place(bone).unwrap().translation).y;
        assert!(height("head") > 1.0 && height("foot_r") < 0.4);
        assert!(standing.place("no_such_node").is_none());
    }

    /// The node beside a bone hangs from the same place, whatever the bone is turned by.
    #[test]
    fn the_node_beside_a_bone_is_where_it_is() {
        let clips = shipped_clips();
        let standing = Standing::of(&clips);
        let bone = standing.place("forearm_r").unwrap();
        let beside = standing.place(&format!("forearm_r{MID}")).unwrap();
        assert!(bone.translation.distance(beside.translation) < 1e-5);
    }
}
