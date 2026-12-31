//! What a part of a look plays (ADR 0082): the clips of its own model, one for each movement of its
//! wearer's body, as the body's own ([`super::slots`]). A part without clips is not posed at all.
//!
//! The pose of a part starts from its wearer's body, already posed this frame: [`follow_bodies`] runs after
//! [`super::animate`], and hears of the body only what it plays and how far it went.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use bevy::gltf::{Gltf, GltfNode};
use bevy::platform::collections::{HashMap, HashSet};
use bevy::prelude::*;
use game_content::animations::BodySlot;
use game_content::skins::PartClip;

use super::clips::{Clip, FARTHEST, Pose, Skeleton};
use super::fades::Fades;
use super::slots::{Models, SlotClip, Slots, loops};
use super::{AnimationSettings, Animator, fade};

/// A part's clips move at most this many nodes of its model: they are posed for each wearer, each frame.
const MOST_BONES: usize = 32;

/// A clip that was found, and the model it is of when that is not the one that plays it.
#[derive(Clone, Copy)]
pub(super) struct Found<'a> {
    clip: &'a AnimationClip,
    other: Option<&'a Gltf>,
}

impl<'a> Found<'a> {
    /// The clip `name` of `models`: of the one at `model`, or of the body's own.
    pub fn new(models: Models<'a>, model: Option<&str>, name: &str) -> Result<Self, String> {
        let (clip, other) = models.find(model, name)?;
        Ok(Self { clip, other })
    }

    /// This clip for `skeleton`, whose bones it may hold `farthest` blocks from their places at rest. One of another model
    /// moves the bones of the same names, each as far from its place as it goes there.
    pub fn read(
        &self,
        skeleton: &Skeleton,
        nodes: &Assets<GltfNode>,
        farthest: f32,
    ) -> Result<Clip, String> {
        let Some(other) = self.other else {
            return Clip::read_within(self.clip, skeleton, farthest);
        };
        let there = skeleton.held_in(other, nodes);
        Ok(Clip::read_within(self.clip, &there, farthest)?.on(&there, skeleton))
    }

    /// The nodes of the other model it is of that it moves, by name; none for one of the model's own.
    fn moves_by_name(&self, nodes: &Assets<GltfNode>) -> Vec<String> {
        let Some(other) = self.other else {
            return Vec::new();
        };
        let moved = Skeleton::of(other, nodes, |_, target| {
            self.clip.curves_for_target(target).is_some()
        });
        moved.names().map(str::to_owned).collect()
    }
}

/// What a model plays for a movement.
pub(super) struct Plays<'a> {
    pub slot: BodySlot,
    /// The clip's name, and the model it is of when it is not the model's own.
    pub clip: &'a str,
    pub model: Option<&'a str>,
    pub stride: Option<f32>,
    pub fade_ms: Option<u16>,
}

/// What more than the movements of a body moves in a model.
#[derive(Default)]
pub(super) struct Also<'a> {
    pub clips: Vec<Found<'a>>,
    /// A node, by name.
    pub bone: Option<&'a str>,
}

impl Also<'_> {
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
        let models = Models {
            body: model,
            others: &HashMap::default(),
            nodes,
            animations,
        };
        let plays = plays.iter().map(|(&slot, said)| Plays {
            slot,
            clip: &said.clip,
            model: None,
            stride: said.stride,
            fade_ms: said.fade_ms,
        });
        Self::read_with(models, plays, &Also::default())
    }

    /// As [`Self::read`], its clips of any of `models`, its skeleton having what `also` moves too: with some of it, a model
    /// is posed even when none of `plays` can be played.
    pub(super) fn read_with<'a>(
        models: Models<'_>,
        plays: impl Iterator<Item = Plays<'a>>,
        also: &Also<'_>,
    ) -> (Option<Self>, Vec<String>) {
        let nodes = models.nodes;
        let mut problems = Vec::new();
        let mut named = Vec::new();
        for said in plays {
            match Found::new(models, said.model, said.clip) {
                Ok(clip) => named.push((said, clip)),
                Err(problem) => {
                    problems.push(format!("{}: `{}`: {problem}", said.slot.name(), said.clip));
                }
            }
        }
        let found = || named.iter().map(|(_, clip)| clip).chain(&also.clips);
        let by_name: HashSet<String> = found().flat_map(|clip| clip.moves_by_name(nodes)).collect();
        let skeleton = Skeleton::of(models.body, nodes, |name, target| {
            let mut own = found().filter(|clip| clip.other.is_none());
            also.bone == Some(name)
                || by_name.contains(name)
                || own.any(|own| own.clip.curves_for_target(target).is_some())
        });
        for name in &by_name {
            if !skeleton.names().any(|bone| bone == name) {
                problems.push(format!(
                    "a clip of another model moves `{name}`, which its own has not"
                ));
            }
        }
        let moved = skeleton.names().count();
        if moved > MOST_BONES {
            problems.push(format!(
                "its clips move {moved} nodes, at most {MOST_BONES}: it stays still"
            ));
            return (None, problems);
        }
        let mut filled = HashMap::new();
        for (said, clip) in named {
            let slot = said.slot;
            let at = format!("{}: `{}`", slot.name(), said.clip);
            match clip.read(&skeleton, nodes, FARTHEST) {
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
