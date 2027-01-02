//! What a part of a look plays (ADR 0082): the clips of its own model, one for each movement of its
//! wearer's body, as the body's own ([`super::slots`]). A part without clips is not posed at all.
//!
//! The pose of a part starts from its wearer's body, already posed this frame: [`follow_bodies`] runs after
//! [`super::animate`], and hears of the body only what it plays and how far it went.

use std::collections::{BTreeMap, BTreeSet};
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
/// A model that clips are borrowed from has at most this many nodes: they are walked in the frame it is read.
const MOST_NODES: usize = 512;

/// The models that clips are borrowed from, by their paths: every node of each, walked once, or why none of its clips can be
/// played.
pub(super) struct Lent(HashMap<String, Result<Arc<Skeleton>, String>>);

impl Lent {
    pub fn new(models: Models<'_>) -> Self {
        let walked = models.others.iter().map(|(path, model)| {
            let count = model.nodes.len();
            let bones = if count > MOST_NODES {
                Err(format!("its model has {count} nodes, at most {MOST_NODES}"))
            } else {
                Ok(Arc::new(Skeleton::of(model, models.nodes, |_, _| true)))
            };
            (path.clone(), bones)
        });
        Self(walked.collect())
    }
}

/// A clip that was found.
#[derive(Clone, Copy)]
pub(super) struct Found<'a> {
    clip: &'a AnimationClip,
    /// The bones of the model it is borrowed from; none for one of the model that plays it.
    lent: Option<&'a Arc<Skeleton>>,
}

/// The same, copied out of the assets: it can be read behind the frame.
pub(super) struct Kept {
    clip: AnimationClip,
    lent: Option<Arc<Skeleton>>,
}

impl Kept {
    pub fn found(&self) -> Found<'_> {
        Found {
            clip: &self.clip,
            lent: self.lent.as_ref(),
        }
    }
}

impl<'a> Found<'a> {
    /// The clip `name` of `models`: of the one at `model`, whose bones are among `lent`, or of the body's own.
    pub fn new(
        models: Models<'a>,
        lent: &'a Lent,
        model: Option<&str>,
        name: &str,
    ) -> Result<Self, String> {
        let clip = models.find(model, name)?;
        let lent = match model {
            None => None,
            Some(path) => {
                let bones = lent.0.get(path).ok_or("its model is not loaded")?;
                Some(bones.as_ref().map_err(Clone::clone)?)
            }
        };
        Ok(Self { clip, lent })
    }

    /// This clip, copied with its keys.
    pub fn kept(&self) -> Kept {
        Kept {
            clip: self.clip.clone(),
            lent: self.lent.cloned(),
        }
    }

    /// This clip for `skeleton`, whose bones it may hold `farthest` blocks from their places at rest.
    pub fn read(&self, skeleton: &Skeleton, farthest: f32) -> Result<Clip, String> {
        match self.lent {
            None => Clip::read_within(self.clip, skeleton, farthest),
            Some(lent) => Clip::read_from(self.clip, lent, skeleton, farthest),
        }
    }
}

/// The nodes that `clips` move in the model that plays them, and `head`, one more, by name; and for each clip why it is
/// left out, if it is: a borrowed one never costs the model its own. `None` when its own move too many, and why is
/// among `problems`.
pub(super) fn bones_for(
    models: Models<'_>,
    head: Option<&str>,
    clips: &[Found<'_>],
    problems: &mut Vec<String>,
) -> Option<(Skeleton, Vec<Option<String>>)> {
    let skeleton = Skeleton::of(models.body, models.nodes, |name, target| {
        let mut own = clips.iter().filter(|clip| clip.lent.is_none());
        head == Some(name) || own.any(|own| own.clip.curves_for_target(target).is_some())
    });
    let moved = skeleton.names().count();
    if moved > MOST_BONES {
        problems.push(format!(
            "its clips move {moved} nodes, at most {MOST_BONES}: it stays still"
        ));
        return None;
    }
    if clips.iter().all(|clip| clip.lent.is_none()) {
        return Some((skeleton, vec![None; clips.len()]));
    }
    let all = Skeleton::of(models.body, models.nodes, |_, _| true);
    let there: HashSet<&str> = all.names().collect();
    let mut names: HashSet<&str> = skeleton.names().collect();
    let mut lacking = BTreeSet::new();
    let left_out = clips.iter().map(|clip| {
        let moved = clip.lent?.moved_by(clip.clip);
        let (its, others): (Vec<&str>, Vec<&str>) = moved.partition(|name| there.contains(name));
        lacking.extend(others);
        make_room(&mut names, &its)
    });
    let left_out = left_out.collect();
    for name in lacking {
        problems.push(format!(
            "a clip of another model moves `{name}`, which its own has not"
        ));
    }
    let skeleton = Skeleton::of(models.body, models.nodes, |name, _| names.contains(name));
    Some((skeleton, left_out))
}

/// Adds the nodes `more`, that a borrowed clip moves, to `names`; or why there are too many, and none is added.
fn make_room<'a>(names: &mut HashSet<&'a str>, more: &[&'a str]) -> Option<String> {
    let new = more.iter().filter(|name| !names.contains(*name)).count();
    let count = names.len() + new;
    if count > MOST_BONES {
        return Some(format!(
            "with it, its clips move {count} nodes, at most {MOST_BONES}"
        ));
    }
    names.extend(more.iter().copied());
    None
}

/// What a model plays for a movement.
#[derive(Clone, Copy)]
pub(super) struct Plays<'a> {
    pub slot: BodySlot,
    /// The clip's name, and the model it is of when it is not the model's own.
    pub clip: &'a str,
    pub model: Option<&'a str>,
    pub stride: Option<f32>,
    pub fade_ms: Option<u16>,
}

/// Each of `plays` whose clip is there, with it.
pub(super) fn find_plays<'a>(
    models: Models<'a>,
    lent: &'a Lent,
    plays: impl Iterator<Item = Plays<'a>>,
    problems: &mut Vec<String>,
) -> Vec<(Plays<'a>, Found<'a>)> {
    let mut named = Vec::new();
    for said in plays {
        match Found::new(models, lent, said.model, said.clip) {
            Ok(clip) => named.push((said, clip)),
            Err(problem) => {
                problems.push(format!("{}: `{}`: {problem}", said.slot.name(), said.clip));
            }
        }
    }
    named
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
        let mut problems = Vec::new();
        let lent = Lent::new(models);
        let named = find_plays(models, &lent, plays, &mut problems);
        let clips: Vec<Found<'_>> = named.iter().map(|&(_, clip)| clip).collect();
        let Some((skeleton, _)) = bones_for(models, None, &clips, &mut problems) else {
            return (None, problems);
        };
        let filled = fill(&named, &skeleton, &mut problems);
        if filled.is_empty() {
            return (None, problems);
        }
        (Some(Self::of(skeleton, &filled)), problems)
    }

    /// The clips `filled` for `skeleton`, held at rest where it has none to stand in.
    pub(super) fn of(skeleton: Skeleton, filled: &HashMap<BodySlot, Arc<SlotClip>>) -> Self {
        let idle = filled.get(&BodySlot::Idle).cloned();
        let idle = idle.unwrap_or_else(|| {
            Arc::new(SlotClip {
                clip: Clip::still(&skeleton),
                stride: None,
                fade: None,
            })
        });
        let slots = Slots::new(filled, idle);
        Self { skeleton, slots }
    }

    /// The nodes its clips move, by name.
    pub fn bones(&self) -> impl Iterator<Item = &str> {
        self.skeleton.names()
    }
}

/// The clips `named`, read for `skeleton`, by their movements; what is wrong with the others is among `problems`.
pub(super) fn fill(
    named: &[(Plays<'_>, Found<'_>)],
    skeleton: &Skeleton,
    problems: &mut Vec<String>,
) -> HashMap<BodySlot, Arc<SlotClip>> {
    let mut filled = HashMap::new();
    for (said, clip) in named {
        let slot = said.slot;
        let at = format!("{}: `{}`", slot.name(), said.clip);
        match clip.read(skeleton, FARTHEST) {
            Ok(clip) => {
                if let Some(gap) = clip.gap().filter(|_| loops(slot)) {
                    problems.push(format!("{at}: it plays in a loop, but {gap}"));
                }
                let clip = SlotClip {
                    clip: clip.whole(skeleton),
                    stride: said.stride,
                    fade: said.fade_ms.map(|ms| Duration::from_millis(ms.into())),
                };
                filled.insert(slot, Arc::new(clip));
            }
            Err(problem) => problems.push(format!("{at}: {problem}")),
        }
    }
    filled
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
