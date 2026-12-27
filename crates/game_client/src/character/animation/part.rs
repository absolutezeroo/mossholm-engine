//! What a part of a look plays (ADR 0082): the clips of its own model, one for each movement of its
//! wearer's body, as the body's own ([`super::slots`]). A part without clips is not posed at all.
//!
//! The pose of a part starts from its wearer's body, already posed this frame: [`follow_bodies`] runs after
//! [`super::animate`], and hears of the body only what it plays and how far it went.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use bevy::gltf::{Gltf, GltfNode};
use bevy::platform::collections::HashMap;
use bevy::prelude::*;
use game_content::animations::BodySlot;
use game_content::skins::PartClip;

use super::clips::{Clip, Pose, Skeleton};
use super::fades::Fades;
use super::slots::{SlotClip, Slots, clip_named, loops};
use super::{AnimationSettings, Animator, fade};

/// A part's clips move at most this many nodes of its model: they are posed for each wearer, each frame.
const MOST_BONES: usize = 32;

/// What more than the movements of a body moves in a model.
#[derive(Default)]
pub(super) struct Also<'a> {
    pub clips: Vec<&'a AnimationClip>,
    /// A node, by name.
    pub bone: Option<&'a str>,
}

impl<'a> Also<'a> {
    fn clips(&self) -> impl Iterator<Item = &'a AnimationClip> {
        self.clips.iter().copied()
    }

    fn is_empty(&self) -> bool {
        self.clips.is_empty() && self.bone.is_none()
    }
}

/// The clips of a part's model, read for the nodes they move.
#[derive(Clone, Debug)]
pub struct PartClips {
    pub(super) skeleton: Skeleton,
    pub(super) slots: Slots,
}

impl PartClips {
    /// Those `plays` names in `model`, and what is wrong with the ones that cannot be played: their
    /// movement plays its neighbour's. `None` when nothing moves.
    pub fn read(
        model: &Gltf,
        nodes: &Assets<GltfNode>,
        animations: &Assets<AnimationClip>,
        plays: &BTreeMap<BodySlot, PartClip>,
    ) -> (Option<Self>, Vec<String>) {
        Self::read_with(model, nodes, animations, plays, &Also::default())
    }

    /// As [`Self::read`], its skeleton having what `also` moves too: with some of it, a model is posed even
    /// when none of `plays` can be played.
    pub(super) fn read_with(
        model: &Gltf,
        nodes: &Assets<GltfNode>,
        animations: &Assets<AnimationClip>,
        plays: &BTreeMap<BodySlot, PartClip>,
        also: &Also<'_>,
    ) -> (Option<Self>, Vec<String>) {
        let mut problems = Vec::new();
        let mut named = Vec::new();
        for (&slot, said) in plays {
            match clip_named(model, animations, &said.clip) {
                Ok(clip) => named.push((slot, said, clip)),
                Err(problem) => {
                    problems.push(format!("{}: `{}`: {problem}", slot.name(), said.clip));
                }
            }
        }
        let skeleton = Skeleton::of(model, nodes, |name, target| {
            let mut clips = named.iter().map(|&(_, _, clip)| clip).chain(also.clips());
            also.bone == Some(name) || clips.any(|clip| clip.curves_for_target(target).is_some())
        });
        let moved = skeleton.names().count();
        if moved > MOST_BONES {
            problems.push(format!(
                "its clips move {moved} nodes, at most {MOST_BONES}: it stays still"
            ));
            return (None, problems);
        }
        let mut filled = HashMap::new();
        for (slot, said, clip) in named {
            let at = format!("{}: `{}`", slot.name(), said.clip);
            match Clip::read(clip, &skeleton) {
                Ok(clip) => {
                    if let Some(gap) = clip.gap().filter(|_| loops(slot)) {
                        problems.push(format!("{at}: it plays in a loop, but {gap}"));
                    }
                    let clip = SlotClip {
                        clip: clip.whole(&skeleton),
                        stride: said.stride,
                        fade: said.fade_ms.map(|ms| Duration::from_millis(ms.into())),
                    };
                    filled.insert(slot, Arc::new(clip));
                }
                Err(problem) => problems.push(format!("{at}: {problem}")),
            }
        }
        if filled.is_empty() && also.is_empty() {
            return (None, problems);
        }
        let idle = filled.get(&BodySlot::Idle).cloned();
        let idle = idle.unwrap_or_else(|| {
            Arc::new(SlotClip {
                clip: Clip::still(&skeleton),
                stride: None,
                fade: None,
            })
        });
        let slots = Slots::new(&filled, idle);
        (Some(Self { skeleton, slots }), problems)
    }

    /// The nodes its clips move, by name.
    pub fn bones(&self) -> impl Iterator<Item = &str> {
        self.skeleton.names()
    }
}

/// A node of a part, or of a creature, that its clips move: its `Transform` is written here, every frame.
#[derive(Component)]
pub struct PartBone;

/// On a part: what it plays, and the nodes it moves.
#[derive(Component)]
pub struct PartAnimator {
    /// The character's model it hangs from.
    wearer: Entity,
    clips: Arc<PartClips>,
    /// In the order of [`PartClips::bones`]; `None`: the model spawned without it.
    bones: Vec<Option<Entity>>,
    /// `None` until its wearer is first seen: it starts in what the body does, without coming in.
    fades: Option<Fades>,
    pose: Pose,
}

impl PartAnimator {
    pub fn new(wearer: Entity, clips: Arc<PartClips>, bones: Vec<Option<Entity>>) -> Self {
        Self {
            wearer,
            clips,
            bones,
            fades: None,
            pose: Pose::default(),
        }
    }

    /// Goes on by `seconds`, in which its wearer's body, that plays `body`, went `travelled` blocks.
    fn advance(
        &mut self,
        seconds: f32,
        (body, travelled): (BodySlot, f32),
        settings: &AnimationSettings,
    ) {
        let PartClips { skeleton, slots } = &*self.clips;
        // Two movements that share a clip are one: it goes on.
        let next = slots.owner(body);
        let fades = self.fades.get_or_insert_with(|| Fades::new(next));
        if fades.current() != next {
            fades.start(next, fade(next, slots, settings), slots);
        }
        fades.advance(seconds, travelled, slots);
        self.pose.rest(skeleton);
        fades.lay(slots, &mut self.pose);
    }
}

/// Poses each part that moves after what its wearer's body does.
pub fn follow_bodies(
    time: Res<'_, Time>,
    settings: Res<'_, AnimationSettings>,
    mut parts: Query<'_, '_, &mut PartAnimator>,
    bodies: Query<'_, '_, &Animator>,
    mut bones: Query<'_, '_, &mut Transform, With<PartBone>>,
) {
    for mut part in &mut parts {
        let Ok(body) = bodies.get(part.wearer) else {
            continue;
        };
        let played = (body.current(), body.travelled);
        part.advance(time.delta_secs(), played, &settings);
        hold(&part.bones, &part.pose, &mut bones);
    }
}

/// Holds `bones` as `pose` says, in the same order.
pub(super) fn hold(
    bones: &[Option<Entity>],
    pose: &Pose,
    places: &mut Query<'_, '_, &mut Transform, With<PartBone>>,
) {
    for (bone, held) in bones.iter().zip(pose.bones()) {
        if let Some(mut bone) = bone.and_then(|bone| places.get_mut(bone).ok()) {
            bone.rotation = held.rotation;
            bone.translation = held.translation;
        }
    }
}

#[cfg(test)]
mod tests;
