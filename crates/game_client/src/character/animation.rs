//! Poses every character from its simulated motion (`SimVel`, `MoveState`, both replicated, so
//! remote players animate like the local one) in layers of our own (ADR 0074): the bones at rest,
//! the clip of what the body does, faded in over the last one ([`fades`]), the arm that mines
//! ([`swing`]), then the torso and the head turned to the look ([`stance`]) and by the body's
//! weight ([`weight`]). Bevy loads the clips
//! ([`clips`]) and evaluates none of them.
//! Another player is drawn a little in the past: its clips, heading, body, fluid, look and what it
//! mines are those of the state drawn (`net::players::smoothing`), not of the last one received.
//! In a fluid (`game_sim::fluid_contact`, read from the fluids this client holds) a body off the
//! ground swims, or treads when it goes nowhere.
//! The gaits go on with the distance travelled, never with time, so that a foot on the ground
//! stays where it is.
//! The model turns, smoothed, towards its horizontal movement; one that looks elsewhere walks
//! sideways or backward.
//!
//! Clip names, the gaits' strides, and when the `break` clip touches, are a contract with
//! `tools/character_models/clips.py` (skill `voxel-character-art`).

mod clips;
mod fades;
mod stance;
mod swing;
#[cfg(test)]
mod timing_tests;
mod weight;

#[cfg(test)]
pub(super) use clips::tests::shipped_clips;

use std::time::Duration;

use bevy::ecs::system::SystemParam;
use bevy::gltf::{Gltf, GltfNode};
use bevy::prelude::*;
use game_protocol::MoveInput;
use game_sim::{
    Blocks, Bodies, BodyMotion, BodyState, FluidContact, Modes, MoveState, Posture, SimPos, SimVel,
    TICK_HZ, Tick, VoxelWorld, climbs_at, fluid_contact,
};

use super::assets::CharacterKit;
use super::spawn::CharacterModel;
use crate::net::players::smoothing::{Body, OtherPlayer};
use crate::player::camera::OrbitCamera;
use crate::player::control::{LocalPlayer, Mining};
use crate::units::{BLOCKS_PER_SECOND_PER_UNIT, top_speed};
use clips::{Clip, Pose, Skeleton};
use fades::Fades;
use stance::{Bearing, Look, Stance};
use swing::{Mined, Swing, SwingClip};
use weight::Weight;

/// How far a cycle of each gait goes, in blocks: what its feet were drawn for
/// (`tools/character_models/gait.py`, which prints them).
const WALK_STRIDE: f32 = 2.0;
const RUN_STRIDE: f32 = 3.0;
const SNEAK_STRIDE: f32 = 0.7;
/// The same of a climb, upward.
const CLIMB_STRIDE: f32 = 1.2;
/// The clip of an arm that mines.
const SWING: &str = "break";
/// When it touches, in seconds from its start.
const SWING_CONTACT: f32 = 0.24;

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
        }
    }
}

/// What a character is doing, one clip each.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Anim {
    Idle,
    Walk,
    Run,
    JumpStart,
    Fall,
    Land,
    Swim,
    Tread,
    Sneak,
    SneakIdle,
    Fly,
    Climb,
}

impl Anim {
    pub const ALL: [Self; 12] = [
        Self::Idle,
        Self::Walk,
        Self::Run,
        Self::JumpStart,
        Self::Fall,
        Self::Land,
        Self::Swim,
        Self::Tread,
        Self::Sneak,
        Self::SneakIdle,
        Self::Fly,
        Self::Climb,
    ];

    /// Name of the clip in the skeleton glb.
    pub fn clip(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Walk => "walk",
            Self::Run => "run",
            Self::JumpStart => "jump_start",
            Self::Fall => "jump_loop",
            Self::Land => "land",
            Self::Swim => "swim",
            Self::Tread => "tread",
            Self::Sneak => "sneak",
            Self::SneakIdle => "sneak_idle",
            Self::Fly => "fly",
            Self::Climb => "climb",
        }
    }

    /// Blocks a cycle goes, for the clips whose feet walk on the ground, or up a wall.
    fn stride(self) -> Option<f32> {
        match self {
            Self::Walk => Some(WALK_STRIDE),
            Self::Run => Some(RUN_STRIDE),
            Self::Sneak => Some(SNEAK_STRIDE),
            Self::Climb => Some(CLIMB_STRIDE),
            _ => None,
        }
    }

    fn looping(self) -> bool {
        !matches!(self, Self::JumpStart | Self::Land)
    }

    /// Crossfade into this clip: short into the jump's one-shot clips (anticipation that
    /// lags feels like input lag), longer between locomotion states.
    fn fade(self, settings: &AnimationSettings) -> Duration {
        match self {
            Self::JumpStart | Self::Land => Duration::from_millis(settings.jump_fade_ms),
            _ => Duration::from_millis(settings.fade_ms),
        }
    }

    /// Clip playback speed: the swim follows the actual speed. A gait has none: it goes on with
    /// the distance ([`Self::stride`]).
    fn playback_speed(self, motion: Motion, settings: &AnimationSettings) -> f32 {
        // `max` then `min`, not `clamp`, which panics if a value set in code has
        // `playback_min > playback_max`.
        let fit = |ratio: f32| ratio.max(settings.playback_min).min(settings.playback_max);
        match self {
            Self::Swim => {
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
}

/// The clips of a character's model, read for its bones.
#[derive(Clone, Debug)]
pub struct Clips {
    skeleton: Skeleton,
    body: [Clip; 12],
    /// `None` in a model without it: its characters mine with their arms at their sides.
    swing: Option<SwingClip>,
}

impl Clips {
    /// Those of `gltf` for the bones named in `bones`; else the names of the ones it lacks.
    pub fn read(
        gltf: &Gltf,
        nodes: &Assets<GltfNode>,
        animations: &Assets<AnimationClip>,
        bones: &[String],
    ) -> Result<Self, Vec<&'static str>> {
        let skeleton = Skeleton::read(gltf, nodes, bones);
        let read = |name: &str| {
            let clip = animations.get(gltf.named_animations.get(name)?)?;
            Clip::read(clip, &skeleton)
        };
        let clips = Anim::ALL.map(|anim| read(anim.clip()));
        let [
            Some(a),
            Some(b),
            Some(c),
            Some(d),
            Some(e),
            Some(f),
            Some(g),
            Some(h),
            Some(i),
            Some(j),
            Some(k),
            Some(l),
        ] = clips
        else {
            let missing = Anim::ALL.iter().zip(&clips);
            return Err(missing
                .filter(|(_, clip)| clip.is_none())
                .map(|(anim, _)| anim.clip())
                .collect());
        };
        let swing = read(SWING)
            .filter(|clip| clip.length() > SWING_CONTACT)
            .map(|clip| SwingClip {
                clip,
                contact: SWING_CONTACT,
            });
        Ok(Self {
            body: [a, b, c, d, e, f, g, h, i, j, k, l],
            swing,
            skeleton,
        })
    }

    /// The bones the clips move, in the order of a pose's.
    pub fn bones(&self) -> impl Iterator<Item = &str> {
        self.skeleton.names()
    }

    fn of(&self, anim: Anim) -> &Clip {
        let [
            idle,
            walk,
            run,
            jump_start,
            fall,
            land,
            swim,
            tread,
            sneak,
            sneak_idle,
            fly,
            climb,
        ] = &self.body;
        match anim {
            Anim::Idle => idle,
            Anim::Walk => walk,
            Anim::Run => run,
            Anim::JumpStart => jump_start,
            Anim::Fall => fall,
            Anim::Land => land,
            Anim::Swim => swim,
            Anim::Tread => tread,
            Anim::Sneak => sneak,
            Anim::SneakIdle => sneak_idle,
            Anim::Fly => fly,
            Anim::Climb => climb,
        }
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
            lying: false,
            climbing: false,
            gait,
            fluid,
        }
    }
}

/// The clip to play next, given the current one (and whether that one-shot clip has ended).
/// A jump plays `jump_start` once, then `jump_loop` until the ground, then `land` if the
/// character stops there. A flier hovers, and a body off the ground in what it climbs climbs. Off the ground in a deep fluid it swims or treads, and goes on until it
/// stands or leaves the fluid: at the surface a swimmer bobs in and out of the depth.
pub fn next_anim(
    current: Anim,
    current_done: bool,
    motion: Motion,
    settings: &AnimationSettings,
) -> Anim {
    if motion.lying && (motion.on_ground || motion.fluid.is_none()) {
        return Anim::Swim;
    }
    if motion.flying && !motion.on_ground {
        return Anim::Fly;
    }
    if motion.climbing && !motion.on_ground {
        return Anim::Climb;
    }
    let still = motion.speed < settings.idle_max_speed;
    let locomotion = if motion.sneaking {
        if still { Anim::SneakIdle } else { Anim::Sneak }
    } else if still {
        Anim::Idle
    } else if motion.speed < motion.gait.run_min() {
        Anim::Walk
    } else {
        Anim::Run
    };
    let swimming = matches!(current, Anim::Swim | Anim::Tread);
    if !motion.on_ground && motion.fluid.is_some_and(|fluid| fluid.deep || swimming) {
        return if motion.speed < settings.idle_max_speed {
            Anim::Tread
        } else {
            Anim::Swim
        };
    }
    let grounded = matches!(
        current,
        Anim::Idle | Anim::Walk | Anim::Run | Anim::Land | Anim::Sneak | Anim::SneakIdle
    );
    if !motion.on_ground {
        return match current {
            Anim::JumpStart if !current_done => Anim::JumpStart,
            _ if grounded && motion.vertical > 0.0 => Anim::JumpStart,
            // Stepping down a block: a few airborne ticks, not a fall.
            _ if grounded && motion.vertical > -settings.fall_min_speed => current,
            _ => Anim::Fall,
        };
    }
    match current {
        Anim::JumpStart | Anim::Fall if locomotion == Anim::Idle => Anim::Land,
        Anim::Land if !current_done && locomotion == Anim::Idle => Anim::Land,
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

/// What a character model plays, and the bones it moves.
#[derive(Component)]
pub struct Animator {
    /// In the order of the clips' ([`Clips::bones`]).
    bones: Vec<Joint>,
    fades: Fades,
    swing: Swing,
    stance: Stance,
    weight: Weight,
    pose: Pose,
}

impl Animator {
    /// Standing still.
    pub fn new(bones: Vec<Joint>) -> Self {
        Self {
            bones,
            fades: Fades::new(Anim::Idle),
            swing: Swing::default(),
            stance: Stance::default(),
            weight: Weight::default(),
            pose: Pose::default(),
        }
    }

    fn upright(&self) -> bool {
        self.fades.current() != Anim::Swim
    }

    /// The clip of the whole body.
    #[cfg(test)]
    pub fn current(&self) -> Anim {
        self.fades.current()
    }

    /// Goes on by `seconds` in `motion`, the arm at `mining` (what is mined, and whether a block
    /// just went).
    fn advance(
        &mut self,
        seconds: f32,
        motion: Motion,
        (mined, broke): (Option<Mined>, bool),
        clips: &Clips,
        settings: &AnimationSettings,
    ) {
        let current = self.fades.current();
        let next = next_anim(current, self.fades.done(clips), motion, settings);
        if next != current {
            self.fades.start(next, next.fade(settings));
        }
        self.fades.set_speed(next.playback_speed(motion, settings));
        let speed = match next {
            Anim::Climb => motion.vertical,
            _ if self.stance.backward() => -motion.speed,
            _ => motion.speed,
        };
        self.fades.advance(seconds, speed * seconds, clips);
        if let Some(swing) = &clips.swing {
            let fades = (
                Duration::from_millis(settings.jump_fade_ms).as_secs_f32(),
                Duration::from_millis(settings.fade_ms).as_secs_f32(),
            );
            self.swing.advance(seconds, mined, broke, swing, fades);
        }
    }

    /// Builds the pose again from the rest up, each layer over the ones before.
    fn build(&mut self, clips: &Clips) {
        self.pose.rest(&clips.skeleton);
        self.fades.lay(clips, &mut self.pose);
        if let Some(swing) = &clips.swing {
            self.swing.lay(&clips.skeleton, swing, &mut self.pose);
        }
        let acting = self.swing.weight();
        self.stance.lay(&clips.skeleton, acting, &mut self.pose);
        if self.upright() {
            let facing = self.stance.facing();
            self.weight.lay(&clips.skeleton, facing, &mut self.pose);
        }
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
    }
}

type BonesOnly = (With<ClipBone>, Without<CharacterModel>);

pub(super) fn plugin(app: &mut App) {
    app.init_resource::<AnimationSettings>().add_systems(
        Update,
        animate
            .run_if(resource_exists::<CharacterKit>)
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

/// What this client's player mines.
#[derive(SystemParam)]
pub(crate) struct LocalMining<'w, 's> {
    mining: Option<Res<'w, Mining>>,
    tick: Option<Res<'w, Tick>>,
    fixed: Res<'w, Time<Fixed>>,
    /// The blocks gone at the last frame, as `Mining` counts them.
    broken: Local<'s, u32>,
}

impl LocalMining<'_, '_> {
    /// What is mined, timed between the ticks as the frame is, and whether a block went since the
    /// last frame.
    fn read(&mut self) -> (Option<Mined>, bool) {
        let (Some(mining), Some(tick)) = (&self.mining, &self.tick) else {
            return (None, false);
        };
        let broke = std::mem::replace(&mut *self.broken, mining.broken()) != mining.broken();
        let second = TICK_HZ as f32;
        let mined = mining.under_way(**tick).map(|under_way| Mined {
            start: under_way.start,
            elapsed: (under_way.spent as f32 + self.fixed.overstep_fraction()) / second,
            needed: under_way.needed as f32 / second,
        });
        (mined, broke)
    }
}

/// What `other` mines, and whether a block it mined went, as [`LocalMining::read`].
fn others_mining(other: &OtherPlayer) -> (Option<Mined>, bool) {
    let second = TICK_HZ as f32;
    let mined = other.mining().map(|mining| Mined {
        start: mining.start,
        elapsed: mining.elapsed as f32 / second,
        needed: f32::from(mining.needed) / second,
    });
    (mined, other.broke())
}

#[expect(
    clippy::too_many_arguments,
    reason = "a Bevy system: each parameter is a resource it uses"
)]
pub(crate) fn animate(
    time: Res<'_, Time>,
    kit: Res<'_, CharacterKit>,
    settings: Res<'_, AnimationSettings>,
    mut models: Query<'_, '_, (&ChildOf, &mut Transform, &mut Animator), With<CharacterModel>>,
    characters: Query<
        '_,
        '_,
        (
            &SimPos,
            &SimVel,
            &MoveState,
            Option<&BodyState>,
            Option<&OtherPlayer>,
            Has<LocalPlayer>,
        ),
    >,
    (world, blocks, bodies): (
        Option<Res<'_, VoxelWorld>>,
        Option<Res<'_, Blocks>>,
        Res<'_, Bodies>,
    ),
    mut bones: Query<'_, '_, &mut Transform, BonesOnly>,
    mut mining: LocalMining<'_, '_>,
    cameras: Query<'_, '_, &OrbitCamera>,
) {
    let mining = mining.read();
    let Some(clips) = &kit.clips else {
        return;
    };
    let own_look = cameras.single().ok().map(|camera| Look {
        yaw: camera.yaw,
        pitch: camera.pitch,
    });
    for (parent, mut transform, mut animator) in &mut models {
        let Ok((&pos, &vel, &movement, held, other, local)) = characters.get(parent.parent())
        else {
            continue;
        };
        let simulated = Body {
            pos,
            vel,
            movement,
            held: held.copied(),
        };
        let Body {
            pos,
            vel,
            movement: state,
            held,
        } = other.and_then(OtherPlayer::drawn).unwrap_or(simulated);
        let lying = held.is_some_and(|held| held.posture == Posture::Swimming);
        let body = &bodies.of(held.as_ref());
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
            .follow(time.delta_secs(), bearing, settings.turn_rate);
        transform.rotation = animator.stance.facing();
        let velocity =
            Vec3::new(vel.0.x as f32, vel.0.y as f32, vel.0.z as f32) * BLOCKS_PER_SECOND_PER_UNIT;
        animator
            .weight
            .advance(time.delta_secs(), velocity, state.on_ground);

        let mining = match other {
            Some(other) => others_mining(other),
            None if local => mining,
            None => (None, false),
        };
        animator.advance(time.delta_secs(), motion, mining, clips, &settings);
        animator.build(clips);
        animator.write(clips, &mut bones);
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
            lying: false,
            climbing: false,
            gait: GAIT,
            fluid: None,
        }
    }

    /// [`next_anim`] with the default settings.
    fn next(current: Anim, current_done: bool, motion: Motion) -> Anim {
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
        for current in [Anim::Idle, Anim::Walk, Anim::Run] {
            assert_eq!(next(current, false, ground(0.0)), Anim::Idle);
            assert_eq!(next(current, false, ground(1.28)), Anim::Walk);
            assert_eq!(next(current, false, ground(WALK_SPEED)), Anim::Walk);
            assert_eq!(next(current, false, ground(RUN_SPEED)), Anim::Run);
        }
    }

    #[test]
    fn a_sneaking_body_crouches_still_or_not() {
        let sneaking = |motion| Motion {
            sneaking: true,
            ..motion
        };
        for current in [Anim::Idle, Anim::Walk, Anim::Sneak, Anim::Fall] {
            let still = next(current, false, sneaking(ground(0.0)));
            assert_eq!(still, Anim::SneakIdle);
            assert_eq!(next(current, false, sneaking(ground(1.3))), Anim::Sneak);
        }
        // Off a step, it stays crouched; a jump is a jump.
        let step = sneaking(air(1.3, -1.0));
        assert_eq!(next(Anim::Sneak, false, step), Anim::Sneak);
        let up = sneaking(air(0.0, 8.0));
        assert_eq!(next(Anim::SneakIdle, false, up), Anim::JumpStart);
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
        assert_eq!(next(Anim::Walk, false, up), Anim::JumpStart);
        assert_eq!(next(Anim::JumpStart, false, up), Anim::JumpStart);
        assert_eq!(next(Anim::JumpStart, true, up), Anim::Fall);
        let down = air(0.0, -6.0);
        assert_eq!(next(Anim::Fall, false, down), Anim::Fall);
        assert_eq!(next(Anim::Fall, false, ground(0.0)), Anim::Land);
        assert_eq!(next(Anim::Land, false, ground(0.0)), Anim::Land);
        assert_eq!(next(Anim::Land, true, ground(0.0)), Anim::Idle);
    }

    #[test]
    fn landing_while_moving_skips_the_landing_clip() {
        assert_eq!(next(Anim::Fall, false, ground(WALK_SPEED)), Anim::Walk);
        assert_eq!(next(Anim::Land, false, ground(RUN_SPEED)), Anim::Run);
    }

    #[test]
    fn stepping_down_is_not_a_fall_but_a_drop_is() {
        assert_eq!(next(Anim::Walk, false, air(WALK_SPEED, -1.0)), Anim::Walk);
        assert_eq!(next(Anim::Idle, false, air(0.0, -4.0)), Anim::Fall);
        // Already falling: stays so whatever the speed.
        assert_eq!(next(Anim::Fall, false, air(0.0, -0.5)), Anim::Fall);
    }

    #[test]
    fn a_body_in_what_it_climbs_climbs_off_the_ground_only() {
        let climbing = |motion| Motion {
            climbing: true,
            ..motion
        };
        for current in Anim::ALL {
            for vertical in [2.35, 0.0, -3.0] {
                let motion = climbing(air(0.0, vertical));
                assert_eq!(next(current, true, motion), Anim::Climb);
            }
        }
        let foot = climbing(ground(WALK_SPEED));
        assert_eq!(next(Anim::Climb, false, foot), Anim::Walk);
        assert_eq!(next(Anim::Climb, false, air(0.0, -4.0)), Anim::Fall);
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
        for current in Anim::ALL {
            for (across, up) in [(0.0, 0.0), (10.0, 5.0), (3.0, -8.0)] {
                assert_eq!(next(current, true, flying(air(across, up))), Anim::Fly);
            }
            assert_eq!(next(current, true, lying(ground(1.0))), Anim::Swim);
        }
        assert_eq!(next(Anim::Fly, false, ground(0.0)), Anim::Idle);
        assert_eq!(next(Anim::Fly, false, air(0.0, -4.0)), Anim::Fall);
        // Still under a low ceiling: it does not crawl on the spot.
        let still = Anim::Swim.playback_speed(lying(ground(0.0)), &settings);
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
        for current in Anim::ALL {
            assert_eq!(next(current, true, wet(air(2.0, 0.0), true)), Anim::Swim);
            assert_eq!(next(current, true, wet(air(0.0, 1.5), true)), Anim::Tread);
        }
        // Wading: a jump is a jump, a walk a walk.
        let hop = wet(air(2.0, 6.0), false);
        assert_eq!(next(Anim::Walk, false, hop), Anim::JumpStart);
        let walk = wet(ground(WALK_SPEED), true);
        assert_eq!(next(Anim::Walk, false, walk), Anim::Walk);
    }

    /// At the surface a swimmer rises out of the depth and sinks back: one clip throughout.
    #[test]
    fn a_swimmer_bobbing_at_the_surface_keeps_swimming() {
        let shallow = wet(air(2.0, 1.0), false);
        assert_eq!(next(Anim::Swim, false, shallow), Anim::Swim);
        assert_eq!(next(Anim::Tread, false, shallow), Anim::Swim);
        // Out of it: a fall; on the ground: its locomotion.
        assert_eq!(next(Anim::Swim, false, air(2.0, -6.0)), Anim::Fall);
        assert_eq!(next(Anim::Swim, false, ground(WALK_SPEED)), Anim::Walk);
        assert_eq!(next(Anim::Tread, false, ground(0.0)), Anim::Idle);
    }

    #[test]
    fn the_swim_clip_follows_the_fluids_speed() {
        let settings = AnimationSettings::default();
        let speed = |v| Anim::Swim.playback_speed(wet(air(v, 0.0), true), &settings);
        assert!((speed(2.0) - 1.0).abs() < 1e-6);
        assert!((speed(4.0) - settings.playback_max).abs() < 1e-6);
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
