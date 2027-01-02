//! Poses every character from its simulated motion (`SimVel`, `MoveState`, both replicated, so
//! remote players animate like the local one) in layers of our own (ADR 0074): the bones at rest,
//! the clip of what the body does, faded in over the last one ([`fades`]), how it bears its
//! statuses ([`states`]), the arm that carries an item ([`carry`]), the emote and what is consumed
//! ([`overlay`]), the arm that mines, places or uses ([`swing`]), then the torso and the head
//! turned to the look ([`stance`]) and by the body's weight ([`weight`]). Bevy loads the clips
//! ([`clips`]) and evaluates none of them.
//! Another player is drawn a little in the past: its clips, heading, body, fluid, look, item, emote
//! and what it does are those of the state drawn (`net::players::smoothing`), not of the last one received.
//! In a fluid (`game_sim::fluid_contact`, read from the fluids this client holds) a body off the
//! ground swims, or treads when it goes nowhere.
//! The gaits go on with the distance travelled, never with time, so that a foot on the ground
//! stays where it is.
//! The model turns, smoothed, towards its horizontal movement; one that looks elsewhere walks
//! sideways or backward.
//!
//! The parts of a look that move play their own clips after the body's movements ([`part`]), and creatures
//! those of their own models ([`creature`]).
//!
//! This client's player sees its own body from its eyes in first person ([`first_person`]).
//!
//! Which clip plays for each movement, for what is mined with or consumed and for each emote, the
//! gaits' strides and when an
//! arm touches are the packs' ([`slots`], `game_content::animations::CharacterAnimations`).

mod carry;
mod clips;
mod creature;
mod fades;
mod fidgets;
mod first_person;
mod overlay;
mod part;
mod slots;
mod stance;
mod standing;
mod states;
mod swing;
#[cfg(test)]
mod timing_tests;
mod weight;

#[cfg(test)]
pub(crate) use clips::tests::shipped_clips;
pub use creature::{
    CreatureAnimator, CreatureClips, CreatureMoves, Faces, OneOfAKind, UnreadClips,
    animate_creatures,
};
#[cfg(test)]
pub(crate) use first_person::tests::carrying_hand;
pub(super) use part::follow_bodies;
pub use part::{PartAnimator, PartBone, PartClips};
pub use slots::{Clips, Models};
pub use standing::Standing;

use std::sync::Arc;
use std::time::Duration;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use game_content::{animations::BodySlot, items::ItemType};
use game_net::{EmotePlayed, PlayerEmote};
use game_protocol::MoveInput;
use game_sim::{
    Blocks, Bodies, BodyMotion, BodyState, FluidContact, Items, Modes, MoveState, Posture, SimPos,
    SimVel, Statuses, TICK_HZ, Tick, VoxelWorld, climbs_at, fluid_contact,
};
use game_voxel::ItemTypeId;

use super::assets::CharacterKit;
use super::spawn::CharacterModel;
use super::statuses::held;
use crate::local_player::{LocalHand, LocalPlayer};
use crate::net::players::smoothing::{Body, DrawnAct, OtherPlayer};
use crate::player::camera::{OrbitCamera, Steps};
use crate::player::control::{Consuming, Mining, Striking, UnderWay};
use crate::terrain::fall::Falls;
use crate::units::{BLOCKS_PER_SECOND_PER_UNIT, top_speed};
use carry::Carry;
use clips::Pose;
use fades::Fades;
use first_person::{Eyes, Raised};
use overlay::{Overlay, Playing};
use slots::{Does, Slots};
use stance::{Bearing, Look, Stance};
use states::States;
use swing::{Mined, Swing};
use weight::Weight;

/// A body's top speeds on ordinary ground, blocks/s: the clips' reference speeds (derived from
/// what the simulation moves it with, not tunables).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gait {
    pub walk: f32,
    pub run: f32,
}

impl Gait {
    const fn of(body: &BodyMotion) -> Self {
        Self {
            walk: top_speed(body.walk.accel as f64, body.walk.momentum) as f32,
            run: top_speed(body.walk.sprint_accel as f64, body.walk.momentum) as f32,
        }
    }

    /// From this speed on, the run clip plays: halfway between walking and sprinting.
    fn run_min(self) -> f32 {
        (self.walk + self.run) / 2.0
    }
}

/// Animation tunables (INV-22): `Default` is the code default, the `animation` section of the
/// client's `client.ron` (`crate::settings`) overrides it. The section's ranges of
/// `playback_min` and `playback_max` do not overlap, so the playback range is never empty.
#[derive(Resource, Clone, Debug, PartialEq)]
pub struct AnimationSettings {
    /// Below this horizontal speed (blocks/s) a grounded character idles.
    pub idle_max_speed: f32,
    /// A grounded character only starts falling past this downward speed (blocks/s, ≈ 3
    /// ticks of free fall), so stepping down a block does not flash the fall clip.
    pub fall_min_speed: f32,
    /// The swim clip follows the actual speed, within `playback_min` to `playback_max`
    /// (multipliers of the clip's own speed).
    pub playback_min: f32,
    pub playback_max: f32,
    /// The model turns towards its movement only above this speed (blocks/s)...
    pub face_min_speed: f32,
    /// ...at this smoothing rate (1/s).
    pub turn_rate: f32,
    /// Crossfade into a locomotion or fall clip, in ms.
    pub fade_ms: u64,
    /// Crossfade into the jump's one-shot clips (`jump_start`, `land`), in ms: short, since
    /// anticipation that lags feels like input lag.
    pub jump_fade_ms: u64,
    /// How much the arm that carries something moves with one's steps in first person, from 0 (it
    /// stays still) to 1 (as much as the others see it).
    pub hand_motion: f32,
}

impl Default for AnimationSettings {
    fn default() -> Self {
        Self {
            idle_max_speed: 0.5,
            fall_min_speed: 3.0,
            playback_min: 0.5,
            playback_max: 1.5,
            face_min_speed: 0.5,
            turn_rate: 12.0,
            fade_ms: 200,
            jump_fade_ms: 80,
            hand_motion: 0.3,
        }
    }
}

/// How long the clip of `slot` takes to come in: what its file says, else short into the jump's
/// one-shot clips (anticipation that lags feels like input lag), longer between the others.
fn fade(slot: BodySlot, clips: &Slots, settings: &AnimationSettings) -> Duration {
    clips.of(slot).fade.unwrap_or(match slot {
        BodySlot::JumpStart | BodySlot::Land => Duration::from_millis(settings.jump_fade_ms),
        _ => Duration::from_millis(settings.fade_ms),
    })
}

/// The speed of the clip of `slot`, as a multiplier of its own: the swim follows the actual speed.
/// A gait has none: it goes on with the distance ([`slots::SlotClip::stride`]).
fn playback_speed(slot: BodySlot, motion: Motion, settings: &AnimationSettings) -> f32 {
    // `max` then `min`, not `clamp`, which panics if a value set in code has
    // `playback_min > playback_max`.
    let fit = |ratio: f32| ratio.max(settings.playback_min).min(settings.playback_max);
    match slot {
        BodySlot::Swim => {
            let fluid = motion.fluid.filter(|fluid| fluid.swim_speed > 0.0);
            match fluid {
                Some(fluid) => fit(motion.speed / fluid.swim_speed),
                // Lying out of a fluid, under what is too low to stand: it crawls, or lies
                // still.
                None => (motion.speed / motion.gait.walk).min(settings.playback_max),
            }
        }
        _ => 1.0,
    }
}

/// A character's simulated motion, in blocks per second.
#[derive(Clone, Copy, Debug)]
pub struct Motion {
    /// Horizontal speed.
    pub speed: f32,
    /// Upward speed.
    pub vertical: f32,
    pub on_ground: bool,
    /// Holds the key that sneaks.
    pub sneaking: bool,
    pub flying: bool,
    pub gliding: bool,
    /// Held in its swimming posture.
    pub lying: bool,
    /// Its feet are in a cell it climbs.
    pub climbing: bool,
    /// Its body's own speeds.
    pub gait: Gait,
    /// The fluid its body is in; `None` when dry, or flying (a flier is held by no fluid).
    pub fluid: Option<InFluid>,
}

/// The fluid around a character.
#[derive(Clone, Copy, Debug)]
pub struct InFluid {
    /// Deep enough for the simulation to swim in it rather than wade (its body's
    /// `wade_depth`).
    pub deep: bool,
    /// The fluid's swimming speed, blocks/s: the swim clip's reference.
    pub swim_speed: f32,
}

impl InFluid {
    /// `lying`: held in its swimming posture, whose box is too low to tell how deep it is.
    fn new(contact: &FluidContact, body: &BodyMotion, lying: bool) -> Self {
        Self {
            deep: lying || contact.height > body.swim.wade_depth,
            swim_speed: f32::from(contact.motion.swim) / 1000.0 * f32::from(body.swim.speed)
                / 1000.0,
        }
    }
}

impl Motion {
    fn from_sim(vel: SimVel, state: MoveState, gait: Gait, fluid: Option<InFluid>) -> Self {
        let per_second = BLOCKS_PER_SECOND_PER_UNIT;
        let v = vel.0;
        Self {
            speed: Vec2::new(v.x as f32, v.z as f32).length() * per_second,
            vertical: v.y as f32 * per_second,
            on_ground: state.on_ground,
            sneaking: state.prev_buttons & MoveInput::SNEAK != 0,
            flying: state.flying(),
            gliding: state.gliding(),
            lying: false,
            climbing: false,
            gait,
            fluid,
        }
    }
}

/// The clip to play next, given the current one (and whether that one-shot clip has ended).
/// A jump plays `jump_start` once, then `jump_loop` until the ground, then `land` if the
/// character stops there. A flier hovers, a glider glides, and a body off the ground in what it climbs climbs. Off the ground in a deep fluid it swims or treads, and goes on until it
/// stands or leaves the fluid: at the surface a swimmer bobs in and out of the depth.
pub fn next_anim(
    current: BodySlot,
    current_done: bool,
    motion: Motion,
    settings: &AnimationSettings,
) -> BodySlot {
    if motion.lying && (motion.on_ground || motion.fluid.is_none()) {
        return BodySlot::Swim;
    }
    if motion.flying && !motion.on_ground {
        return BodySlot::Fly;
    }
    if motion.gliding && !motion.on_ground {
        return BodySlot::Glide;
    }
    if motion.climbing && !motion.on_ground {
        return BodySlot::Climb;
    }
    let still = motion.speed < settings.idle_max_speed;
    let locomotion = if motion.sneaking {
        if still {
            BodySlot::SneakIdle
        } else {
            BodySlot::Sneak
        }
    } else if still {
        BodySlot::Idle
    } else if motion.speed < motion.gait.run_min() {
        BodySlot::Walk
    } else {
        BodySlot::Run
    };
    let swimming = matches!(current, BodySlot::Swim | BodySlot::Tread);
    if !motion.on_ground && motion.fluid.is_some_and(|fluid| fluid.deep || swimming) {
        return if motion.speed < settings.idle_max_speed {
            BodySlot::Tread
        } else {
            BodySlot::Swim
        };
    }
    let grounded = matches!(
        current,
        BodySlot::Idle
            | BodySlot::Walk
            | BodySlot::Run
            | BodySlot::Land
            | BodySlot::Sneak
            | BodySlot::SneakIdle
    );
    if !motion.on_ground {
        return match current {
            BodySlot::JumpStart if !current_done => BodySlot::JumpStart,
            _ if grounded && motion.vertical > 0.0 => BodySlot::JumpStart,
            // Stepping down a block: a few airborne ticks, not a fall.
            _ if grounded && motion.vertical > -settings.fall_min_speed => current,
            _ => BodySlot::Fall,
        };
    }
    match current {
        BodySlot::JumpStart | BodySlot::Fall if locomotion == BodySlot::Idle => BodySlot::Land,
        BodySlot::Land if !current_done && locomotion == BodySlot::Idle => BodySlot::Land,
        _ => locomotion,
    }
}

/// Yaw (radians, `Quat::from_rotation_y` convention: the model's front is −Z) that faces a
/// horizontal movement direction.
pub fn facing_yaw(x: f32, z: f32) -> f32 {
    f32::atan2(-x, -z)
}

/// A bone the clips move: its `Transform` is written here, every frame.
#[derive(Component)]
pub struct ClipBone;

/// On the model of another body shape than the default: the clips on its own bones
/// ([`Clips::on`]).
#[derive(Component)]
pub struct PlaysOn(pub Arc<Clips>);

/// What a character model plays, and the bones it moves.
#[derive(Component)]
pub struct Animator {
    /// In the order of the clips' ([`Clips::bones`]).
    bones: Vec<Joint>,
    fades: Fades,
    /// Blocks its body went in the last frame, negative backward.
    travelled: f32,
    /// The clip its arm swings, for [`Clips::swing`].
    swinging: Option<usize>,
    swing: Swing,
    /// The swing of another clip on its way out: what it mines with changed.
    leaving: Option<(usize, Swing)>,
    carry: Carry,
    states: States,
    emote: Overlay,
    consume: Overlay,
    stance: Stance,
    weight: Weight,
    pose: Pose,
    /// How much the arm strikes in the pose.
    acting: f32,
    raised: Raised,
    /// How large its arms are drawn, the right one first; `None` until its own player saw it from its
    /// eyes.
    sizes: Option<[f32; 2]>,
}

impl Animator {
    /// Standing still.
    pub fn new(bones: Vec<Joint>) -> Self {
        Self {
            bones,
            fades: Fades::new(BodySlot::Idle),
            travelled: 0.0,
            swinging: None,
            swing: Swing::default(),
            leaving: None,
            carry: Carry::default(),
            states: States::default(),
            emote: Overlay::default(),
            consume: Overlay::default(),
            stance: Stance::default(),
            weight: Weight::default(),
            pose: Pose::default(),
            acting: 0.0,
            raised: Raised::default(),
            sizes: None,
        }
    }

    fn upright(&self) -> bool {
        self.fades.current() != BodySlot::Swim
    }

    /// The clip of the whole body.
    pub fn current(&self) -> BodySlot {
        self.fades.current()
    }

    /// Goes on by `seconds` in `motion`, bearing the `statuses` whose clips are at these places.
    fn advance(
        &mut self,
        seconds: f32,
        motion: Motion,
        (arm, emote, statuses): (Arm, Option<Playing>, &[usize]),
        clips: &Clips,
        settings: &AnimationSettings,
    ) {
        let current = self.fades.current();
        let next = next_anim(current, self.fades.done(&clips.slots), motion, settings);
        if next != current {
            let fade = fade(next, &clips.slots, settings);
            self.fades.start(next, fade, &clips.slots);
        }
        self.fades.set_speed(playback_speed(next, motion, settings));
        let speed = match next {
            BodySlot::Climb => motion.vertical,
            _ if self.stance.backward() => -motion.speed,
            _ => motion.speed,
        };
        self.travelled = speed * seconds;
        self.fades.advance(seconds, self.travelled, &clips.slots);
        let fades = (
            Duration::from_millis(settings.jump_fade_ms).as_secs_f32(),
            Duration::from_millis(settings.fade_ms).as_secs_f32(),
        );
        self.carry.advance(seconds, arm.hold, fades.1);
        let fade = Duration::from_millis(settings.fade_ms);
        // Lying in a fluid, or under what is too low, it has no weight to bear.
        let statuses = if self.upright() { statuses } else { &[] };
        self.states.advance(seconds, statuses, clips, fade);
        (self.emote).advance(seconds, emote, |place| clips.emote(place), fade);
        (self.consume).advance(seconds, arm.consumes, |place| clips.consume(place), fade);
        if arm.swing.is_some() && arm.swing != self.swinging {
            let before = std::mem::take(&mut self.swing);
            self.leaving = self.swinging.map(|clip| (clip, before));
            self.swinging = arm.swing;
        }
        if let Some(swing) = self.swinging.and_then(|clip| clips.swing(clip)) {
            (self.swing).advance(seconds, arm.mined, arm.struck, swing, fades);
        }
        self.leaving = self.leaving.take().and_then(|(clip, mut leaving)| {
            leaving.advance(seconds, None, false, clips.swing(clip)?, fades);
            (leaving.weight() > 0.0).then_some((clip, leaving))
        });
    }

    /// Builds the pose again from the rest up, each layer over the ones before.
    fn build(&mut self, clips: &Clips) {
        self.pose.rest(&clips.skeleton);
        self.fades.lay(&clips.slots, &mut self.pose);
        self.states.lay(clips, &mut self.pose);
        self.carry.lay(clips, &mut self.pose);
        (self.emote).lay(|place| clips.emote(place), &mut self.pose);
        (self.consume).lay(|place| clips.consume(place), &mut self.pose);
        let leaving = self.leaving.iter().map(|(clip, swing)| (*clip, swing));
        let mut acting: f32 = 0.0;
        for (clip, swing) in leaving.chain(self.swinging.map(|clip| (clip, &self.swing))) {
            if let Some(clip) = clips.swing(clip) {
                swing.lay(&clips.skeleton, clip, &mut self.pose);
                acting = acting.max(swing.weight());
            }
        }
        self.acting = acting;
        (self.stance).lay(&clips.skeleton, &clips.turns, acting, &mut self.pose);
        if self.upright() {
            let facing = self.stance.facing();
            (self.weight).lay(&clips.skeleton, &clips.heft, facing, &mut self.pose);
        }
    }

    /// Puts the pose just built where its own player sees it from: `eyes`, or `None` as anyone does.
    /// Gives where the model goes, from the character's feet. `motion`: [`AnimationSettings::hand_motion`].
    fn see(&mut self, eyes: Option<Eyes>, motion: f32, clips: &Clips) -> Vec3 {
        let Some(eyes) = eyes else {
            self.sizes = self.sizes.map(|_| [1.0; 2]);
            return Vec3::ZERO;
        };
        let skeleton = &clips.skeleton;
        let raised = &mut self.raised;
        raised.rest(skeleton);
        self.carry.raise(clips, raised);
        let mut gait = Pose::default();
        gait.rest(skeleton);
        self.fades.lay(&clips.slots, &mut gait);
        raised.follow(skeleton, &gait, motion);
        raised.give_way(self.emote.weight());
        (self.consume).raise(skeleton, |place| clips.consume(place), raised);
        let leaving = self.leaving.iter().map(|(clip, swing)| (*clip, swing));
        for (clip, swing) in leaving.chain(self.swinging.map(|clip| (clip, &self.swing))) {
            if let Some(clip) = clips.swing(clip) {
                swing.raise(skeleton, clip, raised);
            }
        }
        let facing = self.stance.facing();
        let placed = raised.place(skeleton, eyes, facing, self.acting, &mut self.pose);
        self.sizes = Some(placed.sizes);
        placed.offset
    }

    fn write(&self, clips: &Clips, bones: &mut Query<'_, '_, &mut Transform, BonesOnly>) {
        let rests = clips.skeleton.rests();
        for ((joint, held), rest) in self.bones.iter().zip(self.pose.bones()).zip(rests) {
            if let Some(mut bone) = joint.bone.and_then(|bone| bones.get_mut(bone).ok()) {
                bone.rotation = held.rotation;
                bone.translation = held.translation;
            }
            if let Some(mut mid) = joint.mid.and_then(|mid| bones.get_mut(mid).ok()) {
                mid.rotation = rest.rotation.lerp(held.rotation, 0.5);
                mid.translation = held.translation;
            }
        }
        for (limb, size) in clips
            .skeleton
            .arms()
            .into_iter()
            .zip(self.sizes.iter().flatten())
        {
            let arm = limb.and_then(|limb| self.bones.get(limb.upper)?.bone);
            if let Some(mut arm) = arm.and_then(|arm| bones.get_mut(arm).ok()) {
                arm.scale = Vec3::splat(*size);
            }
        }
    }
}

type BonesOnly = (With<ClipBone>, Without<CharacterModel>);

/// The systems that pose characters and what they wear.
#[derive(SystemSet, Clone, PartialEq, Eq, Hash, Debug)]
pub(crate) struct PosesCharacters;

pub(super) fn plugin(app: &mut App) {
    app.init_resource::<AnimationSettings>()
        .init_resource::<Steps>()
        .configure_sets(Update, PosesCharacters.before(Falls))
        .add_systems(
            Update,
            (
                animate
                    .run_if(resource_exists::<CharacterKit>)
                    // The model turns under a player already in its place.
                    .after(crate::net::players::smoothing::draw_other_players),
                follow_bodies,
            )
                .chain()
                .in_set(PosesCharacters)
                .in_set(crate::schedule::ClientSet::Scene),
        );
}

/// After a bone's name, that of the node beside it that turns by half of what it turns, if the
/// model has one: it holds the edge that the two halves of a limb share, so that the limb bends in
/// one piece (ADR 0043).
pub const MID: &str = "_mid";

/// The entities of a bone the clips move: its own, and the one that turns half as much.
#[derive(Clone, Copy, Debug, Default)]
pub struct Joint {
    pub bone: Option<Entity>,
    pub mid: Option<Entity>,
}

/// What an arm does at a frame.
#[derive(Clone, Copy, Debug, Default)]
struct Arm {
    /// What is mined.
    mined: Option<Mined>,
    /// A block went, was placed or was used since the last frame.
    struck: bool,
    /// The clip of what it does, for [`Clips::swing`]; `None` while it does nothing.
    swing: Option<usize>,
    /// The clip it carries its item with, for [`Clips::hold`].
    hold: Option<usize>,
    /// The clip it consumes or draws its item with, for [`Clips::consume`].
    consumes: Option<Playing>,
}

impl Arm {
    /// It mines `mined` with `tool`, a block it mined goes when `broke`, and it places or uses one
    /// when `used`, holding `item`. Mining goes before using.
    fn new(
        mined: Option<Mined>,
        (broke, used): (bool, bool),
        tool: Option<&ItemType>,
        item: Option<&ItemType>,
        clips: &Clips,
    ) -> Self {
        let swing = if mined.is_some() || broke {
            clips.swing_with(Does::Mine, tool)
        } else if used {
            clips.swing_with(Does::Use, item)
        } else {
            None
        };
        Self {
            mined,
            struck: broke || used,
            swing,
            hold: item.and_then(|item| clips.hold_with(item)),
            consumes: None,
        }
    }

    /// This, or a blow with `item` if there is one: `blow` until it lands, then `lands`, once; `number`: which one of
    /// its chain. It is fitted as a block that is mined, so that the arm touches as the blow lands.
    fn striking(
        self,
        blow: Option<Mined>,
        (lands, number): (bool, u8),
        item: Option<&ItemType>,
        clips: &Clips,
    ) -> Self {
        if blow.is_none() && !lands {
            return self;
        }
        Self {
            mined: blow.map(|blow| Mined {
                // Never the number of a block being mined.
                start: blow.start ^ (1 << 31),
                ..blow
            }),
            struck: lands,
            swing: clips.swing_with(Does::Strike(Some(number)), item),
            ..self
        }
    }

    /// This, consuming or drawing `item` as `held` says. What is drawn goes from the start of its clip to its end in the
    /// time it takes to have all its power, and stays there.
    fn consuming(self, held: Option<Mined>, item: Option<&ItemType>, clips: &Clips) -> Self {
        let consumes = held.and_then(|held| {
            let item = item?;
            let place = clips.consume_with(item)?;
            let elapsed = if item.drawn.is_some() {
                let share = (held.elapsed / held.needed.max(1.0 / TICK_HZ as f32)).min(1.0);
                share * clips.consume(place)?.clip.length()
            } else {
                held.elapsed
            };
            Some(Playing {
                place,
                since: held.start,
                elapsed,
                ended: false,
            })
        });
        Self { consumes, ..self }
    }
}

/// What this client's player holds, mines, uses and consumes.
#[derive(SystemParam)]
pub(crate) struct LocalArm<'w, 's> {
    mining: Option<Res<'w, Mining>>,
    striking: Option<Res<'w, Striking>>,
    consuming: Option<Res<'w, Consuming>>,
    hand: Option<Res<'w, LocalHand>>,
    tick: Option<Res<'w, Tick>>,
    items: Option<Res<'w, Items>>,
    fixed: Res<'w, Time<Fixed>>,
    /// The blocks gone at the last frame, as `Mining` counts them, those used, as `LocalHand`, and the blows
    /// landed, as `Striking`.
    counted: Local<'s, (u32, u32, u32)>,
}

impl LocalArm<'_, '_> {
    /// Timed between the ticks as the frame is.
    fn read(&mut self, clips: &Clips) -> Arm {
        let (Some(mining), Some(tick)) = (&self.mining, &self.tick) else {
            return Arm::default();
        };
        let hand = self.hand.as_deref().copied().unwrap_or_default();
        let striking = self.striking.as_deref();
        let landed = striking.map_or(0, |striking| striking.landed(**tick));
        let before = std::mem::replace(&mut *self.counted, (mining.broken(), hand.used, landed));
        let struck = (before.0 != mining.broken(), before.1 != hand.used);
        let second = TICK_HZ as f32;
        let fits = |under_way: UnderWay| Mined {
            start: under_way.start,
            elapsed: (under_way.spent as f32 + self.fixed.overstep_fraction()) / second,
            needed: under_way.needed as f32 / second,
        };
        let mined = mining.under_way(**tick).map(fits);
        let blow = striking.and_then(|striking| striking.under_way(**tick));
        let items = self.items.as_deref();
        let of = |item: Option<ItemTypeId>| items?.0.get(item?);
        let consuming = self.consuming.as_deref();
        let consumed = consuming.and_then(|consuming| consuming.under_way(**tick));
        let arm = Arm::new(mined, struck, of(mining.item()), of(hand.item), clips);
        let arm = arm.striking(
            blow.map(fits),
            (
                before.2 != landed,
                striking.map_or(1, |striking| striking.number()),
            ),
            of(hand.item),
            clips,
        );
        arm.consuming(
            consumed.map(fits),
            of(consuming.and_then(Consuming::item)),
            clips,
        )
    }

    /// The emote this client's player plays, whose body is in `state`: as the server says, but for a
    /// movement that ends it, which shows at once.
    fn emote(&self, played: &EmotePlayed, state: &MoveState, clips: &Clips) -> Option<Playing> {
        let ticks = (self.tick.as_deref()?.0).saturating_sub(played.since) as f32;
        Some(Playing {
            place: clips.emote_named(played.emote.as_str())?,
            since: played.since,
            elapsed: (ticks + self.fixed.overstep_fraction()) / TICK_HZ as f32,
            ended: played.ends_in(state),
        })
    }

    /// What the arm of `other` does, as [`Self::read`].
    fn of_other(&self, other: &OtherPlayer, clips: &Clips) -> Arm {
        let second = TICK_HZ as f32;
        let fits = |act: DrawnAct| Mined {
            start: act.start,
            elapsed: act.elapsed as f32 / second,
            needed: f32::from(act.needed) / second,
        };
        let mined = other.mining().map(fits);
        let item = (self.items.as_deref()).and_then(|items| items.0.get(other.item()?));
        let blow = other.striking().map(fits);
        Arm::new(mined, (other.broke(), other.used()), item, item, clips)
            .striking(blow, (other.landed(), other.blow_number()), item, clips)
            .consuming(other.consuming().map(fits), item, clips)
    }
}

/// The emote `other` is drawn playing: its server ends it in the state it is drawn in.
fn emote_of_other(other: &OtherPlayer, clips: &Clips) -> Option<Playing> {
    let (played, elapsed) = other.emote()?;
    Some(Playing {
        place: clips.emote_named(played.emote.as_str())?,
        since: played.since,
        elapsed: elapsed as f32 / TICK_HZ as f32,
        ended: false,
    })
}

#[expect(
    clippy::too_many_arguments,
    reason = "a Bevy system: each parameter is a resource it uses"
)]
pub(crate) fn animate(
    time: Res<'_, Time>,
    kit: Res<'_, CharacterKit>,
    settings: Res<'_, AnimationSettings>,
    mut models: Query<
        '_,
        '_,
        (&ChildOf, &mut Transform, &mut Animator, Option<&PlaysOn>),
        With<CharacterModel>,
    >,
    characters: Query<
        '_,
        '_,
        (
            &SimPos,
            &SimVel,
            &MoveState,
            Option<&BodyState>,
            Option<&OtherPlayer>,
            Option<&PlayerEmote>,
            Option<&Statuses>,
            Has<LocalPlayer>,
        ),
    >,
    (world, blocks, bodies): (
        Option<Res<'_, VoxelWorld>>,
        Option<Res<'_, Blocks>>,
        Res<'_, Bodies>,
    ),
    mut bones: Query<'_, '_, &mut Transform, BonesOnly>,
    mut arms: LocalArm<'_, '_>,
    cameras: Query<'_, '_, &OrbitCamera>,
    mut steps: ResMut<'_, Steps>,
) {
    let Some(clips) = &kit.clips else {
        return;
    };
    let own_arm = arms.read(clips);
    let camera = cameras.single().ok();
    let own_look = camera.map(|camera| Look {
        yaw: camera.yaw,
        pitch: camera.pitch,
    });
    let own_eyes = camera
        .and_then(OrbitCamera::eyes)
        .zip(own_look)
        .map(|(at, look)| Eyes {
            at,
            look,
            ahead: clips.eyes_ahead,
        });
    for (parent, mut transform, mut animator, own) in &mut models {
        let clips = own.map_or(clips, |own| own.0.as_ref());
        let Ok((&pos, &vel, &movement, posture, other, emote, statuses, local)) =
            characters.get(parent.parent())
        else {
            continue;
        };
        let simulated = Body {
            pos,
            vel,
            movement,
            held: posture.copied(),
        };
        let Body {
            pos,
            vel,
            movement: state,
            held: posture,
        } = other.and_then(OtherPlayer::drawn).unwrap_or(simulated);
        let lying = posture.is_some_and(|held| held.posture == Posture::Swimming);
        let body = &bodies.of(posture.as_ref());
        // On the ground it walks, whatever it stands in: only a body off it asks.
        let fluid = (!state.on_ground && !state.flying())
            .then(|| {
                let (world, blocks) = (world.as_deref()?, blocks.as_deref()?);
                fluid_contact(world, &blocks.0, body.aabb(pos.0)).flatten()
            })
            .flatten()
            .map(|contact| InFluid::new(&contact, body, lying));
        let climbing = !state.on_ground
            && !state.flying()
            && body.can.has(Modes::CLIMB)
            && world
                .as_deref()
                .zip(blocks.as_deref())
                .and_then(|(world, blocks)| climbs_at(world, &blocks.0, pos.0).flatten())
                .is_some();
        let motion = Motion {
            lying,
            climbing,
            ..Motion::from_sim(vel, state, Gait::of(body), fluid)
        };
        let bearing = Bearing {
            heading: (motion.speed > settings.face_min_speed)
                .then(|| facing_yaw(vel.0.x as f32, vel.0.z as f32)),
            look: match other {
                Some(other) => other.gaze().map(|look| Look {
                    yaw: look.yaw,
                    pitch: look.pitch,
                }),
                None => own_look.filter(|_| local),
            },
            upright: animator.upright(),
        };
        animator
            .stance
            .follow(time.delta_secs(), bearing, settings.turn_rate, &clips.turns);
        transform.rotation = animator.stance.facing();
        let velocity =
            Vec3::new(vel.0.x as f32, vel.0.y as f32, vel.0.z as f32) * BLOCKS_PER_SECOND_PER_UNIT;
        animator
            .weight
            .advance(time.delta_secs(), velocity, state.on_ground, &clips.heft);

        let arm = match other {
            Some(other) => arms.of_other(other, clips),
            None if local => own_arm,
            None => Arm::default(),
        };
        let emote = match other {
            Some(other) => emote_of_other(other, clips),
            None => emote
                .filter(|_| local)
                .and_then(|emote| arms.emote(emote.played.as_ref()?, &state, clips)),
        };
        let statuses: Vec<usize> = held(statuses, arms.tick.as_deref().filter(|_| local).copied())
            .filter_map(|status| clips.status_named(status.name.as_str()))
            .collect();
        let does = (arm, emote, statuses.as_slice());
        animator.advance(time.delta_secs(), motion, does, clips, &settings);
        animator.build(clips);
        let eyes = own_eyes.filter(|_| local);
        transform.translation = animator.see(eyes, settings.hand_motion, clips);
        animator.write(clips, &mut bones);
        if local {
            let (phase, amount) = animator.fades.steps(&clips.slots);
            steps.set_if_neq(Steps { phase, amount });
        }
    }
}

#[cfg(test)]
mod tests {
    use std::f32::consts::FRAC_PI_2;

    use super::*;

    const GAIT: Gait = Gait::of(&BodyMotion::DEFAULT);
    const WALK_SPEED: f32 = GAIT.walk;
    const RUN_SPEED: f32 = GAIT.run;

    fn ground(speed: f32) -> Motion {
        Motion {
            speed,
            vertical: 0.0,
            on_ground: true,
            sneaking: false,
            flying: false,
            gliding: false,
            lying: false,
            climbing: false,
            gait: GAIT,
            fluid: None,
        }
    }

    fn air(speed: f32, vertical: f32) -> Motion {
        Motion {
            speed,
            vertical,
            on_ground: false,
            sneaking: false,
            flying: false,
            gliding: false,
            lying: false,
            climbing: false,
            gait: GAIT,
            fluid: None,
        }
    }

    /// [`next_anim`] with the default settings.
    fn next(current: BodySlot, current_done: bool, motion: Motion) -> BodySlot {
        next_anim(current, current_done, motion, &AnimationSettings::default())
    }

    #[test]
    fn reference_speeds_match_the_simulation() {
        assert!((WALK_SPEED - 4.31).abs() < 0.02, "{WALK_SPEED}");
        assert!((RUN_SPEED - 5.59).abs() < 0.02, "{RUN_SPEED}");
        let tall = Gait::of(&crate::units::tall_body().of(None));
        assert!((tall.walk - 2.0 * WALK_SPEED).abs() < 0.02, "{tall:?}");
    }

    #[test]
    fn ground_speed_picks_idle_walk_or_run() {
        for current in [BodySlot::Idle, BodySlot::Walk, BodySlot::Run] {
            assert_eq!(next(current, false, ground(0.0)), BodySlot::Idle);
            assert_eq!(next(current, false, ground(1.28)), BodySlot::Walk);
            assert_eq!(next(current, false, ground(WALK_SPEED)), BodySlot::Walk);
            assert_eq!(next(current, false, ground(RUN_SPEED)), BodySlot::Run);
        }
    }

    #[test]
    fn a_sneaking_body_crouches_still_or_not() {
        let sneaking = |motion| Motion {
            sneaking: true,
            ..motion
        };
        for current in [
            BodySlot::Idle,
            BodySlot::Walk,
            BodySlot::Sneak,
            BodySlot::Fall,
        ] {
            let still = next(current, false, sneaking(ground(0.0)));
            assert_eq!(still, BodySlot::SneakIdle);
            assert_eq!(next(current, false, sneaking(ground(1.3))), BodySlot::Sneak);
        }
        // Off a step, it stays crouched; a jump is a jump.
        let step = sneaking(air(1.3, -1.0));
        assert_eq!(next(BodySlot::Sneak, false, step), BodySlot::Sneak);
        let up = sneaking(air(0.0, 8.0));
        assert_eq!(next(BodySlot::SneakIdle, false, up), BodySlot::JumpStart);
        // Told by the state every player has, not by this client's keys.
        let state = MoveState {
            on_ground: true,
            prev_buttons: MoveInput::SNEAK,
            ..MoveState::default()
        };
        assert!(Motion::from_sim(SimVel::default(), state, GAIT, None).sneaking);
    }

    #[test]
    fn a_jump_starts_loops_then_lands() {
        let up = air(WALK_SPEED, 8.0);
        assert_eq!(next(BodySlot::Walk, false, up), BodySlot::JumpStart);
        assert_eq!(next(BodySlot::JumpStart, false, up), BodySlot::JumpStart);
        assert_eq!(next(BodySlot::JumpStart, true, up), BodySlot::Fall);
        let down = air(0.0, -6.0);
        assert_eq!(next(BodySlot::Fall, false, down), BodySlot::Fall);
        assert_eq!(next(BodySlot::Fall, false, ground(0.0)), BodySlot::Land);
        assert_eq!(next(BodySlot::Land, false, ground(0.0)), BodySlot::Land);
        assert_eq!(next(BodySlot::Land, true, ground(0.0)), BodySlot::Idle);
    }

    #[test]
    fn landing_while_moving_skips_the_landing_clip() {
        assert_eq!(
            next(BodySlot::Fall, false, ground(WALK_SPEED)),
            BodySlot::Walk
        );
        assert_eq!(
            next(BodySlot::Land, false, ground(RUN_SPEED)),
            BodySlot::Run
        );
    }

    #[test]
    fn stepping_down_is_not_a_fall_but_a_drop_is() {
        assert_eq!(
            next(BodySlot::Walk, false, air(WALK_SPEED, -1.0)),
            BodySlot::Walk
        );
        assert_eq!(next(BodySlot::Idle, false, air(0.0, -4.0)), BodySlot::Fall);
        // Already falling: stays so whatever the speed.
        assert_eq!(next(BodySlot::Fall, false, air(0.0, -0.5)), BodySlot::Fall);
    }

    #[test]
    fn a_body_in_what_it_climbs_climbs_off_the_ground_only() {
        let climbing = |motion| Motion {
            climbing: true,
            ..motion
        };
        for current in BodySlot::ALL {
            for vertical in [2.35, 0.0, -3.0] {
                let motion = climbing(air(0.0, vertical));
                assert_eq!(next(current, true, motion), BodySlot::Climb);
            }
        }
        let foot = climbing(ground(WALK_SPEED));
        assert_eq!(next(BodySlot::Climb, false, foot), BodySlot::Walk);
        assert_eq!(next(BodySlot::Climb, false, air(0.0, -4.0)), BodySlot::Fall);
    }

    #[test]
    fn a_flier_hovers_and_a_lying_body_lies() {
        let settings = AnimationSettings::default();
        let flying = |motion| Motion {
            flying: true,
            sneaking: true,
            ..motion
        };
        let lying = |motion| Motion {
            lying: true,
            ..motion
        };
        for current in BodySlot::ALL {
            for (across, up) in [(0.0, 0.0), (10.0, 5.0), (3.0, -8.0)] {
                assert_eq!(next(current, true, flying(air(across, up))), BodySlot::Fly);
            }
            assert_eq!(next(current, true, lying(ground(1.0))), BodySlot::Swim);
        }
        assert_eq!(next(BodySlot::Fly, false, ground(0.0)), BodySlot::Idle);
        let gliding = |motion| Motion {
            gliding: true,
            ..motion
        };
        for current in BodySlot::ALL {
            // Something may lift it, and it still glides.
            for up in [-1.5, 3.0] {
                let motion = gliding(air(8.0, up));
                assert_eq!(next(current, true, motion), BodySlot::Glide);
            }
        }
        assert_eq!(next(BodySlot::Glide, false, ground(0.0)), BodySlot::Idle);
        assert_eq!(next(BodySlot::Glide, false, air(0.0, -4.0)), BodySlot::Fall);
        assert_eq!(next(BodySlot::Fly, false, air(0.0, -4.0)), BodySlot::Fall);
        // Still under a low ceiling: it does not crawl on the spot.
        let still = playback_speed(BodySlot::Swim, lying(ground(0.0)), &settings);
        assert!(still.abs() < 1e-6);
    }

    /// `motion` in a fluid of swimming speed 2, `deep` or not.
    fn wet(motion: Motion, deep: bool) -> Motion {
        let fluid = InFluid {
            deep,
            swim_speed: 2.0,
        };
        Motion {
            fluid: Some(fluid),
            ..motion
        }
    }

    #[test]
    fn a_body_off_the_ground_in_a_deep_fluid_swims_or_treads() {
        for current in BodySlot::ALL {
            assert_eq!(
                next(current, true, wet(air(2.0, 0.0), true)),
                BodySlot::Swim
            );
            assert_eq!(
                next(current, true, wet(air(0.0, 1.5), true)),
                BodySlot::Tread
            );
        }
        // Wading: a jump is a jump, a walk a walk.
        let hop = wet(air(2.0, 6.0), false);
        assert_eq!(next(BodySlot::Walk, false, hop), BodySlot::JumpStart);
        let walk = wet(ground(WALK_SPEED), true);
        assert_eq!(next(BodySlot::Walk, false, walk), BodySlot::Walk);
    }

    /// At the surface a swimmer rises out of the depth and sinks back: one clip throughout.
    #[test]
    fn a_swimmer_bobbing_at_the_surface_keeps_swimming() {
        let shallow = wet(air(2.0, 1.0), false);
        assert_eq!(next(BodySlot::Swim, false, shallow), BodySlot::Swim);
        assert_eq!(next(BodySlot::Tread, false, shallow), BodySlot::Swim);
        // Out of it: a fall; on the ground: its locomotion.
        assert_eq!(next(BodySlot::Swim, false, air(2.0, -6.0)), BodySlot::Fall);
        assert_eq!(
            next(BodySlot::Swim, false, ground(WALK_SPEED)),
            BodySlot::Walk
        );
        assert_eq!(next(BodySlot::Tread, false, ground(0.0)), BodySlot::Idle);
    }

    #[test]
    fn the_swim_clip_follows_the_fluids_speed() {
        let settings = AnimationSettings::default();
        let speed = |v| playback_speed(BodySlot::Swim, wet(air(v, 0.0), true), &settings);
        assert!((speed(2.0) - 1.0).abs() < 1e-6);
        assert!((speed(4.0) - settings.playback_max).abs() < 1e-6);
    }

    /// Another tool in the middle of a swing: the first one's leaves as the second's comes in, and
    /// the arm never jumps.
    #[test]
    fn an_arm_that_changes_what_it_mines_with_does_not_jump() {
        use game_content::animations::InHand;
        let mut said = clips::tests::shipped_animations();
        let mut other = said.mine[&InHand::Anything].clone();
        other.clip.clip = "walk".to_owned();
        other.clip.contact = 0.1;
        (said.mine).insert(InHand::Item("ns:other".to_owned()), other);
        let clips = clips::tests::shipped_with(&said).0.unwrap();
        let settings = AnimationSettings::default();
        let mut animator = Animator::new(Vec::new());
        let mut last: Option<Vec<clips::BonePose>> = None;
        for frame in 0..240 {
            let second = u32::from(frame >= 100);
            let elapsed = (frame - 100 * second) as f32 / 240.0;
            let arm = Arm {
                mined: Some(Mined {
                    start: second,
                    elapsed,
                    needed: 3.0,
                }),
                struck: false,
                swing: Some(second as usize),
                ..Arm::default()
            };
            animator.advance(
                1.0 / 240.0,
                ground(0.0),
                (arm, None, &[]),
                &clips,
                &settings,
            );
            animator.build(&clips);
            let held = animator.pose.bones().to_vec();
            for (a, b) in last.iter().flatten().zip(&held) {
                let turned = clips::tests::apart(a.rotation, b.rotation);
                assert!(turned < 20.0, "{turned} degrees at {frame}");
            }
            // Gone once it is all the way out, a fifth of a second later.
            if !(146..150).contains(&frame) {
                assert_eq!(animator.leaving.is_some(), (100..150).contains(&frame));
            }
            last = Some(held);
        }
    }

    #[test]
    fn motion_converts_sim_units_to_blocks_per_second() {
        let vel = SimVel(game_voxel::SubBlockPos::new(
            3 * 4096 / 30,
            -4096 / 30,
            4 * 4096 / 30,
        ));
        let motion = Motion::from_sim(vel, MoveState::default(), GAIT, None);
        assert!((motion.speed - 5.0).abs() < 0.01, "{}", motion.speed);
        assert!((motion.vertical + 1.0).abs() < 0.01, "{}", motion.vertical);
        assert!(!motion.on_ground);
    }

    #[test]
    fn the_model_faces_where_it_moves() {
        let face = |x: f32, z: f32| Quat::from_rotation_y(facing_yaw(x, z)) * Vec3::NEG_Z;
        assert!(face(0.0, -1.0).abs_diff_eq(Vec3::NEG_Z, 1e-6));
        assert!(face(-1.0, 0.0).abs_diff_eq(Vec3::NEG_X, 1e-6));
        assert!(face(3.0, 0.0).abs_diff_eq(Vec3::X, 1e-6));
        assert!(face(0.0, 2.0).abs_diff_eq(Vec3::Z, 1e-6));
        assert!((facing_yaw(-1.0, 0.0) - FRAC_PI_2).abs() < 1e-6);
    }
}
