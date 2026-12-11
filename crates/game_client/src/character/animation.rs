//! Drives every character's clips from its simulated motion (`SimVel`, `MoveState`, both
//! replicated, so remote players animate like the local one), with one `AnimationGraph`
//! shared by all characters (`many_foxes` pattern) and `AnimationTransitions` crossfades.
//! The model also turns, smoothed, towards its horizontal movement direction.
//!
//! Clip names are a contract with `tools/voxel_models/humanoid.py` (skill
//! `voxel-character-art`). Every full-body clip must key all the bones it may inherit from
//! another clip: Bevy leaves a property no active clip animates at its last value.

use std::time::Duration;

use bevy::animation::ActiveAnimation;
use bevy::prelude::*;
use game_sim::{GROUND_MOMENTUM, MoveState, SPRINT_ACCEL, SimVel, TICK_HZ, WALK_ACCEL};
use game_voxel::SUB_BLOCK_UNITS;

use super::assets::CharacterKit;

/// Ground top speeds of the simulation, blocks/s: the clips' reference speeds (derived from
/// `game_sim`, not tunables).
const WALK_SPEED: f32 = top_speed(WALK_ACCEL);
const RUN_SPEED: f32 = top_speed(SPRINT_ACCEL);
/// From this speed on, the run clip plays: halfway between walking and sprinting.
const RUN_MIN_SPEED: f32 = (WALK_SPEED + RUN_SPEED) / 2.0;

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
    /// Walk and run playback speed follows the actual speed, within `playback_min` to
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

/// Blocks/s reached on the ground with this acceleration: `accel / (1 − momentum)`.
const fn top_speed(accel: i32) -> f32 {
    accel as f32 * 65_536.0 / (65_536 - GROUND_MOMENTUM) as f32 * TICK_HZ as f32
        / SUB_BLOCK_UNITS as f32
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
}

impl Anim {
    pub const ALL: [Self; 6] = [
        Self::Idle,
        Self::Walk,
        Self::Run,
        Self::JumpStart,
        Self::Fall,
        Self::Land,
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

    /// Clip playback speed: walk and run follow the actual speed (less foot sliding).
    fn playback_speed(self, speed: f32, settings: &AnimationSettings) -> f32 {
        // `max` then `min`, not `clamp`, which panics if a value set in code has
        // `playback_min > playback_max`.
        let fit = |ratio: f32| ratio.max(settings.playback_min).min(settings.playback_max);
        match self {
            Self::Walk => fit(speed / WALK_SPEED),
            Self::Run => fit(speed / RUN_SPEED),
            _ => 1.0,
        }
    }
}

/// The shared graph node of each clip.
#[derive(Clone, Copy, Debug)]
pub struct AnimNodes(pub [AnimationNodeIndex; 6]);

impl AnimNodes {
    pub fn get(&self, anim: Anim) -> AnimationNodeIndex {
        let Self([idle, walk, run, jump_start, fall, land]) = *self;
        match anim {
            Anim::Idle => idle,
            Anim::Walk => walk,
            Anim::Run => run,
            Anim::JumpStart => jump_start,
            Anim::Fall => fall,
            Anim::Land => land,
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
}

impl Motion {
    fn from_sim(vel: SimVel, state: MoveState) -> Self {
        let per_second = TICK_HZ as f32 / SUB_BLOCK_UNITS as f32;
        let v = vel.0;
        Self {
            speed: Vec2::new(v.x as f32, v.z as f32).length() * per_second,
            vertical: v.y as f32 * per_second,
            on_ground: state.on_ground,
        }
    }
}

/// The clip to play next, given the current one (and whether that one-shot clip has ended).
/// A jump plays `jump_start` once, then `jump_loop` until the ground, then `land` if the
/// character stops there.
pub fn next_anim(
    current: Anim,
    current_done: bool,
    motion: Motion,
    settings: &AnimationSettings,
) -> Anim {
    let locomotion = if motion.speed < settings.idle_max_speed {
        Anim::Idle
    } else if motion.speed < RUN_MIN_SPEED {
        Anim::Walk
    } else {
        Anim::Run
    };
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

/// Links a character model to the entity playing its clips.
#[derive(Component)]
pub struct Animator {
    pub player: Entity,
    pub current: Anim,
}

pub(super) fn plugin(app: &mut App) {
    app.init_resource::<AnimationSettings>()
        .add_systems(Update, animate.run_if(resource_exists::<CharacterKit>));
}

fn animate(
    time: Res<'_, Time>,
    kit: Res<'_, CharacterKit>,
    settings: Res<'_, AnimationSettings>,
    mut models: Query<'_, '_, (&ChildOf, &mut Transform, &mut Animator)>,
    bodies: Query<'_, '_, (&SimVel, &MoveState)>,
    mut players: Query<'_, '_, (&mut AnimationPlayer, &mut AnimationTransitions)>,
) {
    let Some(nodes) = kit.anims else {
        return;
    };
    let turn = 1.0 - (-settings.turn_rate * time.delta_secs()).exp();
    for (parent, mut transform, mut animator) in &mut models {
        let Ok((&vel, &state)) = bodies.get(parent.parent()) else {
            continue;
        };
        let motion = Motion::from_sim(vel, state);
        if motion.speed > settings.face_min_speed {
            let target = Quat::from_rotation_y(facing_yaw(vel.0.x as f32, vel.0.z as f32));
            transform.rotation = transform.rotation.slerp(target, turn);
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
            active.set_speed(next.playback_speed(motion.speed, &settings));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::f32::consts::FRAC_PI_2;

    use super::*;

    fn ground(speed: f32) -> Motion {
        Motion {
            speed,
            vertical: 0.0,
            on_ground: true,
        }
    }

    fn air(speed: f32, vertical: f32) -> Motion {
        Motion {
            speed,
            vertical,
            on_ground: false,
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
        assert_eq!(
            next(Anim::Walk, false, air(WALK_SPEED, -1.0)),
            Anim::Walk
        );
        assert_eq!(next(Anim::Idle, false, air(0.0, -4.0)), Anim::Fall);
        // Already falling: stays so whatever the speed.
        assert_eq!(next(Anim::Fall, false, air(0.0, -0.5)), Anim::Fall);
    }

    #[test]
    fn motion_converts_sim_units_to_blocks_per_second() {
        let vel = SimVel(game_voxel::SubBlockPos::new(
            3 * 4096 / 30,
            -4096 / 30,
            4 * 4096 / 30,
        ));
        let motion = Motion::from_sim(vel, MoveState::default());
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
