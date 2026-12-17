//! Block targeting in third person: the ray goes from the camera through the screen centre,
//! but starts at the character's depth and the reach is measured from the character's eye
//! (report "Local playable voxel loop", third-person targeting section).

use bevy::prelude::*;
use game_protocol::{Edit, PlaceAim};
use game_voxel::{BlockId, BlockPos, RayCell, RayHit, raycast_cells};

use crate::player::camera::{CameraTarget, EYE_HEIGHT, OrbitCamera};
use game_sim::{Blocks, VoxelWorld};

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
                .run_if(resource_exists::<Blocks>)
                .in_set(RunFixedMainLoopSystems::AfterFixedMainLoop)
                .after(crate::player::camera::follow_target),
        )
        .add_systems(Update, draw_target.run_if(resource_exists::<Blocks>));
}

fn update_target(
    world: Res<'_, VoxelWorld>,
    blocks: Res<'_, Blocks>,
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
        |p| chunks::ray_cell(&world, &blocks.0, p),
    );
}

/// Outlines the targeted block's selection boxes (step B3-2a: a slab's half, a full cube's
/// whole cell as before).
fn draw_target(
    targeted: Res<'_, TargetedBlock>,
    world: Res<'_, VoxelWorld>,
    blocks: Res<'_, Blocks>,
    mut gizmos: Gizmos<'_, '_>,
) {
    let Some(hit) = targeted.0 else {
        return;
    };
    let Some(block) = world.block(hit.block) else {
        return;
    };
    let corner = block_min(hit.block);
    for one in blocks.0.selection(block).boxes() {
        let min = Vec3::from(one.min.map(f32::from)) / 16.0;
        let max = Vec3::from(one.max.map(f32::from)) / 16.0;
        // Slightly larger than the box to avoid z-fighting with its faces.
        gizmos.cube(
            Transform::from_translation(corner + (min + max) / 2.0)
                .with_scale(max - min + Vec3::splat(0.004)),
            Color::BLACK,
        );
    }
}

/// First block along the camera ray (`dir`: unit vector) whose cell `cell_of` gives something
/// to hit (`RayCell::Unknown`, an unloaded cell, stops the ray without a hit), ignoring what
/// lies between the camera and the character's depth, accepted only if [`within_reach`] of
/// `eye`. The game passes `chunks::ray_cell` (each block's selection shape, step B3-2a).
pub fn aim<'a>(
    camera: Vec3,
    dir: Vec3,
    eye: Vec3,
    cell_of: impl FnMut(BlockPos) -> RayCell<'a>,
) -> Option<RayHit> {
    let start = (eye - camera).dot(dir).max(0.0);
    let origin = camera + dir * start;
    // `origin` is the ray point closest to the eye, so a block within reach is entered less
    // than REACH + √3 (block diagonal) from it.
    let hit = raycast_cells(origin.into(), dir.into(), REACH + 2.0, cell_of)?;
    within_reach(eye, hit.block).then_some(hit)
}

/// The aim of a placement against `hit` with the camera turned by `yaw` and `pitch` (radians,
/// negative looks down): the entry point in 1/256 of the hit block per axis, the heading in
/// `MoveInput`'s units, the pitch in quarter turns of 16,384 (ADR 0033, step B1-7). The server
/// computes the placed state from it with the same `game_sim::placement_state`.
pub fn place_aim(hit: &RayHit, yaw: u16, pitch: f32) -> PlaceAim {
    let min = block_min(hit.block);
    let fraction = |axis: usize, low: f32| {
        // `as` saturates and maps NaN to 0: always a byte.
        ((hit.point[axis] - low) * 256.0).floor().clamp(0.0, 255.0) as u8
    };
    PlaceAim {
        hit: [fraction(0, min.x), fraction(1, min.y), fraction(2, min.z)],
        yaw,
        pitch: (pitch / std::f32::consts::FRAC_PI_2 * 16_384.0)
            .round()
            .clamp(-16_384.0, 16_384.0) as i16,
    }
}

/// The placement of `block` (its default state) for a click on `hit` (step B1-7). Against the
/// hit face as a rule; when the hit block is `replaceable` (`BlockFlags::REPLACEABLE`), **into
/// its cell**, against the block behind it along the ray (whose face toward it is the hit
/// face), as Minecraft does for tall grass: the server checks that block is a solid support.
/// `None` without a face (the ray started inside the block).
pub fn place_edit(
    hit: &RayHit,
    replaceable: bool,
    block: BlockId,
    yaw: u16,
    pitch: f32,
) -> Option<Edit> {
    let face = hit.face?;
    let against = if replaceable {
        let [x, y, z] = face.offset();
        BlockPos::new(hit.block.x - x, hit.block.y - y, hit.block.z - z)
    } else {
        hit.block
    };
    // The hit point measured in the support's cell, as the server reads it.
    let aim = place_aim(
        &RayHit {
            block: against,
            ..*hit
        },
        yaw,
        pitch,
    );
    Some(Edit::Place {
        against,
        face,
        block,
        aim,
    })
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

    fn full_if(solid: bool) -> RayCell<'static> {
        if solid { RayCell::Full } else { RayCell::Empty }
    }

    /// The aim's bytes: the entry point within the block, the heading as given, the pitch in
    /// quarter turns, NaN and out-of-range values kept within their range.
    #[test]
    fn a_place_aim_is_quantized_within_its_ranges() {
        let hit = |point: [f32; 3]| RayHit {
            block: BlockPos::new(-2, 5, 3),
            face: Some(game_voxel::Face::PosX),
            point,
            distance: 1.0,
        };
        let aim = place_aim(&hit([-1.0, 5.875, 3.5]), 1234, -std::f32::consts::FRAC_PI_4);
        assert_eq!(aim.hit, [255, 224, 128]);
        assert_eq!((aim.yaw, aim.pitch), (1234, -8192));
        let aim = place_aim(&hit([f32::NAN, 4.0, 9.0]), 0, 10.0);
        assert_eq!(aim.hit, [0, 0, 255]);
        assert_eq!(aim.pitch, 16_384);
        assert_eq!(place_aim(&hit([-2.0, 5.0, 3.0]), 0, -10.0).pitch, -16_384);
    }

    /// A click places against the hit face, or into a replaceable block's own cell, against
    /// the block behind it along the ray.
    #[test]
    fn a_click_on_a_replaceable_block_places_into_its_cell() {
        use game_voxel::Face;
        // Looking down at (3, 1, 0) from above: the ray entered through its top face.
        let hit = RayHit {
            block: BlockPos::new(3, 1, 0),
            face: Some(Face::PosY),
            point: [3.5, 2.0, 0.5],
            distance: 1.0,
        };
        let block = BlockId(7);
        let Some(Edit::Place { against, face, .. }) = place_edit(&hit, false, block, 0, 0.0) else {
            panic!("a placement");
        };
        assert_eq!((against, face), (BlockPos::new(3, 1, 0), Face::PosY));
        let replace = place_edit(&hit, true, block, 0, 0.0).unwrap();
        let Edit::Place { against, face, .. } = replace else {
            panic!("a placement");
        };
        assert_eq!((against, face), (BlockPos::new(3, 0, 0), Face::PosY));
        assert_eq!(replace.cell(), hit.block);
        // From the side, through the east face: the support is west of it.
        let side = RayHit {
            face: Some(Face::PosX),
            ..hit
        };
        assert_eq!(
            place_edit(&side, true, block, 0, 0.0).map(|edit| edit.targeted()),
            Some(BlockPos::new(2, 1, 0))
        );
        assert_eq!(
            place_edit(&RayHit { face: None, ..hit }, true, block, 0, 0.0),
            None
        );
    }

    /// Step B3-2a: the crosshair hits a slab's own top at half height, and goes through its
    /// empty half to the block behind (each block's selection shape, `chunks::ray_cell`).
    #[test]
    fn the_crosshair_hits_a_slab_only_in_its_half() {
        use game_content::test_support::{CORE_DIR, CORE_MANIFEST};
        use game_voxel::{ChunkPos, ChunkStorage, Face};
        let registry = game_content::load_core_pack(
            CORE_DIR,
            CORE_MANIFEST,
            &[
                ("air.ron", "(solid: false, opaque: false, color: (0, 0, 0))"),
                (
                    "slab.ron",
                    "(color: (1, 1, 1), components: [shape(collision: boxes([(0, 0, 0, 16, 8, 16)]))])",
                ),
                ("stone.ron", "(color: (1, 1, 1))"),
            ],
        )
        .unwrap();
        let mut world = VoxelWorld::default();
        world.insert_chunk(ChunkPos::new(0, 0, 0), ChunkStorage::default());
        world.set_block(
            BlockPos::new(1, 1, 1),
            registry.id_of("mossholm:slab").unwrap(),
        );
        world.set_block(
            BlockPos::new(3, 1, 1),
            registry.id_of("mossholm:stone").unwrap(),
        );
        let cell = |p| chunks::ray_cell(&world, &registry, p);
        // Looking down from above the slab: its top, at y = 1.5.
        let eye = Vec3::new(1.5, 3.5, 1.5);
        let hit = aim(eye, Vec3::NEG_Y, eye, cell).unwrap();
        assert_eq!(
            (hit.block, hit.face),
            (BlockPos::new(1, 1, 1), Some(Face::PosY))
        );
        assert!((hit.point[1] - 1.5).abs() < 1e-5, "{hit:?}");
        // Level with its empty upper half: the stone behind it.
        let eye = Vec3::new(0.5, 1.75, 1.5);
        let hit = aim(eye, Vec3::X, eye, cell).unwrap();
        assert_eq!(
            (hit.block, hit.face),
            (BlockPos::new(3, 1, 1), Some(Face::NegX))
        );
        // Level with its lower half: the slab's side.
        let eye = Vec3::new(0.5, 1.25, 1.5);
        let hit = aim(eye, Vec3::X, eye, cell).unwrap();
        assert_eq!(
            (hit.block, hit.face),
            (BlockPos::new(1, 1, 1), Some(Face::NegX))
        );
    }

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
            |p| full_if(p.z == 7 || p.z == 1),
        );
        assert_eq!(hit.map(|h| h.block), Some(BlockPos::new(0, 1, 1)));
    }

    #[test]
    fn out_of_reach_blocks_are_rejected() {
        let hit = aim(
            Vec3::new(0.5, 1.5, 10.5),
            Vec3::NEG_Z,
            Vec3::new(0.5, 1.5, 4.5),
            |p| full_if(p.z == -2),
        );
        // Closest point z = -1 is 5.5 from the eye.
        assert_eq!(hit, None);
    }

    /// Characterization of the owner's audit, D01 (2026-12-17): the current placement
    /// contract on a replaceable plant. A plant at (0, 1, 0) on solid ground; clicked on its
    /// east face, the client places into the plant's cell against the block behind it along
    /// the ray, (-1, 1, 0), which is air: the shared rules refuse it (`NoSupport`), though the
    /// plant stands on solid ground. Clicked from above it works. This pins today's limit so
    /// that B3's placement contract (aimed surface, support and written cell told apart)
    /// changes it on purpose: when it does, this test is updated with it.
    #[test]
    fn a_side_click_on_a_plant_needs_a_support_behind_it_today() {
        use game_content::test_support::{CORE_DIR, CORE_MANIFEST};
        use game_sim::{EditCooldown, EditError, Tick, VoxelWorld};
        use game_voxel::{BlockFlags, ChunkPos, ChunkStorage, Face};
        let registry = game_content::load_core_pack(
            CORE_DIR,
            CORE_MANIFEST,
            &[
                ("air.ron", "(solid: false, opaque: false, color: (0, 0, 0))"),
                (
                    "plant.ron",
                    "(solid: false, opaque: false, color: (0, 9, 0), components: [replaceable])",
                ),
                ("stone.ron", "(color: (1, 1, 1))"),
            ],
        )
        .unwrap();
        let (stone, plant) = (
            registry.id_of("mossholm:stone").unwrap(),
            registry.id_of("mossholm:plant").unwrap(),
        );
        assert!(registry.is(plant, BlockFlags::REPLACEABLE));
        let fresh = || {
            let mut world = VoxelWorld::default();
            for x in [-1, 0] {
                world.insert_chunk(ChunkPos::new(x, 0, 0), ChunkStorage::default());
            }
            world.set_block(BlockPos::new(0, 0, 0), stone);
            world.set_block(BlockPos::new(0, 1, 0), plant);
            world
        };
        let click = |face, point| RayHit {
            block: BlockPos::new(0, 1, 0),
            face: Some(face),
            point,
            distance: 1.0,
        };
        let place = |world: &mut VoxelWorld, hit: RayHit| {
            let edit = place_edit(&hit, true, stone, 0, 0.0).unwrap();
            let result = game_sim::try_edit(
                world,
                &registry,
                edit,
                &[],
                &mut EditCooldown::default(),
                Tick(100),
            );
            (edit, result.map(|applied| applied.pos))
        };
        // From the east side: support taken at (-1, 1, 0), air, refused.
        let (edit, result) = place(&mut fresh(), click(Face::PosX, [1.0, 1.5, 0.5]));
        assert_eq!(edit.targeted(), BlockPos::new(-1, 1, 0));
        assert_eq!(edit.cell(), BlockPos::new(0, 1, 0));
        assert_eq!(result, Err(EditError::NoSupport));
        // From above: support taken at the ground, the plant replaced.
        let (_, result) = place(&mut fresh(), click(Face::PosY, [0.5, 2.0, 0.5]));
        assert_eq!(result, Ok(BlockPos::new(0, 1, 0)));
    }
}
