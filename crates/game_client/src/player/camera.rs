//! Hand-written third-person orbit camera (no Bevy 0.20 crate offers one, see the
//! "Boucle jouable voxel locale" report): mouse yaw/pitch, scroll zoom, pivot at eye height
//! above the [`CameraTarget`], voxel collision "fast in, slow out".
//!
//! Presentation only: the simulation never reads the camera, except its yaw sampled into
//! `MoveInput` (see [`OrbitCamera::move_yaw`]).

use std::f32::consts::TAU;

use bevy::{
    input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll, MouseScrollPixelsPerLine},
    prelude::*,
    window::{CursorGrabMode, CursorOptions, PrimaryWindow},
};
use game_voxel::{BlockPos, raycast};

use game_sim::{Blocks, VoxelWorld};

use crate::debug::free_camera::camera_attached;
use crate::terrain::chunks;

/// Eye (and camera pivot) height above the target's feet, in blocks.
pub const EYE_HEIGHT: f32 = game_sim::EYE_HEIGHT as f32 / game_voxel::SUB_BLOCK_UNITS as f32;
/// Radians per mouse count (same order as Bevy's `physics_in_fixed_timestep` example).
const MOUSE_SENSITIVITY: f32 = 0.003;
/// Pitch range; negative looks down. Also the range `game/look` accepts.
pub const PITCH_MIN: f32 = -80.0 * TAU / 360.0;
pub const PITCH_MAX: f32 = 60.0 * TAU / 360.0;
const ZOOM_MIN: f32 = 2.0;
const ZOOM_MAX: f32 = 15.0;
const ZOOM_PER_LINE: f32 = 1.0;
/// Distance smoothing rate (1/s): scroll zoom and easing back out after a collision.
const DISTANCE_LAMBDA: f32 = 5.0;
/// Kept between the camera and the first solid block.
const COLLISION_MARGIN: f32 = 0.2;
/// Half size of the square of extra collision rays around the camera (near-plane padding).
const COLLISION_SPREAD: f32 = 0.25;
/// Below this camera distance the target's mesh is hidden (we would see inside it).
const HIDE_TARGET_DISTANCE: f32 = 0.7;

/// The entity the camera orbits around; its `Transform` translation is at its feet.
#[derive(Component)]
pub struct CameraTarget;

#[derive(Component)]
pub struct OrbitCamera {
    /// Radians, same convention as `Quat::from_rotation_y`: 0 looks towards -Z.
    pub yaw: f32,
    /// Radians, negative looks down.
    pub pitch: f32,
    /// Wanted distance (scroll).
    zoom: f32,
    /// Current distance after smoothing and collision.
    distance: f32,
}

impl Default for OrbitCamera {
    fn default() -> Self {
        Self {
            yaw: 0.0,
            pitch: -0.35,
            zoom: 6.0,
            distance: 6.0,
        }
    }
}

impl OrbitCamera {
    /// Camera yaw in the `game_protocol::MoveInput::yaw` convention.
    pub fn move_yaw(&self) -> u16 {
        yaw_to_u16(self.yaw)
    }

    fn rotation(&self) -> Quat {
        Quat::from_euler(EulerRot::YXZ, self.yaw, self.pitch, 0.0)
    }
}

pub fn plugin(app: &mut App) {
    app.add_systems(
        RunFixedMainLoop,
        // Before the fixed loop: the tick must see this frame's yaw (Bevy's
        // `physics_in_fixed_timestep` example).
        // Paused while the F4 free camera drives the camera and the cursor.
        (grab_cursor, mouse_look)
            .chain()
            .run_if(camera_attached)
            .in_set(RunFixedMainLoopSystems::BeforeFixedMainLoop),
    )
    .add_systems(
        RunFixedMainLoop,
        // After the fixed loop: follows the (future) interpolated target position.
        follow_target
            .run_if(camera_attached)
            .in_set(RunFixedMainLoopSystems::AfterFixedMainLoop),
    );
}

/// Left click grabs and hides the cursor, Escape (or losing focus) releases it.
pub(crate) fn grab_cursor(
    mut windows: Query<'_, '_, (&Window, &mut CursorOptions), With<PrimaryWindow>>,
    mouse: Res<'_, ButtonInput<MouseButton>>,
    keys: Res<'_, ButtonInput<KeyCode>>,
) {
    let Ok((window, mut cursor)) = windows.single_mut() else {
        return;
    };
    let grabbed = cursor.grab_mode != CursorGrabMode::None;
    if grabbed && (keys.just_pressed(KeyCode::Escape) || !window.focused) {
        cursor.grab_mode = CursorGrabMode::None;
        cursor.visible = true;
    } else if !grabbed && window.focused && mouse.just_pressed(MouseButton::Left) {
        cursor.grab_mode = CursorGrabMode::Locked;
        cursor.visible = false;
    }
}

pub(crate) fn mouse_look(
    windows: Query<'_, '_, &CursorOptions, With<PrimaryWindow>>,
    motion: Res<'_, AccumulatedMouseMotion>,
    scroll: Res<'_, AccumulatedMouseScroll>,
    pixels_per_line: Res<'_, MouseScrollPixelsPerLine>,
    mut cameras: Query<'_, '_, &mut OrbitCamera>,
) {
    let Ok(mut orbit) = cameras.single_mut() else {
        return;
    };
    let lines = scroll.to_lines(&pixels_per_line).delta.y;
    orbit.zoom = (orbit.zoom - lines * ZOOM_PER_LINE).clamp(ZOOM_MIN, ZOOM_MAX);
    if windows
        .single()
        .is_ok_and(|cursor| cursor.grab_mode != CursorGrabMode::None)
    {
        // Not scaled by dt: the motion is already the whole frame's movement.
        orbit.yaw = (orbit.yaw - motion.delta.x * MOUSE_SENSITIVITY).rem_euclid(TAU);
        orbit.pitch =
            (orbit.pitch - motion.delta.y * MOUSE_SENSITIVITY).clamp(PITCH_MIN, PITCH_MAX);
    }
}

pub fn follow_target(
    time: Res<'_, Time>,
    world: Res<'_, VoxelWorld>,
    blocks: Res<'_, Blocks>,
    mut cameras: Query<'_, '_, (&mut OrbitCamera, &mut Transform)>,
    mut targets: Query<
        '_,
        '_,
        (&Transform, &mut Visibility),
        (With<CameraTarget>, Without<OrbitCamera>),
    >,
) {
    let (Ok((mut orbit, mut transform)), Ok((target, mut visibility))) =
        (cameras.single_mut(), targets.single_mut())
    else {
        return;
    };
    let rotation = orbit.rotation();
    let pivot = target.translation + Vec3::Y * EYE_HEIGHT;
    let back = rotation * Vec3::Z;
    let allowed = camera_distance(
        pivot,
        back,
        rotation * Vec3::X,
        rotation * Vec3::Y,
        orbit.zoom,
        |p| chunks::is_solid(&world, &blocks, p),
    );
    // Smooth towards the zoom, but never stay behind a wall: pull in instantly.
    let t = 1.0 - (-DISTANCE_LAMBDA * time.delta_secs()).exp();
    orbit.distance = (orbit.distance + (orbit.zoom - orbit.distance) * t).min(allowed);

    *transform = Transform::from_translation(pivot + back * orbit.distance).with_rotation(rotation);
    visibility.set_if_neq(if orbit.distance < HIDE_TARGET_DISTANCE {
        Visibility::Hidden
    } else {
        Visibility::Inherited
    });
}

/// How far behind `pivot` (along the unit vector `back`) the camera can sit, up to `wanted`,
/// without terrain between the pivot and the camera. Casts a centre ray plus four rays
/// towards the corners of a small square around the camera (`right`, `up`: unit vectors of
/// the camera), like Veloren. Unknown blocks do not block.
pub fn camera_distance(
    pivot: Vec3,
    back: Vec3,
    right: Vec3,
    up: Vec3,
    wanted: f32,
    mut is_solid: impl FnMut(BlockPos) -> Option<bool>,
) -> f32 {
    let mut distance = wanted;
    for (dx, dy) in [
        (0.0, 0.0),
        (-1.0, -1.0),
        (1.0, -1.0),
        (-1.0, 1.0),
        (1.0, 1.0),
    ] {
        let ray = back * wanted + (right * dx + up * dy) * COLLISION_SPREAD;
        let length = ray.length();
        if let Some(hit) = raycast(pivot.into(), ray.into(), length, &mut is_solid) {
            // Projected on `back`: how far behind the pivot this ray gets.
            let along = hit.distance * ray.dot(back) / length;
            distance = distance.min(along - COLLISION_MARGIN);
        }
    }
    distance.max(0.0)
}

/// Radians (`Quat::from_rotation_y` convention, 0 = -Z) to the `MoveInput` yaw: one unit is
/// 2π/65536, wrapping.
pub fn yaw_to_u16(yaw: f32) -> u16 {
    // `as` saturates on overflow and maps NaN to 0; 65536 wraps to 0 through `u32`.
    ((yaw.rem_euclid(TAU) / TAU * 65_536.0).round() as u32 & 0xFFFF) as u16
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Wall of solid blocks filling the plane z = `wall_z` (all x, y).
    fn wall(wall_z: i32) -> impl FnMut(BlockPos) -> Option<bool> {
        move |p| Some(p.z == wall_z)
    }

    #[test]
    fn camera_stops_in_front_of_a_wall() {
        // Pivot at z = 0.5, camera wanted 6 blocks behind (+Z), wall at z in [3, 4).
        let d = camera_distance(
            Vec3::new(0.5, 10.5, 0.5),
            Vec3::Z,
            Vec3::X,
            Vec3::Y,
            6.0,
            wall(3),
        );
        assert!((d - (2.5 - COLLISION_MARGIN)).abs() < 1e-4, "{d}");
    }

    #[test]
    fn camera_keeps_its_distance_without_obstacle() {
        let d = camera_distance(Vec3::splat(0.5), Vec3::Z, Vec3::X, Vec3::Y, 6.0, wall(50));
        assert_eq!(d, 6.0);
    }

    #[test]
    fn corner_ray_catches_a_thin_pillar_beside_the_centre_ray() {
        // A one-block pillar at x = 1, off the centre ray (x = 0.9) but within the spread.
        let d = camera_distance(
            Vec3::new(0.9, 10.5, 0.5),
            Vec3::Z,
            Vec3::X,
            Vec3::Y,
            6.0,
            |p| Some(p.x == 1 && p.z == 4),
        );
        assert!(d < 6.0 - COLLISION_MARGIN, "{d}");
    }

    #[test]
    fn camera_never_goes_behind_the_pivot() {
        // Pivot inside a solid block.
        let d = camera_distance(Vec3::splat(0.5), Vec3::Z, Vec3::X, Vec3::Y, 6.0, |_| {
            Some(true)
        });
        assert_eq!(d, 0.0);
    }

    #[test]
    fn unknown_blocks_do_not_pull_the_camera_in() {
        let d = camera_distance(Vec3::splat(0.5), Vec3::Z, Vec3::X, Vec3::Y, 6.0, |_| None);
        assert_eq!(d, 6.0);
    }

    #[test]
    fn yaw_convention_matches_move_input() {
        use std::f32::consts::{FRAC_PI_2, PI};
        // The radians convention itself: yaw π/2 turns -Z into -X.
        let forward = Quat::from_rotation_y(FRAC_PI_2) * Vec3::NEG_Z;
        assert!(forward.abs_diff_eq(Vec3::NEG_X, 1e-6));
        assert_eq!(yaw_to_u16(0.0), 0); // -Z
        assert_eq!(yaw_to_u16(FRAC_PI_2), 16_384); // -X
        assert_eq!(yaw_to_u16(PI), 32_768); // +Z
        assert_eq!(yaw_to_u16(-FRAC_PI_2), 49_152); // +X
        assert_eq!(yaw_to_u16(TAU), 0);
        assert_eq!(yaw_to_u16(TAU - 1e-6), 0); // rounds up to 65536, wraps
    }
}
