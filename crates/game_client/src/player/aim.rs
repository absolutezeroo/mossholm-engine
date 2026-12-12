//! Block targeting in third person: the ray goes from the camera through the screen centre,
//! but starts at the character's depth and the reach is measured from the character's eye
//! (report "Local playable voxel loop", third-person targeting section).

use bevy::prelude::*;
use game_voxel::{BlockPos, RayHit, raycast};

use crate::player::camera::{CameraTarget, EYE_HEIGHT, OrbitCamera};
use game_sim::VoxelWorld;

use crate::coords::block_min;
use crate::terrain::chunks;
use crate::units::to_blocks_f32;

/// Max distance from the eye to the closest point of a targeted block, in blocks: the shared
/// `game_sim::EDIT_REACH` (the server allows one more block).
pub const REACH: f32 = to_blocks_f32(game_sim::EDIT_REACH);

/// Block under the crosshair and the face the ray entered through, if within reach.
#[derive(Resource, Default)]
pub struct TargetedBlock(pub Option<RayHit>);

pub fn plugin(app: &mut App) {
    crate::session::reset_on_leave::<TargetedBlock>(app);
    app.init_resource::<TargetedBlock>()
        .add_systems(
            RunFixedMainLoop,
            // After the camera has been placed for this frame. No aiming from the F4 free
            // camera (the ray would not start behind the player), nor while the pause menu is
            // open or a text field has focus.
            update_target
                .run_if(crate::player::input_gate::player_controls_active)
                .in_set(RunFixedMainLoopSystems::AfterFixedMainLoop)
                .after(crate::player::camera::follow_target),
        )
        .add_systems(Update, draw_target);
}

fn update_target(
    world: Res<'_, VoxelWorld>,
    cameras: Query<'_, '_, &Transform, With<OrbitCamera>>,
    targets: Query<'_, '_, &Transform, With<CameraTarget>>,
    mut targeted: ResMut<'_, TargetedBlock>,
) {
    let (Ok(camera), Ok(target)) = (cameras.single(), targets.single()) else {
        return;
    };
    targeted.0 = aim(
        camera.translation,
        *camera.forward(),
        target.translation + Vec3::Y * EYE_HEIGHT,
        |p| chunks::is_targetable(&world, p),
    );
}

fn draw_target(targeted: Res<'_, TargetedBlock>, mut gizmos: Gizmos<'_, '_>) {
    if let Some(hit) = targeted.0 {
        let center = block_min(hit.block) + 0.5;
        // Slightly larger than the block to avoid z-fighting with its faces.
        gizmos.cube(
            Transform::from_translation(center).with_scale(Vec3::splat(1.004)),
            Color::BLACK,
        );
    }
}

/// First block along the camera ray (`dir`: unit vector) that the predicate `is_solid` accepts
/// (`Some(true)`; `None`, an unloaded cell, stops the ray without a hit), ignoring what lies
/// between the camera and the character's depth, accepted only if [`within_reach`] of `eye`.
/// The game passes `chunks::is_targetable` (any block but air, solid or not).
pub fn aim(
    camera: Vec3,
    dir: Vec3,
    eye: Vec3,
    is_solid: impl FnMut(BlockPos) -> Option<bool>,
) -> Option<RayHit> {
    let start = (eye - camera).dot(dir).max(0.0);
    let origin = camera + dir * start;
    // `origin` is the ray point closest to the eye, so a block within reach is entered less
    // than REACH + √3 (block diagonal) from it.
    let hit = raycast(origin.into(), dir.into(), REACH + 2.0, is_solid)?;
    within_reach(eye, hit.block).then_some(hit)
}

/// Whether the closest point of `block` is at most [`REACH`] from `eye`. The server will
/// replay the same check from its own eye position (with some slack).
pub fn within_reach(eye: Vec3, block: BlockPos) -> bool {
    let min = block_min(block);
    eye.clamp(min, min + 1.0).distance_squared(eye) <= REACH * REACH
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reach_is_measured_to_the_closest_point() {
        let eye = Vec3::new(0.5, 1.62, 0.5);
        // Block x in [5, 6): closest point 4.5 away, centre 5 away.
        assert!(within_reach(eye, BlockPos::new(5, 1, 0)));
        // Block x in [6, 7): 5.5 away.
        assert!(!within_reach(eye, BlockPos::new(6, 1, 0)));
        // Diagonal: closest corner (5, 5) is (4.5, 4.5) away, about 6.36.
        assert!(!within_reach(eye, BlockPos::new(5, 1, 5)));
        // The block the eye is in.
        assert!(within_reach(eye, BlockPos::new(0, 1, 0)));
    }

    #[test]
    fn blocks_between_the_camera_and_the_character_are_ignored() {
        // Camera at z = 10.5 looking towards -Z; eye at z = 4.5. A block at z = 7 is between
        // them, the one at z = 1 is in front of the character.
        let hit = aim(
            Vec3::new(0.5, 1.5, 10.5),
            Vec3::NEG_Z,
            Vec3::new(0.5, 1.5, 4.5),
            |p| Some(p.z == 7 || p.z == 1),
        );
        assert_eq!(hit.map(|h| h.block), Some(BlockPos::new(0, 1, 1)));
    }

    #[test]
    fn out_of_reach_blocks_are_rejected() {
        let hit = aim(
            Vec3::new(0.5, 1.5, 10.5),
            Vec3::NEG_Z,
            Vec3::new(0.5, 1.5, 4.5),
            |p| Some(p.z == -2),
        );
        // Closest point z = -1 is 5.5 from the eye.
        assert_eq!(hit, None);
    }
}
