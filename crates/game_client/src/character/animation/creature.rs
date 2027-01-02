//! What a creature plays (ADR 0096): the clips of its own model, or of another with the same bones, picked from its
//! simulated body as a player's are ([`next_anim`]), without the layers of a player: no arm, no emote. Its gaits go on with
//! the distance it travels. A movement it has no clip for plays its neighbour's.
//!
//! Over them, what it does by itself now and then ([`super::fidgets`]); while its body rests or for what is played on the move
//! too, what the server says it does ([`Acting`], ADR 0097); then its head turned to who it looks at ([`Neck`]).

use std::collections::BTreeMap;
use std::sync::Arc;

use bevy::prelude::*;
use game_content::animations::BodySlot;
use game_content::creature_looks::{CreatureLook, Glides, MovementClip, TurningHead};
use game_profiler::Measure;
use game_protocol::{ActName, MoveInput};
use game_sim::{
    Blocks, Bodies, BodyState, PlayerState, Posture, SimVel, VoxelWorld, fluid_contact,
};

use super::clips::{Clip, Pose, Skeleton};
use super::fades::Fades;
use super::fidgets::{AllFidgets, Fidgets, PlayedFidget};
use super::part::{
    Found, Kept, Lent, PartBone, PartClips, Plays, bones_for, fill, find_plays, hold,
};
use super::{AnimationSettings, Gait, InFluid, Models, Motion, fade, next_anim, playback_speed};

/// The clips of a kind sampled, once for all of it.
static READ: Measure = Measure::new("creatures.clips");

/// How far from its place at rest a clip may hold a bone, in blocks: one with long legs that lies down comes down by
/// as much as they are long. Who strikes it aims at its box all the same.
const FARTHEST: f32 = 2.0;

/// One that sets off is out of what it did within this many seconds, however slowly it comes out of it at
/// rest: it does not run lying down.
const SETS_OFF: f32 = 0.25;
/// The most acts fading at once: past it, the oldest is dropped.
const MOST_FADING: usize = 4;

/// Where a creature looks, from the way its body faces, in radians.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Faces {
    /// To its left.
    pub yaw: f32,
    /// Up.
    pub pitch: f32,
}

/// On a creature drawn: its body in this frame, what the server says it does, and where it looks.
#[derive(Component, Clone, Debug)]
pub struct CreatureMoves {
    pub state: PlayerState,
    pub body: BodyState,
    pub act: Option<ActName>,
    pub faces: Option<Faces>,
}

/// The clips of a creature's model.
#[derive(Clone, Debug)]
pub struct CreatureClips {
    /// Those of the movements of its body.
    body: PartClips,
    acts: BTreeMap<String, Arc<PlayedAct>>,
    fidgets: AllFidgets,
    head: Option<Neck>,
    glides: Option<Glides>,
}

/// The clip of an act, and the seconds it takes to come in and to go.
#[derive(Clone, Debug)]
struct PlayedAct {
    clip: Clip,
    fade: f32,
    /// Over its steps too.
    moving: bool,
}

/// The bone that turns to who it looks at.
#[derive(Clone, Copy, Debug)]
struct Neck {
    bone: usize,
    /// In radians.
    side: f32,
    up: f32,
    rate: f32,
}

/// The clips of a creature's model, found but not read: to read them is to sample every one of them, which takes longer
/// than a frame. It holds nothing of the assets, so that it is done behind the frame ([`Self::read`]).
pub struct UnreadClips {
    look: CreatureLook,
    skeleton: Skeleton,
    /// Those that are there and that its bones have room for, by what the look calls them.
    plays: Vec<(BodySlot, Kept)>,
    acts: Vec<(String, Kept)>,
    fidgets: Vec<(String, Kept)>,
}

impl UnreadClips {
    /// Those `look` names in `models`, and what is wrong with the ones that cannot be played, which show
    /// nothing. `None` when nothing moves.
    pub fn find(models: Models<'_>, look: &CreatureLook) -> (Option<Self>, Vec<String>) {
        let mut problems = Vec::new();
        let lent = Lent::new(models);
        let plays = look.plays.iter().map(|(&slot, said)| says(slot, said));
        let plays = find_plays(models, &lent, plays, &mut problems);
        let mut named = Vec::new();
        for (name, act) in &look.acts {
            match Found::new(models, &lent, act.model.as_deref(), &act.clip) {
                Ok(clip) => named.push((name, act, clip)),
                Err(problem) => {
                    problems.push(format!("the act `{name}`: `{}`: {problem}", act.clip));
                }
            }
        }
        let mut small = Vec::new();
        for (name, fidget) in &look.fidgets {
            match Found::new(models, &lent, fidget.model.as_deref(), &fidget.clip) {
                Ok(clip) => small.push((name, fidget, clip)),
                Err(problem) => {
                    problems.push(format!("the fidget `{name}`: `{}`: {problem}", fidget.clip));
                }
            }
        }
        if plays.is_empty() && named.is_empty() && small.is_empty() && look.head.is_none() {
            return (None, problems);
        }
        let of_plays = plays.iter().map(|&(_, clip)| clip);
        let clips: Vec<Found<'_>> = of_plays
            .chain(named.iter().map(|&(.., clip)| clip))
            .chain(small.iter().map(|&(.., clip)| clip))
            .collect();
        let head = look.head.as_ref().map(|head| head.bone.as_str());
        let Some((skeleton, left_out)) = bones_for(models, head, &clips, &mut problems) else {
            return (None, problems);
        };
        // In the order of `clips`.
        let mut left_out = left_out.into_iter();
        let mut room = |at: String| match left_out.next().flatten() {
            None => true,
            Some(why) => {
                problems.push(format!("{at}: {why}"));
                false
            }
        };
        let plays = (plays.into_iter())
            .filter(|(said, _)| room(format!("{}: `{}`", said.slot.name(), said.clip)))
            .map(|(said, clip)| (said.slot, clip.kept()))
            .collect();
        let acts = (named.into_iter())
            .filter(|(name, act, _)| room(format!("the act `{name}`: `{}`", act.clip)))
            .map(|(name, _, clip)| (name.clone(), clip.kept()))
            .collect();
        let fidgets = (small.into_iter())
            .filter(|(name, fidget, _)| room(format!("the fidget `{name}`: `{}`", fidget.clip)))
            .map(|(name, _, clip)| (name.clone(), clip.kept()))
            .collect();
        let unread = Self {
            look: look.clone(),
            skeleton,
            plays,
            acts,
            fidgets,
        };
        (Some(unread), problems)
    }

    /// The clips, sampled, and what is wrong with the ones that cannot be played.
    pub fn read(self) -> (CreatureClips, Vec<String>) {
        let _scope = READ.scope();
        let Self {
            look,
            skeleton,
            plays,
            acts: named,
            fidgets: small,
        } = self;
        let mut problems = Vec::new();
        let plays: Vec<_> = (plays.iter())
            .filter_map(|(slot, clip)| Some((says(*slot, look.plays.get(slot)?), clip.found())))
            .collect();
        let filled = fill(&plays, &skeleton, &mut problems);
        let mut acts = BTreeMap::new();
        for (name, clip) in named {
            let Some(act) = look.acts.get(&name) else {
                continue;
            };
            let at = format!("the act `{name}`: `{}`", act.clip);
            match clip.found().read(&skeleton, FARTHEST) {
                Ok(clip) => {
                    if let Some(gap) = clip.gap() {
                        problems.push(format!("{at}: it plays in a loop, but {gap}"));
                    }
                    let fade = f32::from(act.fade_ms) / 1000.0;
                    let moving = act.moving;
                    acts.insert(name, Arc::new(PlayedAct { clip, fade, moving }));
                }
                Err(problem) => problems.push(format!("{at}: {problem}")),
            }
        }
        let mut fidgets = Vec::with_capacity(small.len());
        for (name, clip) in small {
            let Some(fidget) = look.fidgets.get(&name) else {
                continue;
            };
            match clip.found().read(&skeleton, FARTHEST) {
                Ok(clip) => fidgets.push(PlayedFidget {
                    clip,
                    fade: f32::from(fidget.fade_ms) / 1000.0,
                    every: fidget.every_s,
                    moving: fidget.moving,
                }),
                Err(problem) => {
                    problems.push(format!("the fidget `{name}`: `{}`: {problem}", fidget.clip));
                }
            }
        }
        let body = PartClips::of(skeleton, &filled);
        let head = look.head.as_ref().and_then(|head| {
            let neck = Neck::of(head, body.bones());
            if neck.is_none() {
                problems.push(format!("its model has no bone `{}` to turn", head.bone));
            }
            neck
        });
        let clips = CreatureClips {
            body,
            acts,
            fidgets: fidgets.into(),
            head,
            glides: look.glides,
        };
        (clips, problems)
    }
}

/// What `said` plays for the movement `slot`.
fn says(slot: BodySlot, said: &MovementClip) -> Plays<'_> {
    Plays {
        slot,
        clip: &said.clip,
        model: said.model.as_deref(),
        stride: said.stride,
        fade_ms: said.fade_ms,
    }
}

impl CreatureClips {
    /// The nodes that are moved, by name.
    pub fn bones(&self) -> impl Iterator<Item = &str> {
        self.body.bones()
    }
}

impl Neck {
    fn of<'a>(head: &TurningHead, mut bones: impl Iterator<Item = &'a str>) -> Option<Self> {
        Some(Self {
            bone: bones.position(|bone| bone == head.bone)?,
            side: head.side.to_radians(),
            up: head.up.to_radians(),
            rate: head.rate,
        })
    }
}

/// What a creature does where it stands, on its way in, or out.
#[derive(Clone, Debug)]
struct Fading {
    name: ActName,
    act: Arc<PlayedAct>,
    /// Seconds from the clip's start.
    time: f32,
    /// How far in it is, from 0 to 1.
    shown: f32,
}

/// The acts of a creature, the last to start on top: one that starts comes in over the others, which stay
/// until it hides them.
#[derive(Clone, Debug, Default)]
struct Acting(Vec<Fading>);

impl Acting {
    /// Goes on by `seconds`, doing `act`, if its model has a clip for it; `rests`: its body stands still.
    fn advance(
        &mut self,
        seconds: f32,
        act: Option<&ActName>,
        rests: bool,
        acts: &BTreeMap<String, Arc<PlayedAct>>,
    ) {
        let wanted = act.and_then(|name| Some((name, acts.get(name.as_str())?)));
        let wanted = wanted.filter(|(_, act)| rests || act.moving);
        if let Some((name, act)) = wanted
            && self.0.last().is_none_or(|last| last.name != *name)
        {
            if self.0.len() >= MOST_FADING {
                self.0.remove(0);
            }
            self.0.push(Fading {
                name: name.clone(),
                act: Arc::clone(act),
                time: 0.0,
                shown: 0.0,
            });
        }
        for fading in &mut self.0 {
            fading.time = (fading.time + seconds).rem_euclid(fading.act.clip.length());
        }
        let part = |fade: f32| if fade > 0.0 { seconds / fade } else { 1.0 };
        if wanted.is_some() {
            if let Some(top) = self.0.last_mut() {
                top.shown = (top.shown + part(top.act.fade)).min(1.0);
                if top.shown >= 1.0 {
                    self.0.drain(..self.0.len() - 1);
                }
            }
        } else {
            self.0.retain_mut(|fading| {
                let fade = fading.act.fade;
                fading.shown -= part(if rests { fade } else { fade.min(SETS_OFF) });
                fading.shown > 0.0
            });
        }
    }

    fn lay(&self, pose: &mut Pose) {
        for fading in &self.0 {
            // From slow to slow: a body is heavy.
            let shown = fading.shown * fading.shown * (3.0 - 2.0 * fading.shown);
            pose.lay(&fading.act.clip, fading.time, shown);
        }
    }
}

/// Under this speed one in the air hangs in place: its wings beat. In blocks per second.
const HANGS: f32 = 1.0;

/// Whether one that flies holds its wings out, and for how long yet, in seconds.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
struct Wings {
    out: bool,
    left: f32,
    /// How many times it changed, for how long the next one is.
    turns: u8,
}

impl Wings {
    /// Whether they are held out, `seconds` later, by one that goes as `motion` and climbs or not.
    fn go_on(&mut self, glides: Glides, seconds: f32, motion: Motion, climbs: bool) -> bool {
        if climbs || motion.speed < HANGS {
            // It glides as soon as it is at its height.
            (self.out, self.left) = (false, 0.0);
            return false;
        }
        if motion.sneaking {
            return true;
        }
        self.left -= seconds;
        if self.left <= 0.0 {
            self.out = !self.out;
            self.turns = self.turns.wrapping_add(1);
            let s = if self.out {
                glides.for_s
            } else {
                glides.beats_s
            };
            // Never twice alike, one after the other: the steps of the golden ratio.
            let share = (f32::from(self.turns) * 0.618_034).fract();
            self.left = s.at(share);
        }
        self.out
    }
}

/// What one creature has of its own among its kind.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct OneOfAKind {
    /// The number the server gives it once.
    pub own: u8,
    /// How large it is drawn, as a share of its model: the larger one goes farther in a step.
    pub size: f32,
}

/// On a creature whose model moves: what it plays, and the nodes it moves.
#[derive(Component)]
pub struct CreatureAnimator {
    clips: Arc<CreatureClips>,
    /// In the order of [`CreatureClips::bones`]; `None`: the model spawned without it.
    bones: Vec<Option<Entity>>,
    /// What its body does, whose clip may be that of another movement.
    does: BodySlot,
    fades: Fades,
    wings: Wings,
    fidgets: Fidgets,
    acting: Acting,
    size: f32,
    /// Where its head is turned.
    faces: Faces,
    pose: Pose,
}

impl CreatureAnimator {
    /// Standing still, somewhere in its clip: those of a group do not breathe as one.
    pub fn new(
        clips: Arc<CreatureClips>,
        bones: Vec<Option<Entity>>,
        OneOfAKind { own, size }: OneOfAKind,
    ) -> Self {
        let slots = &clips.body.slots;
        let first = slots.owner(BodySlot::Idle);
        // By the golden ratio, the nearest numbers are far apart.
        let share = (f32::from(own) * 0.618_034).fract();
        let fades = Fades::since(first, slots.of(first).clip.length() * share);
        Self {
            fidgets: Fidgets::of(own, &clips.fidgets),
            clips,
            bones,
            does: BodySlot::Idle,
            fades,
            size,
            wings: Wings::default(),
            acting: Acting::default(),
            faces: Faces::default(),
            pose: Pose::default(),
        }
    }

    /// What its body does.
    pub fn does(&self) -> BodySlot {
        self.does
    }

    /// The node `name` of its model, if it is one of those that move.
    pub fn bone(&self, name: &str) -> Option<Entity> {
        let at = self.clips.bones().position(|bone| bone == name)?;
        self.bones.get(at).copied().flatten()
    }

    /// Goes on by `seconds` in `motion`, doing `act` and looking to `faces`.
    fn advance(
        &mut self,
        seconds: f32,
        motion: Motion,
        (act, faces): (Option<&ActName>, Option<Faces>),
        settings: &AnimationSettings,
    ) {
        let CreatureClips {
            body,
            acts,
            fidgets,
            head,
            ..
        } = &*self.clips;
        let PartClips { skeleton, slots } = body;
        // One that plays the clip of another movement has no end of its own to wait for.
        let done = slots.owner(self.does) != self.does || self.fades.done(slots);
        self.does = next_anim(self.does, done, motion, settings);
        // Two movements that share a clip are one: it goes on.
        let next = slots.owner(self.does);
        if self.fades.current() != next {
            self.fades.start(next, fade(next, slots, settings), slots);
        }
        self.fades.set_speed(playback_speed(next, motion, settings));
        // In steps of its own size: a foot that is down stays where it is.
        let travelled = motion.speed * seconds / self.size;
        self.fades.advance(seconds, travelled, slots);
        self.pose.rest(skeleton);
        self.fades.lay(slots, &mut self.pose);
        // Where it stands, or floats.
        let rests = matches!(self.does, BodySlot::Idle | BodySlot::Tread);
        self.acting.advance(seconds, act, rests, acts);
        // An act its model has no clip for is done all the same.
        let idle = act.is_none() && faces.is_none() && self.acting.0.is_empty();
        let free = self.does == BodySlot::Idle && idle;
        self.fidgets.advance(seconds, free, fidgets);
        self.fidgets.lay(fidgets, &mut self.pose);
        self.acting.lay(&mut self.pose);
        if let Some(neck) = head {
            let to = faces.unwrap_or_default();
            // Held within what its neck allows before it is eased: from one side to the other, the head comes
            // round through the front.
            let part = 1.0 - (-neck.rate * seconds).exp();
            self.faces.yaw += (to.yaw.clamp(-neck.side, neck.side) - self.faces.yaw) * part;
            self.faces.pitch += (to.pitch.clamp(-neck.up, neck.up) - self.faces.pitch) * part;
            let turn = Quat::from_euler(EulerRot::YXZ, self.faces.yaw, self.faces.pitch, 0.0);
            self.pose.turn(Some(neck.bone), turn);
        }
    }
}

/// Poses each creature drawn after what its body does, and it.
pub fn animate_creatures(
    time: Res<'_, Time>,
    settings: Res<'_, AnimationSettings>,
    (world, blocks, bodies): (
        Option<Res<'_, VoxelWorld>>,
        Option<Res<'_, Blocks>>,
        Res<'_, Bodies>,
    ),
    mut creatures: Query<'_, '_, (&CreatureMoves, &mut CreatureAnimator)>,
    mut bones: Query<'_, '_, &mut Transform, With<PartBone>>,
) {
    let mut own = settings.clone();
    for (moves, mut animator) in &mut creatures {
        let CreatureMoves {
            state,
            body,
            act,
            faces,
        } = moves;
        let lying = body.posture == Posture::Swimming;
        let body = &bodies.of(Some(body));
        // On the ground it walks, whatever it stands in: only a body off it asks.
        let fluid = (!state.movement.on_ground)
            .then(|| {
                let (world, blocks) = (world.as_deref()?, blocks.as_deref()?);
                fluid_contact(world, &blocks.0, body.aabb(state.pos)).flatten()
            })
            .flatten()
            .map(|contact| InFluid::new(&contact, body, lying));
        let gait = Gait::of(body);
        // The slow ones walk at a speed at which a player stands still.
        own.idle_max_speed = settings.idle_max_speed.min(gait.walk / 4.0);
        let mut motion = Motion {
            lying,
            ..Motion::from_sim(SimVel(state.vel), state.movement, gait, fluid)
        };
        if motion.flying
            && let Some(glides) = animator.clips.glides
        {
            let climbs = state.movement.prev_buttons & MoveInput::JUMP != 0;
            motion.gliding = (animator.wings).go_on(glides, time.delta_secs(), motion, climbs);
            motion.flying = !motion.gliding;
        }
        if state.movement.clinging() {
            motion = over_a_block(motion, own.idle_max_speed);
        }
        let does = (act.as_ref(), *faces);
        animator.advance(time.delta_secs(), motion, does, &own);
        hold(&animator.bones, &animator.pose, &mut bones);
    }
}

/// `motion` of one that holds on to a block: any way it goes over it, it climbs; under the speed `still` it stands there, and
/// does what it does at rest.
fn over_a_block(motion: Motion, still: f32) -> Motion {
    let speed = motion.speed.hypot(motion.vertical);
    Motion {
        speed,
        vertical: 0.0,
        on_ground: speed < still,
        sneaking: false,
        climbing: true,
        fluid: None,
        ..motion
    }
}

#[cfg(test)]
mod tests;
