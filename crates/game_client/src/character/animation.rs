//! Drives every character's clips from its simulated motion (`SimVel`, `MoveState`, both
//! replicated, so remote players animate like the local one), with one `AnimationGraph`
//! shared by all characters (`many_foxes` pattern) and `AnimationTransitions` crossfades.
//! Another player is drawn a little in the past: its clips, heading, body and fluid are those
//! of the state drawn (`net::players::smoothing`), not of the last one received.
//! In a fluid (`game_sim::fluid_contact`, read from the fluids this client holds) a body off the
//! ground swims, or treads when it goes nowhere.
//! The model also turns, smoothed, towards its horizontal movement direction.
//!
//! Clip names are a contract with `tools/character_models/clips.py` (skill
//! `voxel-character-art`). Every full-body clip must key all the bones it may inherit from
//! another clip: Bevy leaves a property no active clip animates at its last value.

use std::time::Duration;

use bevy::animation::ActiveAnimation;
use bevy::prelude::*;
use game_sim::{
    Blocks, Bodies, BodyMotion, BodyState, FluidContact, MoveState, Posture, SimPos, SimVel,
    VoxelWorld, fluid_contact,
};

use super::assets::CharacterKit;
use crate::net::players::smoothing::{Body, OtherPlayer};
use crate::units::{BLOCKS_PER_SECOND_PER_UNIT, top_speed};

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
    /// Walk, run and swim playback speed follows the actual speed, within `playback_min` to
    /// `playback_max` (multipliers of the clip's own speed).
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
}

impl Anim {
    pub const ALL: [Self; 8] = [
        Self::Idle,
        Self::Walk,
        Self::Run,
        Self::JumpStart,
        Self::Fall,
        Self::Land,
        Self::Swim,
        Self::Tread,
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

    /// Clip playback speed: walk, run and swim follow the actual speed (less foot sliding).
    fn playback_speed(self, motion: Motion, settings: &AnimationSettings) -> f32 {
        // `max` then `min`, not `clamp`, which panics if a value set in code has
        // `playback_min > playback_max`.
        let fit = |ratio: f32| ratio.max(settings.playback_min).min(settings.playback_max);
        match self {
            Self::Walk => fit(motion.speed / motion.gait.walk),
            Self::Run => fit(motion.speed / motion.gait.run),
            Self::Swim => motion
                .fluid
                .filter(|fluid| fluid.swim_speed > 0.0)
                .map_or(1.0, |fluid| fit(motion.speed / fluid.swim_speed)),
            _ => 1.0,
        }
    }
}

/// The shared graph node of each clip.
#[derive(Clone, Copy, Debug)]
pub struct AnimNodes(pub [AnimationNodeIndex; 8]);

impl AnimNodes {
    pub fn get(&self, anim: Anim) -> AnimationNodeIndex {
        let Self([idle, walk, run, jump_start, fall, land, swim, tread]) = *self;
        match anim {
            Anim::Idle => idle,
            Anim::Walk => walk,
            Anim::Run => run,
            Anim::JumpStart => jump_start,
            Anim::Fall => fall,
            Anim::Land => land,
            Anim::Swim => swim,
            Anim::Tread => tread,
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
            gait,
            fluid,
        }
    }
}

/// The clip to play next, given the current one (and whether that one-shot clip has ended).
/// A jump plays `jump_start` once, then `jump_loop` until the ground, then `land` if the
/// character stops there. Off the ground in a deep fluid it swims or treads, and goes on until it
/// stands or leaves the fluid: at the surface a swimmer bobs in and out of the depth.
pub fn next_anim(
    current: Anim,
    current_done: bool,
    motion: Motion,
    settings: &AnimationSettings,
) -> Anim {
    let locomotion = if motion.speed < settings.idle_max_speed {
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
    let grounded = matches!(current, Anim::Idle | Anim::Walk | Anim::Run | Anim::Land);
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

/// `rotation` turned towards the horizontal movement `vel` by the fraction `turn` of the way,
/// always the short way round.
fn turned(rotation: Quat, vel: SimVel, turn: f32) -> Quat {
    let target = Quat::from_rotation_y(facing_yaw(vel.0.x as f32, vel.0.z as f32));
    rotation.slerp(target, turn)
}

/// Links a character model to the entity playing its clips.
#[derive(Component)]
pub struct Animator {
    pub player: Entity,
    pub current: Anim,
}

pub(super) fn plugin(app: &mut App) {
    app.init_resource::<AnimationSettings>().add_systems(
        Update,
        animate
            .run_if(resource_exists::<CharacterKit>)
            .in_set(crate::schedule::ClientSet::Scene),
    );
}

pub(crate) fn animate(
    time: Res<'_, Time>,
    kit: Res<'_, CharacterKit>,
    settings: Res<'_, AnimationSettings>,
    mut models: Query<'_, '_, (&ChildOf, &mut Transform, &mut Animator)>,
    characters: Query<
        '_,
        '_,
        (
            &SimPos,
            &SimVel,
            &MoveState,
            Option<&BodyState>,
            Option<&OtherPlayer>,
        ),
    >,
    (world, blocks, bodies): (
        Option<Res<'_, VoxelWorld>>,
        Option<Res<'_, Blocks>>,
        Res<'_, Bodies>,
    ),
    mut players: Query<'_, '_, (&mut AnimationPlayer, &mut AnimationTransitions)>,
) {
    let Some(nodes) = kit.anims else {
        return;
    };
    let turn = 1.0 - (-settings.turn_rate * time.delta_secs()).exp();
    for (parent, mut transform, mut animator) in &mut models {
        let Ok((&pos, &vel, &movement, held, other)) = characters.get(parent.parent()) else {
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
        let motion = Motion::from_sim(vel, state, Gait::of(body), fluid);
        if motion.speed > settings.face_min_speed {
            transform.rotation = turned(transform.rotation, vel, turn);
        }

        let Ok((mut player, mut transitions)) = players.get_mut(animator.player) else {
            continue;
        };
        let done = player
            .animation(nodes.get(animator.current))
            .is_none_or(ActiveAnimation::is_finished);
        let next = next_anim(animator.current, done, motion, &settings);
        if next != animator.current {
            let active = transitions.play(&mut player, nodes.get(next), next.fade(&settings));
            if next.looping() {
                active.repeat();
            }
            animator.current = next;
        }
        if let Some(active) = player.animation_mut(nodes.get(next)) {
            active.set_speed(next.playback_speed(motion, &settings));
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
            gait: GAIT,
            fluid: None,
        }
    }

    fn air(speed: f32, vertical: f32) -> Motion {
        Motion {
            speed,
            vertical,
            on_ground: false,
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
            assert_eq!(next(current, false, ground(1.28)), Anim::Walk, "sneak");
            assert_eq!(next(current, false, ground(WALK_SPEED)), Anim::Walk);
            assert_eq!(next(current, false, ground(RUN_SPEED)), Anim::Run);
        }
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

    /// From 170° to 190° (−170°): through 180°, not back through 0°.
    #[test]
    fn the_model_turns_the_short_way_round() {
        let heading = |degrees: f32| {
            let (x, z) = (-degrees.to_radians().sin(), -degrees.to_radians().cos());
            SimVel(game_voxel::SubBlockPos::new(
                (x * 600.0) as i32,
                0,
                (z * 600.0) as i32,
            ))
        };
        let start = Quat::from_rotation_y(170_f32.to_radians());
        let half_way = turned(start, heading(-170.0), 0.5);
        let expected = Quat::from_rotation_y(180_f32.to_radians());
        assert!(half_way.angle_between(expected) < 0.01, "{half_way}");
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
