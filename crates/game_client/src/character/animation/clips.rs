//! The clips of a character's model, read once into tables, and the pose they are laid in, one
//! over another (ADR 0074). Pure: no entity, no clock.

use std::sync::Arc;

use bevy::animation::{AnimationTargetId, animated_field};
use bevy::asset::uuid::Uuid;
use bevy::gltf::{Gltf, GltfNode};
use bevy::math::Affine3A;
use bevy::platform::collections::HashSet;
use bevy::prelude::*;
use game_content::skins::SkinsDef;

use super::first_person::Limb;

/// Samples a second of a clip's table: fine enough that a sharp turn at a key is cut by a degree
/// or two, for a few milliseconds.
const RATE: f32 = 240.0;
/// A clip lasts at most this long: its table is made whole when the model loads.
const LONGEST: f32 = 10.0;
/// How far from its place at rest a clip may hold a bone, in blocks: a player is never shown where
/// it is not.
pub const FARTHEST: f32 = 1.0;
/// How far apart the ends of a loop may be, in degrees and in blocks, before it is told.
const GAP: (f32, f32) = (5.0, 0.05);
/// How far another body may turn a bone at rest from where the character does, in degrees: the clips say
/// how a bone is turned, whatever its rest.
const TURNED: f32 = 1.0;

/// What a bone hangs from takes more than this share of its volume: what is flattened cannot be turned back.
const NO_SIZE: f32 = 1e-9;

/// `turn` as a rotation, if it is one but for its length.
fn unit(turn: Quat) -> Option<Quat> {
    Vec4::from(turn).try_normalize().map(Quat::from_vec4)
}

/// How a bone is held, from its parent.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BonePose {
    pub rotation: Quat,
    pub translation: Vec3,
}

/// A bone the clips move.
#[derive(Clone, Debug)]
struct Bone {
    name: String,
    target: AnimationTargetId,
    rest: BonePose,
    /// An action turns it from where the layers below hold it, instead of taking it over.
    core: bool,
    /// The bone it hangs from, before it in the skeleton, and where the nodes between them put it.
    parent: Option<usize>,
    from: Affine3A,
}

/// The bones of a model that its clips move. A clip's tracks and a pose follow their order.
#[derive(Clone, Debug, Default)]
pub struct Skeleton {
    bones: Vec<Bone>,
    roles: Roles,
}

/// Where the bones that more than the clips turn are among a skeleton's, as the character's file says
/// (`Anatomy`): none for a part's.
#[derive(Clone, Debug, Default)]
struct Roles {
    torso: Option<usize>,
    head: Option<usize>,
    /// The right one, then the left one.
    arms: [Option<Limb>; 2],
}

impl Skeleton {
    /// Those of the character `def` in `gltf`, held as the model is at rest.
    pub fn read(gltf: &Gltf, nodes: &Assets<GltfNode>, def: &SkinsDef) -> Self {
        let mut skeleton = Self::named(gltf, nodes, &def.bones);
        let said = &def.anatomy;
        for bone in &mut skeleton.bones {
            bone.core = said.core.contains(&bone.name);
        }
        let place = |name: &String| skeleton.names().position(|bone| bone == name);
        let arm = |bones: &[String]| {
            let (upper, below) = bones.split_first()?;
            Some(Limb {
                upper: place(upper)?,
                below: below.iter().filter_map(place).collect(),
            })
        };
        let roles = Roles {
            torso: said.torso.as_ref().and_then(place),
            head: said.head.as_ref().and_then(place),
            arms: [arm(&said.right_arm), arm(&said.left_arm)],
        };
        Self { roles, ..skeleton }
    }

    fn named(gltf: &Gltf, nodes: &Assets<GltfNode>, bones: &[String]) -> Self {
        Self::of(gltf, nodes, |name, _| bones.iter().any(|bone| bone == name))
    }

    /// Those of `gltf` that are `wanted`, by their name and what its clips know them by.
    pub fn of(
        gltf: &Gltf,
        nodes: &Assets<GltfNode>,
        wanted: impl Fn(&str, AnimationTargetId) -> bool,
    ) -> Self {
        let below: HashSet<_> = (gltf.nodes.iter().filter_map(|node| nodes.get(node)))
            .flat_map(|node| node.children.iter().map(Handle::id))
            .collect();
        let tops = gltf.nodes.iter().filter(|node| !below.contains(&node.id()));
        let mut tops: Vec<_> = tops.filter_map(|node| nodes.get(node)).collect();
        // Those a clip moves are looked through first, from the end; a model without clips has none.
        tops.sort_by_key(|node| node.is_animation_root);
        // A clip names a bone by the path to it, as the loader does.
        let mut open: Vec<(Vec<String>, &GltfNode, Option<usize>, Affine3A)> = tops
            .into_iter()
            .map(|node| (vec![node.name.clone()], node, None, Affine3A::IDENTITY))
            .collect();
        let mut found = Vec::new();
        let mut names = HashSet::new();
        while let Some((path, node, parent, from)) = open.pop() {
            let mut hangs = (parent, from * node.transform.compute_affine());
            let target = AnimationTargetId::from_iter(&path);
            if wanted(&node.name, target) && names.insert(node.name.clone()) {
                found.push(Bone {
                    name: node.name.clone(),
                    target,
                    rest: BonePose {
                        rotation: node.transform.rotation,
                        translation: node.transform.translation,
                    },
                    core: false,
                    parent,
                    from,
                });
                hangs = (Some(found.len() - 1), Affine3A::IDENTITY);
            }
            for child in node.children.iter().filter_map(|child| nodes.get(child)) {
                let mut path = path.clone();
                path.push(child.name.clone());
                open.push((path, child, hangs.0, hangs.1));
            }
        }
        Self {
            bones: found,
            roles: Roles::default(),
        }
    }

    /// These bones as the clips of `gltf` name them: by its own paths, which an editor may have put
    /// under a node of its own. A bone it lacks is moved by none of its clips.
    pub fn in_model(&self, gltf: &Gltf, nodes: &Assets<GltfNode>) -> Self {
        let names: Vec<_> = self.names().map(str::to_owned).collect();
        let there = Self::named(gltf, nodes, &names);
        let nowhere = AnimationTargetId(Uuid::nil());
        let bones = self.bones.iter().map(|bone| Bone {
            target: (there.bones.iter())
                .find(|other| other.name == bone.name)
                .map_or(nowhere, |other| other.target),
            ..bone.clone()
        });
        Self {
            bones: bones.collect(),
            roles: self.roles.clone(),
        }
    }

    /// These bones as the body `gltf` holds them, in the same order; or why the clips of these cannot play
    /// on it: a bone that is not there, hangs from another, or is turned otherwise at rest.
    pub fn of_body(&self, gltf: &Gltf, nodes: &Assets<GltfNode>) -> Result<Self, String> {
        let names: Vec<_> = self.names().map(str::to_owned).collect();
        self.held_as(&Self::named(gltf, nodes, &names))
    }

    fn held_as(&self, body: &Self) -> Result<Self, String> {
        fn above<'a>(skeleton: &'a Skeleton, bone: &Bone) -> Option<&'a str> {
            Some(skeleton.bones.get(bone.parent?)?.name.as_str())
        }
        let bones = self.bones.iter().map(|bone| {
            let name = &bone.name;
            let found = (body.bones.iter().find(|other| other.name == *name))
                .ok_or_else(|| format!("its model has no bone `{name}`"))?;
            let (from, expected) = (above(body, found), above(self, bone));
            if from != expected {
                return Err(format!(
                    "its bone `{name}` hangs from {from:?}, expected {expected:?}"
                ));
            }
            let turned = found.rest.rotation.angle_between(bone.rest.rotation);
            if turned.to_degrees() > TURNED {
                return Err(format!(
                    "its bone `{name}` is turned by {:.0} degrees at rest from the character's",
                    turned.to_degrees()
                ));
            }
            Ok(Bone {
                rest: found.rest,
                from: found.from,
                ..bone.clone()
            })
        });
        Ok(Self {
            bones: bones.collect::<Result<_, _>>()?,
            roles: self.roles.clone(),
        })
    }

    /// The names of those that `clip`, of this model, moves.
    pub fn moved_by(&self, clip: &AnimationClip) -> impl Iterator<Item = &str> {
        let moved = self
            .bones
            .iter()
            .filter(move |bone| clip.curves_for_target(bone.target).is_some());
        moved.map(|bone| bone.name.as_str())
    }

    /// The nearest of the bones of `among` that the bone at `bone` hangs from, by name.
    fn above(&self, bone: usize, among: &Self) -> Option<&str> {
        let mut parent = self.bones.get(bone)?.parent;
        while let Some(above) = parent.and_then(|parent| self.bones.get(parent)) {
            if among.names().any(|name| name == above.name) {
                return Some(&above.name);
            }
            parent = above.parent;
        }
        None
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.bones.iter().map(|bone| bone.name.as_str())
    }

    /// How each bone is held at rest.
    pub fn rests(&self) -> impl Iterator<Item = &BonePose> {
        self.bones.iter().map(|bone| &bone.rest)
    }

    /// Where the bone that carries the head and the arms is in a pose.
    pub fn torso(&self) -> Option<usize> {
        self.roles.torso
    }

    pub fn head(&self) -> Option<usize> {
        self.roles.head
    }

    /// The first bone of the arm that mines and holds.
    pub fn acting_arm(&self) -> Option<usize> {
        self.arms()[0].map(|arm| arm.upper)
    }

    /// The right arm, then the left one.
    pub fn arms(&self) -> [Option<&Limb>; 2] {
        self.roles.arms.each_ref().map(Option::as_ref)
    }

    /// Where the bone at `bone` is in the model, held as `pose` says.
    pub fn place(&self, pose: &[BonePose], bone: usize) -> Affine3A {
        let held = pose.get(bone).map_or(Affine3A::IDENTITY, BonePose::affine);
        self.under(pose, bone) * held
    }

    /// Where the bone at `bone` hangs from: what its own pose is counted from.
    pub fn under(&self, pose: &[BonePose], bone: usize) -> Affine3A {
        let Some(bone) = self.bones.get(bone) else {
            return Affine3A::IDENTITY;
        };
        // Each parent comes before.
        let parent = bone.parent.map(|parent| self.place(pose, parent));
        parent.unwrap_or(Affine3A::IDENTITY) * bone.from
    }
}

/// What a clip says of one bone: nothing of a channel it does not key. The samples are shared by the
/// bodies that play it.
#[derive(Clone, Debug, Default)]
struct Track {
    rotation: Option<Arc<[Quat]>>,
    translation: Option<Arc<[Vec3]>>,
}

/// A clip, sampled evenly from its start to its end.
#[derive(Clone, Debug)]
pub struct Clip {
    length: f32,
    /// Steps between two samples over the whole clip.
    steps: f32,
    tracks: Vec<Track>,
}

impl Clip {
    /// `clip` for `skeleton`, or why it cannot be played.
    pub fn read(clip: &AnimationClip, skeleton: &Skeleton) -> Result<Self, String> {
        Self::read_within(clip, skeleton, FARTHEST)
    }

    /// The same, for a body whose bones may be held `farthest` blocks from their places at rest.
    pub fn read_within(
        clip: &AnimationClip,
        skeleton: &Skeleton,
        farthest: f32,
    ) -> Result<Self, String> {
        let read = Self::sampled(clip, skeleton)?;
        read.check(skeleton, farthest)?;
        Ok(read)
    }

    /// `clip`, made for the bones of another model that `other` is, for those of the same names of `skeleton`, which may be held
    /// `farthest` blocks from their places at rest; or why it cannot be played.
    pub fn read_from(
        clip: &AnimationClip,
        other: &Skeleton,
        skeleton: &Skeleton,
        farthest: f32,
    ) -> Result<Self, String> {
        let read = Self::sampled(clip, other)?.carried(other, skeleton)?;
        read.check(skeleton, farthest)?;
        Ok(read)
    }

    /// This clip of `other` for the bones of the same names of `skeleton`: seen from the whole model, each turns and goes
    /// from its place at rest as it does there, however the two hold it at rest and whichever way its own axes point. Or
    /// why it cannot be: a bone that it moves hangs from another.
    fn carried(&self, other: &Skeleton, skeleton: &Skeleton) -> Result<Self, String> {
        let rested = |skeleton: &Skeleton| -> Vec<BonePose> {
            let rests = skeleton.rests().map(|rest| BonePose {
                rotation: unit(rest.rotation).unwrap_or(Quat::IDENTITY),
                ..*rest
            });
            rests.collect()
        };
        let (rests, others) = (rested(skeleton), rested(other));
        let tracks = skeleton.bones.iter().enumerate().map(|(at, bone)| {
            let name = &bone.name;
            let there = (other.bones.iter().zip(&self.tracks).enumerate())
                .find(|(_, (other, _))| other.name == *name)
                .filter(|(_, (_, track))| track.rotation.is_some() || track.translation.is_some());
            let Some((place, (held, track))) = there else {
                return Ok(Track::default());
            };
            let (from, expected) = (other.above(place, skeleton), skeleton.above(at, skeleton));
            if from != expected {
                return Err(format!(
                    "its bone `{name}` hangs from {from:?}, expected {expected:?}"
                ));
            }
            let (its, own) = (other.under(&others, place), skeleton.under(&rests, at));
            let sound =
                |from: &Affine3A| from.is_finite() && from.matrix3.determinant().abs() > NO_SIZE;
            if !(sound(&its) && sound(&own)) {
                return Err(format!("its bone `{name}` hangs from what has no size"));
            }
            // From what it hangs from there to what it hangs from here, by the whole model.
            let across = own.inverse() * its;
            // Mirrored both ways, a turn is the same turn.
            let mut way = across.matrix3;
            if way.determinant() < 0.0 {
                way = -way;
            }
            let (_, before, _) = Affine3A::from_mat3(way.into()).to_scale_rotation_translation();
            let rest = |pose: BonePose| unit(pose.rotation).unwrap_or(Quat::IDENTITY);
            let after = rest(held.rest).inverse() * before.inverse() * rest(bone.rest);
            let turns = |turns: &Arc<[Quat]>| {
                let turns = turns.iter().map(|turn| before * *turn * after);
                // What is no number stays none: it is refused as in any clip.
                turns.map(|turn| unit(turn).unwrap_or(Quat::NAN)).collect()
            };
            let places = |places: &Arc<[Vec3]>| {
                let moved = places.iter().map(|place| *place - held.rest.translation);
                moved
                    .map(|by| bone.rest.translation + across.transform_vector3(by))
                    .collect()
            };
            Ok(Track {
                rotation: track.rotation.as_ref().map(turns),
                translation: track.translation.as_ref().map(places),
            })
        });
        Ok(Self {
            tracks: tracks.collect::<Result<_, _>>()?,
            ..*self
        })
    }

    /// `clip` for the bones of `skeleton`, whatever it says of them.
    fn sampled(clip: &AnimationClip, skeleton: &Skeleton) -> Result<Self, String> {
        let length = clip.duration();
        if !(length > 0.0 && length <= LONGEST) {
            return Err(format!("it lasts {length} s, at most {LONGEST}"));
        }
        let steps = (length * RATE).round().max(1.0);
        let times = || (0..=steps as u32).map(|step| step as f32 / steps * length);
        let tracks = skeleton.bones.iter().map(|bone| Track {
            // The first missing sample ends it: a channel is keyed for the whole clip or not.
            rotation: times()
                .map(|at| {
                    let turn = animated_field!(Transform::rotation);
                    clip.sample_clamped(turn, bone.target, at)
                })
                .collect(),
            translation: times()
                .map(|at| {
                    let place = animated_field!(Transform::translation);
                    clip.sample_clamped(place, bone.target, at)
                })
                .collect(),
        });
        Ok(Self {
            length,
            steps,
            tracks: tracks.collect(),
        })
    }

    /// Holds `skeleton` at rest.
    pub fn still(skeleton: &Skeleton) -> Self {
        let empty = Self {
            length: 1.0,
            steps: 1.0,
            tracks: vec![Track::default(); skeleton.bones.len()],
        };
        empty.whole(skeleton)
    }

    /// This clip of `from` for `to`, the same bones as another body holds them: a bone it moves goes as far
    /// from its place there.
    pub fn on(&self, from: &Skeleton, to: &Skeleton) -> Self {
        let bones = self.tracks.iter().zip(&from.bones).zip(&to.bones);
        let tracks = bones.map(|((track, from), to)| {
            let by = to.rest.translation - from.rest.translation;
            let moved = |places: &Arc<[Vec3]>| places.iter().map(|place| *place + by).collect();
            Track {
                rotation: track.rotation.clone(),
                translation: if by == Vec3::ZERO {
                    track.translation.clone()
                } else {
                    track.translation.as_ref().map(moved)
                },
            }
        });
        Self {
            tracks: tracks.collect(),
            ..*self
        }
    }

    /// This clip, holding at rest what it does not key: no bone is left where the last clip had it.
    pub fn whole(mut self, skeleton: &Skeleton) -> Self {
        let samples = self.steps as usize + 1;
        for (track, bone) in self.tracks.iter_mut().zip(&skeleton.bones) {
            (track.rotation).get_or_insert_with(|| vec![bone.rest.rotation; samples].into());
            (track.translation).get_or_insert_with(|| vec![bone.rest.translation; samples].into());
        }
        self
    }

    fn check(&self, skeleton: &Skeleton, farthest: f32) -> Result<(), String> {
        let mut keyed = false;
        for (track, bone) in self.tracks.iter().zip(&skeleton.bones) {
            keyed |= track.rotation.is_some() || track.translation.is_some();
            let turns = track.rotation.iter().flat_map(|turns| turns.iter());
            let places = track.translation.iter().flat_map(|places| places.iter());
            if !turns.clone().all(|turn| turn.is_finite())
                || !places.clone().all(|place| place.is_finite())
            {
                return Err(format!("it holds `{}` by no number", bone.name));
            }
            let far = |place: &Vec3| place.distance(bone.rest.translation) > farthest;
            if places.clone().any(far) {
                return Err(format!(
                    "it holds `{}` more than {farthest} block(s) from its place",
                    bone.name
                ));
            }
        }
        if keyed {
            Ok(())
        } else {
            Err("it moves none of the bones".to_owned())
        }
    }

    /// Where its two ends are apart, if they are: in a loop, a jolt at each turn.
    pub fn gap(&self) -> Option<String> {
        fn ends<T: Copy>(samples: Option<&[T]>) -> Option<(T, T)> {
            Some((*samples?.first()?, *samples?.last()?))
        }
        let (most_turn, most_way) = GAP;
        self.tracks.iter().find_map(|track| {
            let turn = ends(track.rotation.as_deref())
                .map_or(0.0, |(first, last)| first.angle_between(last).to_degrees());
            let way = ends(track.translation.as_deref())
                .map_or(0.0, |(first, last)| first.distance(last));
            (turn > most_turn || way > most_way)
                .then(|| format!("its ends are {turn:.0} degrees and {way:.2} blocks apart"))
        })
    }

    /// Whether it says anything of the bone at `bone`.
    pub fn keys(&self, bone: usize) -> bool {
        (self.tracks.get(bone))
            .is_some_and(|track| track.rotation.is_some() || track.translation.is_some())
    }

    /// Seconds from its start to its end.
    pub fn length(&self) -> f32 {
        self.length
    }

    /// The samples around `time` in `samples`, mixed.
    fn sample<T: Copy>(&self, samples: &[T], time: f32, mix: impl Fn(T, T, f32) -> T) -> Option<T> {
        let at = (time / self.length * self.steps).clamp(0.0, self.steps);
        let first = samples.get(at as usize)?;
        let second = samples.get(at as usize + 1).unwrap_or(first);
        Some(mix(*first, *second, at.fract()))
    }
}

/// How every bone of a skeleton is held, built again each frame from the rest up.
#[derive(Clone, Debug, Default)]
pub struct Pose(Vec<BonePose>);

impl Pose {
    pub fn rest(&mut self, skeleton: &Skeleton) {
        self.0.clear();
        self.0.extend(skeleton.bones.iter().map(|bone| bone.rest));
    }

    /// `clip` at `time` over what is there, on the bones it keys, by `weight` (0 to 1).
    pub fn lay(&mut self, clip: &Clip, time: f32, weight: f32) {
        for (bone, track) in self.0.iter_mut().zip(&clip.tracks) {
            bone.lay(clip, track, time, weight);
        }
    }

    /// An action over what is there: the limbs `clip` keys follow it, and the core bones turn by what
    /// it says from where the layers below hold it.
    pub fn act(&mut self, skeleton: &Skeleton, clip: &Clip, time: f32, weight: f32) {
        let bones = self.0.iter_mut().zip(&clip.tracks).zip(&skeleton.bones);
        for ((held, track), bone) in bones {
            if bone.core {
                held.add(bone.rest, clip, track, time, weight);
            } else {
                held.lay(clip, track, time, weight);
            }
        }
    }

    /// What `clip` turns and moves from the rest, by `weight`, added to what is there.
    pub fn add(&mut self, skeleton: &Skeleton, clip: &Clip, time: f32, weight: f32) {
        let bones = self.0.iter_mut().zip(&clip.tracks).zip(&skeleton.bones);
        for ((held, track), bone) in bones {
            held.add(bone.rest, clip, track, time, weight);
        }
    }

    /// Turns a bone by `turn`, about the axes of the bone it hangs from.
    pub fn turn(&mut self, bone: Option<usize>, turn: Quat) {
        if let Some(held) = bone.and_then(|bone| self.0.get_mut(bone)) {
            held.rotation = (turn * held.rotation).normalize();
        }
    }

    /// As [`Self::lay`], on the bone at `bone` alone.
    pub fn lay_bone(&mut self, bone: usize, clip: &Clip, time: f32, weight: f32) {
        if let (Some(held), Some(track)) = (self.0.get_mut(bone), clip.tracks.get(bone)) {
            held.lay(clip, track, time, weight);
        }
    }

    /// Turns the bone at `bone` by `turn`, about its own axes.
    pub fn turn_within(&mut self, bone: usize, turn: Quat) {
        if let Some(held) = self.0.get_mut(bone) {
            held.rotation = (held.rotation * turn).normalize();
        }
    }

    pub fn put(&mut self, bone: usize, held: BonePose) {
        if let Some(bone) = self.0.get_mut(bone) {
            *bone = held;
        }
    }

    /// Brings the bone at `bone` to where `other` holds it, by `weight`.
    pub fn mix(&mut self, bone: usize, other: &Self, weight: f32) {
        if let (Some(held), Some(other)) = (self.0.get_mut(bone), other.0.get(bone)) {
            held.rotation = held.rotation.lerp(other.rotation, weight);
            held.translation = held.translation.lerp(other.translation, weight);
        }
    }

    pub fn bones(&self) -> &[BonePose] {
        &self.0
    }
}

impl BonePose {
    pub fn affine(&self) -> Affine3A {
        Affine3A::from_rotation_translation(self.rotation, self.translation)
    }

    /// What `clip` turns and moves from `rest`, over how the bone is held.
    fn add(&mut self, rest: Self, clip: &Clip, track: &Track, time: f32, weight: f32) {
        let mut moved = rest;
        moved.lay(clip, track, time, weight);
        self.rotation = (self.rotation * (rest.rotation.inverse() * moved.rotation)).normalize();
        self.translation += moved.translation - rest.translation;
    }

    fn lay(&mut self, clip: &Clip, track: &Track, time: f32, weight: f32) {
        let turn = track.rotation.as_deref();
        if let Some(turn) = turn.and_then(|samples| clip.sample(samples, time, Quat::lerp)) {
            self.rotation = self.rotation.lerp(turn, weight);
        }
        let place = track.translation.as_deref();
        if let Some(place) = place.and_then(|samples| clip.sample(samples, time, Vec3::lerp)) {
            self.translation = self.translation.lerp(place, weight);
        }
    }
}

#[cfg(test)]
pub(super) mod tests;
