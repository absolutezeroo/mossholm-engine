//! Branching blocks in the simulation (forests stage B4, ADR 0034 amendment of 2026-12-21): a
//! branch as thick as its type's `solid_from` collides and carries a walker along it, a
//! thinner one is walked through and never carries anyone, the aim still selects both, and a
//! branch is never a step (as fences are not). The registry is content's, so the shapes are
//! the ones a client derives from the snapshot.

use std::sync::LazyLock;

use game_content::test_support::{ENGINE_DIR, ENGINE_MANIFEST};
use game_voxel::{BlockId, BlockPos, BlockRegistry, ChunkPos, ChunkStorage, SUB_BLOCK_UNITS};

use super::super::*;
use super::input;
use crate::edit::selection_in;
use crate::physics::collision::collision_in;

const U: i32 = SUB_BLOCK_UNITS;
const HALF: i32 = U / 2;
const SIXTEENTH: i32 = U / 16;

/// Air, stone, a slab and a branching block colliding from radius 3.
static REGISTRY: LazyLock<BlockRegistry> = LazyLock::new(|| {
    game_content::load_engine_pack(
        ENGINE_DIR,
        ENGINE_MANIFEST,
        &[
            ("air.ron", "(solid: false, opaque: false, color: (0, 0, 0))"),
            (
                "branch.ron",
                "(color: (1, 1, 1), placeable: false, components: [branching(solid_from: 3)])",
            ),
            (
                "slab.ron",
                "(color: (1, 1, 1), components: [half_cell, shape(collision: boxes([(0, 0, 0, \
                 16, 8, 16)]))])",
            ),
            ("stone.ron", "(color: (1, 1, 1))"),
        ],
    )
    .unwrap()
});

fn id(name: &str) -> BlockId {
    REGISTRY
        .resolve_name(name)
        .and_then(|key| REGISTRY.id_of(&key))
        .unwrap_or_else(|| panic!("no {name}"))
}

fn branch(radius: u8) -> BlockId {
    id(&format!("mossholm:branch[radius={radius}]"))
}

/// Chunks `-1..=0` loaded on every axis, a stone floor whose top is y = 0.
fn floor_world() -> VoxelWorld {
    let mut world = VoxelWorld::default();
    for y in -1..=0 {
        for z in -1..=0 {
            for x in -1..=0 {
                world.insert_chunk(ChunkPos::new(x, y, z), ChunkStorage::default());
            }
        }
    }
    let stone = id("mossholm:stone");
    for z in -32..32 {
        for x in -32..32 {
            world.set_block(BlockPos::new(x, -1, z), stone);
        }
    }
    world
}

/// A player standing still, feet at `(x, y, 0)`, on the ground.
fn standing_at(x: i32, y: i32) -> PlayerState {
    PlayerState {
        pos: SubBlockPos::new(x, y, 0),
        vel: SubBlockPos::default(),
        movement: MoveState {
            on_ground: true,
            coyote_ticks: COYOTE_TICKS,
            ..MoveState::default()
        },
        abilities: MoveAbilities::default(),
        posture: Posture::Standing,
    }
}

/// Walks forward (−Z) for `ticks`.
fn walk_forward(state: &mut PlayerState, world: &VoxelWorld, ticks: usize) {
    for _ in 0..ticks {
        step_player(
            state,
            &BodyMotion::DEFAULT,
            input(0, MoveInput::FORWARD),
            world,
            &REGISTRY,
        );
    }
}

/// A limb along z at `y`, under the cells' centres x = 0: from z = 2 to z = -20.
fn limb_along_z(world: &mut VoxelWorld, radius: u8, y: i32) {
    for z in -20..=2 {
        world.set_block(BlockPos::new(0, y, z), branch(radius));
    }
}

/// A radius-3 limb carries a walker along it, its feet on the limb's top (11/16 of its cell);
/// a radius-2 one does not: the walker standing on it falls through to the floor.
#[test]
fn a_thick_limb_carries_a_walker_and_a_thin_one_does_not() {
    let mut world = floor_world();
    limb_along_z(&mut world, 3, 2);
    let top = 2 * U + 11 * SIXTEENTH;
    let mut s = standing_at(HALF, top);
    walk_forward(&mut s, &world, 40);
    assert_eq!(s.pos.y, top, "on the limb");
    assert!(s.movement.on_ground);
    assert!(s.pos.z < -4 * U, "walked along it: {}", s.pos.z);

    let mut world = floor_world();
    limb_along_z(&mut world, 2, 2);
    let mut s = standing_at(HALF, 2 * U + 10 * SIXTEENTH);
    walk_forward(&mut s, &world, 60);
    assert_eq!(s.pos.y, 0, "fell through the thin limb to the floor");
}

/// Thin branches across the path, at the walker's feet and head, are walked through; the same
/// wall of radius 3 stops it.
#[test]
fn thin_branches_are_walked_through_and_thick_ones_stop_a_walker() {
    for (radius, passes) in [(1, true), (2, true), (3, false), (5, false)] {
        let mut world = floor_world();
        for y in 0..2 {
            for x in -4..4 {
                world.set_block(BlockPos::new(x, y, -2), branch(radius));
            }
        }
        let mut s = standing_at(HALF, 0);
        walk_forward(&mut s, &world, 60);
        assert_eq!(s.pos.y, 0, "radius {radius}: on the floor");
        assert_eq!(s.pos.z < -3 * U, passes, "radius {radius}: z {}", s.pos.z);
    }
}

/// A branch is never a step: from a slab, a radius-3 limb across the path rises only 3/16 above
/// the feet (its top at 11/16, the slab's at 8/16), within the step height, yet stops the
/// walker on the slab, as a fence does.
#[test]
fn a_branch_is_never_a_step() {
    let mut world = floor_world();
    for z in -11..=2 {
        for x in -4..4 {
            world.set_block(BlockPos::new(x, 0, z), id("mossholm:slab"));
        }
    }
    for x in -4..4 {
        world.set_block(BlockPos::new(x, 0, -12), branch(3));
    }
    let mut s = standing_at(HALF, HALF);
    walk_forward(&mut s, &world, 120);
    assert_eq!(s.pos.y, HALF, "still on the slab");
    assert!(s.pos.z > -12 * U, "not past the limb: {}", s.pos.z);
}

/// The aim selects every branch, a thin one with its arms included; only branches from
/// `solid_from` on collide, with the same core and arms.
#[test]
fn the_aim_selects_thin_branches_that_never_collide() {
    let mut world = floor_world();
    world.set_block(BlockPos::new(0, 0, 0), branch(2));
    world.set_block(BlockPos::new(1, 0, 0), branch(2));
    let cell = BlockPos::new(0, 0, 0);
    let selection = selection_in(&world, &REGISTRY, branch(2), cell);
    // The core and its arm toward +x; down, the floor's full top holds it: an arm there too.
    assert_eq!(selection.boxes().len(), 3, "{selection:?}");
    assert!(collision_in(&world, &REGISTRY, branch(2), cell).is_empty());

    world.set_block(BlockPos::new(0, 0, 0), branch(3));
    world.set_block(BlockPos::new(1, 0, 0), branch(3));
    let collision = collision_in(&world, &REGISTRY, branch(3), cell);
    assert_eq!(
        collision.boxes(),
        selection_in(&world, &REGISTRY, branch(3), cell).boxes()
    );
    assert_eq!(collision.boxes().len(), 3, "{collision:?}");
}
