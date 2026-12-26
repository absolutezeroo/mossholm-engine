//! What a broken block leaves in its place.

use super::*;

/// Blocks that leave another in their place (ADR 0033, amendment of 2026-12-23): a trunk
/// leaves the bare one laid as it was, a web a full block, a vine a plant that needs a floor.
fn leaving() -> BlockRegistry {
    use game_content::test_support::{ENGINE_DIR, ENGINE_MANIFEST};
    game_content::blocks::load_engine_pack(
        ENGINE_DIR,
        ENGINE_MANIFEST,
        &[
            ("air.ron", "(solid: false, opaque: false, color: (0, 0, 0))"),
            (
                "bare.ron",
                "(color: (1, 1, 1), components: [orientable(family: axis)])",
            ),
            (
                "plant.ron",
                "(solid: false, opaque: false, color: (9, 0, 0), components: [requires_support(side: below)])",
            ),
            ("stone.ron", "(color: (1, 1, 1))"),
            (
                "trunk.ron",
                r#"(color: (1, 1, 1), components: [orientable(family: axis), becomes(on_break: "mossholm:bare")])"#,
            ),
            (
                "vine.ron",
                r#"(solid: false, opaque: false, color: (9, 0, 0), components: [becomes(on_break: "mossholm:plant")])"#,
            ),
            (
                "web.ron",
                r#"(solid: false, opaque: false, color: (9, 0, 0), components: [becomes(on_break: "mossholm:stone")])"#,
            ),
        ],
    )
    .unwrap()
}

/// A broken block leaves what its type names, whichever message breaks it, and that breaks in
/// its turn for good.
#[test]
fn a_broken_block_leaves_another() {
    let registry = leaving();
    let id = |key: &str| registry.id_of(key).unwrap();
    let (trunk, bare) = (id("mossholm:trunk[axis=x]"), id("mossholm:bare[axis=x]"));
    let pos = BlockPos::new(1, 1, 1);
    let whole = Edit::Break { block: pos };
    let part = Edit::BreakPart {
        block: pos,
        face: Face::PosY,
        hit: game_protocol::PlaceAim::at_face_centre(Face::PosY).hit,
    };
    for edit in [whole, part] {
        let mut world = VoxelWorld::default();
        world.insert_chunk(ChunkPos::new(0, 0, 0), ChunkStorage::default());
        world.set_block(pos, trunk);
        let mut cooldown = EditCooldown::default();
        let mut at = |tick: u32| {
            super::super::try_edit(&mut world, &registry, edit, &[], &mut cooldown, Tick(tick))
        };
        let applied = at(100).unwrap();
        assert_eq!(applied.old, Cell::single(trunk), "{edit:?}");
        assert_eq!(applied.new, Cell::single(bare), "{edit:?}");
        // The same request again meets the cooldown, never what was left.
        assert_eq!(at(101), Err(EditError::Cooldown));
        let applied = at(100 + EDIT_COOLDOWN_TICKS).unwrap();
        assert_eq!(applied.new, Cell::single(BlockId::AIR), "{edit:?}");
        assert_eq!(world.block(pos), Some(BlockId::AIR));
    }
}

/// What is left stands, or nothing is: the cell under it says, and where that one is not
/// known the break is refused.
#[test]
fn what_is_left_stands_or_is_not_there() {
    let registry = leaving();
    let id = |key: &str| registry.id_of(key).unwrap();
    let (vine, plant) = (id("mossholm:vine"), id("mossholm:plant"));
    let break_at = |world: &mut VoxelWorld, block: BlockPos| {
        let mut cooldown = EditCooldown::default();
        super::super::try_edit(
            world,
            &registry,
            Edit::Break { block },
            &[],
            &mut cooldown,
            NOW,
        )
        .map(|applied| applied.new)
    };
    let mut world = VoxelWorld::default();
    world.insert_chunk(ChunkPos::new(0, 0, 0), ChunkStorage::default());
    let (held, hanging) = (BlockPos::new(1, 2, 1), BlockPos::new(5, 2, 1));
    world.set_block(Face::NegY.neighbor(held), id("mossholm:stone"));
    world.set_block(held, vine);
    world.set_block(hanging, vine);
    assert_eq!(break_at(&mut world, held), Ok(Cell::single(plant)));
    assert_eq!(
        break_at(&mut world, hanging),
        Ok(Cell::single(BlockId::AIR))
    );
    // Over a chunk that is not loaded.
    let edge = BlockPos::new(1, 0, 1);
    world.set_block(edge, vine);
    let before = world.clone();
    assert_eq!(
        break_at(&mut world, edge),
        Err(EditError::NotLoaded(Face::NegY.neighbor(edge)))
    );
    assert_eq!(world, before);
    // Nothing past the world's floor holds it, and nothing there ever loads.
    let floor = BlockPos::new(1, WORLD_MIN_Y, 1);
    world.insert_chunk(floor.chunk(), ChunkStorage::default());
    world.set_block(floor, vine);
    assert_eq!(break_at(&mut world, floor), Ok(Cell::single(BlockId::AIR)));
}

/// A block a player stands in never closes on them by leaving a full one.
#[test]
fn what_is_left_never_holds_a_player() {
    let registry = leaving();
    let id = |key: &str| registry.id_of(key).unwrap();
    let pos = BlockPos::new(1, 1, 1);
    let mut world = VoxelWorld::default();
    world.insert_chunk(ChunkPos::new(0, 0, 0), ChunkStorage::default());
    world.set_block(pos, id("mossholm:web"));
    let before = world.clone();
    let inside = player(SubBlockPos::new(U + U / 2, U, U + U / 2));
    let mut cooldown = EditCooldown::default();
    let mut breaks = |players: &[Aabb]| {
        let edit = Edit::Break { block: pos };
        super::super::try_edit(&mut world, &registry, edit, players, &mut cooldown, NOW)
            .map(|applied| applied.new)
    };
    assert_eq!(breaks(&[inside]), Err(EditError::ObstructedByPlayer));
    assert_eq!(breaks(&[]), Ok(Cell::single(id("mossholm:stone"))));
    assert_ne!(world, before);
    // The refusal alone writes nothing.
    let mut untouched = before.clone();
    let edit = Edit::Break { block: pos };
    let mut cooldown = EditCooldown::default();
    let refused = super::super::try_edit(
        &mut untouched,
        &registry,
        edit,
        &[inside],
        &mut cooldown,
        NOW,
    );
    assert_eq!(refused, Err(EditError::ObstructedByPlayer));
    assert_eq!(untouched, before);
}
