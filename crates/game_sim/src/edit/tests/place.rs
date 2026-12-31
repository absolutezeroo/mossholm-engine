//! Placements: what they write, what they need, and each thing they refuse.

use super::*;

#[test]
fn place_accepted() {
    let mut w = world();
    let mut cd = EditCooldown::default();
    let applied = try_edit(&mut w, place_on_floor(2, 2), &[], &mut cd, NOW);
    let pos = BlockPos::new(2, 1, 2);
    assert_eq!(
        applied,
        Ok(Applied {
            pos,
            old: Cell::single(BlockId::AIR),
            new: Cell::single(STONE),
            old_fluid: BlockId::AIR,
            new_fluid: BlockId::AIR,
            others: Vec::new(),
        })
    );
    assert_eq!(w.block(pos), Some(STONE));
}

/// What an item goes on is what the new block would stand against: the one aimed at, or the one behind it when it
/// takes the place of what is aimed at.
#[test]
fn an_item_goes_only_on_the_blocks_it_says() {
    let w = world();
    let name = |id| test_registry().name(id).unwrap().to_owned();
    let (stone, bedrock) = ([name(STONE)], [name(BEDROCK)]);
    let goes = |edit, on: &[String]| goes_on(&w, test_registry(), edit, &[], on);
    assert!(goes(place_on_floor(2, 2), &stone));
    assert!(goes(place_on_floor(2, 2), &[]));
    assert!(!goes(place_on_floor(2, 2), &bedrock));
    assert!(goes(place(BlockPos::new(0, 0, 1), STONE), &bedrock));
    // What the rules refuse, they say why.
    assert!(goes(place(BlockPos::new(2, 3, 2), STONE), &bedrock));
    assert!(goes(
        Edit::Break {
            block: BlockPos::new(2, 0, 2)
        },
        &bedrock
    ));
}

#[test]
fn place_accepted_with_player_on_cell_boundary() {
    // Target cell (2,1,2): one player standing on top of it, one touching its +X face.
    let on_top = player(SubBlockPos::new(2 * U + U / 2, 2 * U, 2 * U + U / 2));
    let beside = player(SubBlockPos::new(3 * U + U * 3 / 10, U, 2 * U + U / 2));
    let mut w = world();
    let mut cd = EditCooldown::default();
    assert!(
        try_edit(
            &mut w,
            place_on_floor(2, 2),
            &[on_top, beside],
            &mut cd,
            NOW
        )
        .is_ok()
    );
}

#[test]
fn place_rejected_when_player_inside() {
    // Standing on the floor at (2,1,2), and one sub-block unit into the +X face.
    let inside = player(SubBlockPos::new(2 * U + U / 2, U, 2 * U + U / 2));
    let grazing = player(SubBlockPos::new(3 * U + U * 3 / 10 - 1, U, 2 * U + U / 2));
    for p in [inside, grazing] {
        assert_rejected(
            place_on_floor(2, 2),
            &[p],
            EditCooldown::default(),
            EditError::ObstructedByPlayer,
        );
    }
}

/// `against` is the aimed cell; air has no surface to aim at, so a placement
/// naming it is a target that changed (it was a block when clicked), never a placement in
/// mid-air.
#[test]
fn place_against_air_is_a_changed_target() {
    let edit = Edit::Place {
        against: BlockPos::new(2, 5, 2),
        face: Face::PosX,
        block: STONE,
        aim: game_protocol::PlaceAim::at_face_centre(Face::PosX),
    };
    assert_rejected(edit, &[], EditCooldown::default(), EditError::TargetChanged);
}

#[test]
fn place_rejected_on_occupied_cell() {
    // Against (1,0,2) on +X: the cell (2,0,2) is stone.
    let edit = Edit::Place {
        against: BlockPos::new(1, 0, 2),
        face: Face::PosX,
        block: STONE,
        aim: game_protocol::PlaceAim::at_face_centre(Face::PosX),
    };
    assert_rejected(edit, &[], EditCooldown::default(), EditError::Occupied);
}

#[test]
fn place_air_rejected() {
    let edit = Edit::Place {
        against: BlockPos::new(2, 0, 2),
        face: Face::PosY,
        block: BlockId::AIR,
        aim: game_protocol::PlaceAim::default(),
    };
    assert_rejected(
        edit,
        &[],
        EditCooldown::default(),
        EditError::NotPlaceable(BlockId::AIR),
    );
}

#[test]
fn place_unplaceable_rejected() {
    assert_rejected(
        place(BlockPos::new(2, 0, 2), BEDROCK),
        &[],
        EditCooldown::default(),
        EditError::NotPlaceable(BEDROCK),
    );
}

/// A registry whose fluid is flagged placeable (a hostile server's; a pack's is refused at
/// load): never written among the blocks (ADR 0047).
#[test]
fn place_a_fluid_rejected_whatever_its_flags() {
    let shipped = game_content::test_support::shipped_registry();
    let water = shipped
        .id_of(&shipped.resolve_name("mossholm_survival:water").unwrap())
        .unwrap();
    let blocks = shipped
        .iter()
        .map(|(id, name, flags, color)| game_voxel::registry::BlockDef {
            name: name.to_owned(),
            flags: if id == water {
                flags.union(BlockFlags::PLACEABLE)
            } else {
                flags
            },
            color,
        })
        .collect();
    let tags = shipped.tag_defs().to_vec();
    let registry = BlockRegistry::with_types_and_tags(blocks, shipped.type_defs(), tags).unwrap();
    assert!(registry.is(water, BlockFlags::PLACEABLE));
    let mut world = world();
    let before = world.clone();
    let placed = super::super::try_edit(
        &mut world,
        &registry,
        place(BlockPos::new(0, 0, 0), water),
        &[],
        &mut EditCooldown::default(),
        Tick(100),
    );
    assert_eq!(placed, Err(EditError::NotPlaceable(water)));
    let changed = before
        .chunk_positions()
        .any(|chunk| before.chunk(chunk) != world.chunk(chunk));
    assert!(!changed);
}

#[test]
fn place_unknown_id_rejected() {
    assert_rejected(
        place(BlockPos::new(2, 0, 2), UNKNOWN),
        &[],
        EditCooldown::default(),
        EditError::UnknownBlock(UNKNOWN),
    );
}

#[test]
fn place_against_non_solid_block_rejected() {
    assert_rejected(
        place(BlockPos::new(3, 1, 0), STONE),
        &[],
        EditCooldown::default(),
        EditError::NoSupport,
    );
}

#[test]
fn place_against_unknown_id_and_non_solid_placeable_accepted() {
    // Unknown ids are solid, so they support; a non-solid block can still be placed.
    let mut w = world();
    let mut cd = EditCooldown::default();
    let applied = try_edit(
        &mut w,
        place(BlockPos::new(0, 0, 2), FLOWER),
        &[],
        &mut cd,
        NOW,
    );
    assert_eq!(
        applied,
        Ok(Applied {
            pos: BlockPos::new(0, 1, 2),
            old: Cell::single(BlockId::AIR),
            new: Cell::single(FLOWER),
            old_fluid: BlockId::AIR,
            new_fluid: BlockId::AIR,
            others: Vec::new(),
        })
    );
}

#[test]
fn place_into_non_air_cell_rejected() {
    // Against (3,0,0) on +Y: the cell (3,1,0) holds a flower, not air.
    assert_rejected(
        place(BlockPos::new(3, 0, 0), STONE),
        &[],
        EditCooldown::default(),
        EditError::Occupied,
    );
}

#[test]
fn place_rejected_when_target_chunk_not_loaded() {
    // Against (0,0,0) on -X: the cell (-1,0,0) is in chunk (-1,0,0), not loaded.
    let edit = Edit::Place {
        against: BlockPos::new(0, 0, 0),
        face: Face::NegX,
        block: STONE,
        aim: game_protocol::PlaceAim::default(),
    };
    let expected = EditError::NotLoaded(BlockPos::new(-1, 0, 0));
    assert_rejected(edit, &[], EditCooldown::default(), expected);
}

/// A placement writes the state `placement_state` chooses from the aim, into
/// air or a `replaceable` cell; any state but the block's default is refused.
#[test]
fn a_placement_writes_the_aimed_state_into_air_or_a_replaceable_cell() {
    use game_content::test_support::{ENGINE_DIR, ENGINE_MANIFEST};
    use game_protocol::PlaceAim;
    let registry = game_content::blocks::load_engine_pack(
        ENGINE_DIR,
        ENGINE_MANIFEST,
        &[
            ("air.ron", "(solid: false, opaque: false, color: (0, 0, 0))"),
            (
                "grass.ron",
                "(solid: false, opaque: false, color: (0, 0, 0), components: [replaceable])",
            ),
            (
                "log.ron",
                "(color: (1, 1, 1), components: [orientable(family: axis)])",
            ),
            ("stone.ron", "(color: (1, 1, 1))"),
        ],
    )
    .unwrap();
    let id = |key: &str| registry.id_of(key).unwrap();
    let mut world = VoxelWorld::default();
    world.insert_chunk(ChunkPos::new(0, 0, 0), ChunkStorage::default());
    world.set_block(BlockPos::new(0, 0, 0), id("mossholm:stone"));
    world.set_block(BlockPos::new(1, 0, 0), id("mossholm:grass"));
    let log = id("mossholm:log[axis=y]");
    let place = |face, block| Edit::Place {
        against: BlockPos::new(0, 0, 0),
        face,
        block,
        aim: PlaceAim::at_face_centre(face),
    };
    let mut cooldown = EditCooldown::default();
    let mut now = Tick(1000);
    let mut edit = |world: &mut VoxelWorld, edit| {
        now = Tick(now.0 + 100);
        super::super::try_edit(world, &registry, edit, &[], &mut cooldown, now)
    };
    // Into the grass beside: replaced, the log lying along x.
    let applied = edit(&mut world, place(Face::PosX, log)).unwrap();
    assert_eq!(applied.new, Cell::single(id("mossholm:log[axis=x]")));
    assert_eq!(applied.old, Cell::single(id("mossholm:grass")));
    // Into the air above: standing.
    assert_eq!(
        edit(&mut world, place(Face::PosY, log)).unwrap().new,
        Cell::single(id("mossholm:log[axis=y]"))
    );
    // A log is not replaceable; another state than the default is not placeable.
    assert_eq!(
        edit(&mut world, place(Face::PosX, log)),
        Err(EditError::Occupied)
    );
    let lying = id("mossholm:log[axis=z]");
    assert_eq!(
        edit(&mut world, place(Face::NegZ, lying)),
        Err(EditError::NotPlaceable(lying))
    );
}

/// A `replaceable` cell is taken even when its block is not breakable (the
/// liquids' rule: a pack protects a block by not making it replaceable), but never while a
/// player stands in it.
#[test]
fn a_replaceable_cell_is_taken_whatever_breakable_says_but_never_from_a_player() {
    use game_content::test_support::{ENGINE_DIR, ENGINE_MANIFEST};
    use game_protocol::PlaceAim;
    let registry = game_content::blocks::load_engine_pack(
        ENGINE_DIR,
        ENGINE_MANIFEST,
        &[
            ("air.ron", "(solid: false, opaque: false, color: (0, 0, 0))"),
            (
                "water.ron",
                "(solid: false, opaque: false, breakable: false, color: (0, 0, 9), components: [replaceable])",
            ),
            ("stone.ron", "(color: (1, 1, 1))"),
        ],
    )
    .unwrap();
    let (stone, water) = (
        registry.id_of("mossholm:stone").unwrap(),
        registry.id_of("mossholm:water").unwrap(),
    );
    let fresh = || {
        let mut world = VoxelWorld::default();
        world.insert_chunk(ChunkPos::new(0, 0, 0), ChunkStorage::default());
        world.set_block(BlockPos::new(0, 0, 0), stone);
        world.set_block(BlockPos::new(0, 1, 0), water);
        world
    };
    let place = Edit::Place {
        against: BlockPos::new(0, 0, 0),
        face: Face::PosY,
        block: stone,
        aim: PlaceAim::at_face_centre(Face::PosY),
    };
    // A player in the water cell: refused, nothing changed.
    let mut world = fresh();
    let mut cooldown = EditCooldown::default();
    let in_water = player(SubBlockPos::new(U / 2, U, U / 2));
    assert_eq!(
        super::super::try_edit(
            &mut world,
            &registry,
            place,
            &[in_water],
            &mut cooldown,
            NOW
        ),
        Err(EditError::ObstructedByPlayer)
    );
    assert_eq!(world, fresh());
    assert_eq!(cooldown, EditCooldown::default());
    // Nobody there: the unbreakable water is replaced.
    let applied =
        super::super::try_edit(&mut world, &registry, place, &[], &mut cooldown, NOW).unwrap();
    assert_eq!(
        (applied.old, applied.new),
        (Cell::single(water), Cell::single(stone))
    );
}

/// A block that needs a support is placed only on a solid block (here on the
/// stone floor, not against a wall with air below).
#[test]
fn a_block_that_needs_support_stands_only_on_a_solid_block() {
    use game_content::test_support::{ENGINE_DIR, ENGINE_MANIFEST};
    use game_protocol::PlaceAim;
    let registry = game_content::blocks::load_engine_pack(
        ENGINE_DIR,
        ENGINE_MANIFEST,
        &[
            ("air.ron", "(solid: false, opaque: false, color: (0, 0, 0))"),
            (
                "flower.ron",
                "(solid: false, opaque: false, color: (9, 0, 0), components: [requires_support(side: below)])",
            ),
            (
                "grass.ron",
                "(solid: false, opaque: false, color: (0, 9, 0), components: [replaceable])",
            ),
            ("stone.ron", "(color: (1, 1, 1))"),
        ],
    )
    .unwrap();
    let (stone, flower) = (
        registry.id_of("mossholm:stone").unwrap(),
        registry.id_of("mossholm:flower").unwrap(),
    );
    assert_eq!(
        registry.required_support(flower).map(|need| need.face),
        Some(Face::NegY)
    );
    let mut world = VoxelWorld::default();
    world.insert_chunk(ChunkPos::new(0, 0, 0), ChunkStorage::default());
    world.set_block(BlockPos::new(0, 0, 0), stone);
    world.set_block(BlockPos::new(1, 1, 0), stone);
    let place = |against, face| Edit::Place {
        against,
        face,
        block: flower,
        aim: PlaceAim::at_face_centre(face),
    };
    let mut cooldown = EditCooldown::default();
    // Against the wall block's west face, into (0, 1, 0): stone below, it stands.
    assert!(
        super::super::try_edit(
            &mut world,
            &registry,
            place(BlockPos::new(1, 1, 0), Face::NegX),
            &[],
            &mut cooldown,
            NOW
        )
        .is_ok()
    );
    // Against its east face, into (2, 1, 0): air below, refused, nothing changed.
    let before = world.clone();
    let mut cooldown = EditCooldown::default();
    assert_eq!(
        super::super::try_edit(
            &mut world,
            &registry,
            place(BlockPos::new(1, 1, 0), Face::PosX),
            &[],
            &mut cooldown,
            NOW
        ),
        Err(EditError::NoSupport)
    );
    assert_eq!(world, before);
    // Above a replaceable, not solid block (grass): no support either.
    let grass = registry.id_of("mossholm:grass").unwrap();
    world.set_block(BlockPos::new(2, 0, 0), grass);
    let before = world.clone();
    assert_eq!(
        super::super::try_edit(
            &mut world,
            &registry,
            place(BlockPos::new(1, 1, 0), Face::PosX),
            &[],
            &mut cooldown,
            NOW
        ),
        Err(EditError::NoSupport)
    );
    assert_eq!(world, before);
    // The cell below in a chunk not loaded: refused as unknown, nothing changed.
    let mut edge = VoxelWorld::default();
    edge.insert_chunk(ChunkPos::new(0, 0, 0), ChunkStorage::default());
    edge.set_block(BlockPos::new(1, 0, 0), stone);
    let before = edge.clone();
    assert_eq!(
        super::super::try_edit(
            &mut edge,
            &registry,
            place(BlockPos::new(1, 0, 0), Face::NegX),
            &[],
            &mut cooldown,
            NOW
        ),
        Err(EditError::NotLoaded(BlockPos::new(0, -1, 0)))
    );
    assert_eq!(edge, before);
    assert_eq!(cooldown, EditCooldown::default());
}
