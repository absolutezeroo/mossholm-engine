//! The edit rules: what a break and a placement accept, write and refuse.

mod leaving;
mod place;

use super::*;
use crate::test_app::{BEDROCK, FLOWER, STONE, UNKNOWN, test_registry};
use game_voxel::{ChunkPos, ChunkStorage, Face, SubBlockPos, WORLD_MAX_Y, WORLD_MIN_Y};

const U: i32 = game_voxel::SUB_BLOCK_UNITS;
const NOW: Tick = Tick(100);

/// `try_edit` with the test registry.
fn try_edit(
    world: &mut VoxelWorld,
    edit: Edit,
    players: &[Aabb],
    cooldown: &mut EditCooldown,
    now: Tick,
) -> Result<Applied, EditError> {
    super::try_edit(world, test_registry(), edit, players, cooldown, now)
}

/// Chunk (0,0,0) loaded, all air except a stone floor at y = 0 with bedrock at (0,0,1),
/// a flower at (3,1,0) and an unknown id at (0,0,2).
fn world() -> VoxelWorld {
    let mut world = VoxelWorld::default();
    world.insert_chunk(ChunkPos::new(0, 0, 0), ChunkStorage::default());
    for x in 0..4 {
        for z in 0..4 {
            world.set_block(BlockPos::new(x, 0, z), STONE);
        }
    }
    world.set_block(BlockPos::new(0, 0, 1), BEDROCK);
    world.set_block(BlockPos::new(0, 0, 2), UNKNOWN);
    world.set_block(BlockPos::new(3, 1, 0), FLOWER);
    world
}

fn place(against: BlockPos, block: BlockId) -> Edit {
    Edit::Place {
        against,
        face: Face::PosY,
        block,
        // A click on the centre of the full block's top, as the game sends it.
        aim: game_protocol::PlaceAim::at_face_centre(Face::PosY),
    }
}

fn place_on_floor(x: i32, z: i32) -> Edit {
    place(BlockPos::new(x, 0, z), STONE)
}

/// 0.6 x 1.8 x 0.6 player with feet at `feet` (sub-block units).
fn player(feet: SubBlockPos) -> Aabb {
    Aabb::from_feet(feet, U * 3 / 10, U * 18 / 10)
}

/// Runs `edit` on a fresh world and checks it is rejected with `expected`, leaving the
/// world and the cooldown unchanged.
fn assert_rejected(edit: Edit, players: &[Aabb], cooldown: EditCooldown, expected: EditError) {
    let mut w = world();
    let mut cd = cooldown;
    assert_eq!(try_edit(&mut w, edit, players, &mut cd, NOW), Err(expected));
    assert_eq!(w, world(), "world changed on rejection");
    assert_eq!(cd, cooldown, "cooldown changed on rejection");
}

#[test]
fn break_accepted() {
    let mut w = world();
    let mut cd = EditCooldown::default();
    let pos = BlockPos::new(2, 0, 2);
    let applied = try_edit(&mut w, Edit::Break { block: pos }, &[], &mut cd, NOW);
    assert_eq!(
        applied,
        Ok(Applied {
            pos,
            old: Cell::single(STONE),
            new: Cell::single(BlockId::AIR),
            old_fluid: BlockId::AIR,
            new_fluid: BlockId::AIR,
            others: Vec::new(),
        })
    );
    assert_eq!(w.block(pos), Some(BlockId::AIR));
    assert!(!cd.is_ready(NOW));
}

#[test]
fn break_rejected_when_chunk_not_loaded() {
    let pos = BlockPos::new(40, 0, 0);
    assert_rejected(
        Edit::Break { block: pos },
        &[],
        EditCooldown::default(),
        EditError::NotLoaded(pos),
    );
}

#[test]
fn edits_rejected_out_of_world() {
    // Top of the world: the support is the last row, the target cell is just above it.
    let mut w = world();
    let top = BlockPos::new(0, WORLD_MAX_Y - 1, 0);
    let top_chunk = top.chunk();
    w.insert_chunk(top_chunk, ChunkStorage::Uniform(STONE));
    w.insert_chunk(
        ChunkPos::new(0, top_chunk.y + 1, 0),
        ChunkStorage::default(),
    );
    let before = w.clone();
    let mut cd = EditCooldown::default();
    let above = Face::PosY.neighbor(top);
    let place = Edit::Place {
        against: top,
        face: Face::PosY,
        block: STONE,
        aim: game_protocol::PlaceAim::at_face_centre(Face::PosY),
    };
    let out = Edit::Break { block: above };
    for (edit, expected) in [
        (place, EditError::OutOfWorld(above)),
        (out, EditError::OutOfWorld(above)),
    ] {
        assert_eq!(try_edit(&mut w, edit, &[], &mut cd, NOW), Err(expected));
        assert_eq!(w, before);
    }
    // `neighbor` wraps at the i32 limits: still out of world, no panic.
    let wrap = Edit::Place {
        against: BlockPos::new(i32::MAX, 0, 0),
        face: Face::PosX,
        block: STONE,
        aim: game_protocol::PlaceAim::default(),
    };
    let expected = EditError::OutOfWorld(BlockPos::new(i32::MAX, 0, 0));
    assert_rejected(wrap, &[], EditCooldown::default(), expected);
}

#[test]
fn break_unbreakable_rejected() {
    // Bedrock (flags without BREAKABLE) and an unknown id (never breakable).
    for z in [1, 2] {
        assert_rejected(
            Edit::Break {
                block: BlockPos::new(0, 0, z),
            },
            &[],
            EditCooldown::default(),
            EditError::Unbreakable,
        );
    }
}

#[test]
fn break_air_rejected() {
    assert_rejected(
        Edit::Break {
            block: BlockPos::new(2, 3, 2),
        },
        &[],
        EditCooldown::default(),
        EditError::BreakAir,
    );
}

#[test]
fn cooldown_rejects_until_elapsed() {
    let mut w = world();
    let mut cd = EditCooldown::default();
    assert!(try_edit(&mut w, place_on_floor(1, 1), &[], &mut cd, NOW).is_ok());
    let (armed, before) = (cd, w.clone());
    for dt in 0..EDIT_COOLDOWN_TICKS {
        let now = Tick(NOW.0 + dt);
        assert_eq!(
            try_edit(&mut w, place_on_floor(2, 2), &[], &mut cd, now),
            Err(EditError::Cooldown),
            "dt = {dt}"
        );
        assert_eq!((cd, &w), (armed, &before), "dt = {dt}");
    }
    let ready = Tick(NOW.0 + EDIT_COOLDOWN_TICKS);
    assert!(try_edit(&mut w, place_on_floor(2, 2), &[], &mut cd, ready).is_ok());
}

#[test]
fn cooldown_survives_tick_wrap_around() {
    let mut w = world();
    let mut cd = EditCooldown::default();
    let last = Tick(u32::MAX - 2);
    assert!(try_edit(&mut w, place_on_floor(1, 1), &[], &mut cd, last).is_ok());
    // u32::MAX - 2 + 5 wraps to 2: still 1 tick short.
    let early = Tick(last.0.wrapping_add(EDIT_COOLDOWN_TICKS - 1));
    assert_eq!(early, Tick(2));
    let before = w.clone();
    assert_eq!(
        try_edit(&mut w, place_on_floor(2, 2), &[], &mut cd, early),
        Err(EditError::Cooldown)
    );
    assert_eq!(w, before);
    let ready = Tick(last.0.wrapping_add(EDIT_COOLDOWN_TICKS));
    assert!(try_edit(&mut w, place_on_floor(2, 2), &[], &mut cd, ready).is_ok());
}

#[test]
fn same_edits_give_same_world() {
    let run = || {
        let mut w = world();
        let mut cd = EditCooldown::default();
        let edits = [
            place_on_floor(1, 1),
            Edit::Break {
                block: BlockPos::new(2, 0, 2),
            },
            place_on_floor(3, 3),
        ];
        let results: Vec<_> = edits
            .iter()
            .enumerate()
            .map(|(i, &e)| try_edit(&mut w, e, &[], &mut cd, Tick(NOW.0 + 3 * i as u32)))
            .collect();
        (w, cd, results)
    };
    assert_eq!(run(), run());
}
