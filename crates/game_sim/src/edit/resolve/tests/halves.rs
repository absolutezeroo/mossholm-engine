//! Half blocks of one kind: which half a hit gives, and when two of them make the double one.

use super::*;

/// Study test 1: a second half clicked on a bottom slab's top completes its cell.
#[test]
fn a_slab_clicked_on_its_top_half_becomes_double() {
    let mut scene = Scene::new();
    scene.set(SLAB_AT, "mossholm:stone_slab[half_cell=bottom]");
    assert_eq!(
        scene.place(SLAB_AT, Face::PosY, "mossholm:stone_slab", ON_HALF_TOP, &[]),
        scene.placed(SLAB_AT, "mossholm:stone_slab[half_cell=double]")
    );
}

/// Study test 7: a top slab clicked on its bottom completes; clicked on its side (its
/// occupied half), the new slab goes beside it, as the half hit says.
#[test]
fn a_top_slab_completes_from_below_and_places_beside_from_its_side() {
    let mut scene = Scene::new();
    scene.set(SLAB_AT, "mossholm:stone_slab[half_cell=top]");
    assert_eq!(
        scene.place(
            SLAB_AT,
            Face::NegY,
            "mossholm:stone_slab",
            ON_HALF_BOTTOM,
            &[]
        ),
        scene.placed(SLAB_AT, "mossholm:stone_slab[half_cell=double]")
    );
    // Its east face, in its upper half: beside it, a top slab too.
    assert_eq!(
        scene.place(
            SLAB_AT,
            Face::PosX,
            "mossholm:stone_slab",
            [255, 200, 128],
            &[]
        ),
        scene.placed(BlockPos::new(2, 1, 1), "mossholm:stone_slab[half_cell=top]")
    );
    // A bottom slab's side, in its lower half: beside it, a bottom slab.
    scene.set(SLAB_AT, "mossholm:stone_slab[half_cell=bottom]");
    assert_eq!(
        scene.place(
            SLAB_AT,
            Face::PosX,
            "mossholm:stone_slab",
            [255, 60, 128],
            &[]
        ),
        scene.placed(
            BlockPos::new(2, 1, 1),
            "mossholm:stone_slab[half_cell=bottom]"
        )
    );
}

/// A half beside a block completes the half already in the cell when it is the other half;
/// the same half is refused (the cell is taken), never written elsewhere.
#[test]
fn a_half_placed_into_a_cell_with_the_other_half_completes_it() {
    let mut scene = Scene::new();
    scene.set(SLAB_AT, "mossholm:stone");
    let beside = BlockPos::new(2, 1, 1);
    scene.set(beside, "mossholm:stone_slab[half_cell=bottom]");
    // The stone's east face, upper half: a top half, into the bottom slab's cell.
    assert_eq!(
        scene.place(
            SLAB_AT,
            Face::PosX,
            "mossholm:stone_slab",
            [255, 200, 128],
            &[]
        ),
        scene.placed(beside, "mossholm:stone_slab[half_cell=double]")
    );
    assert_eq!(
        scene.place(
            SLAB_AT,
            Face::PosX,
            "mossholm:stone_slab",
            [255, 60, 128],
            &[]
        ),
        Err(EditError::Occupied)
    );
}

/// Step M3 (ADR 0036 amendment of 2026-12-18): a slab of another material clicked on a
/// slab's open face fills its empty half, the two making a mixed cell (it was placed above
/// before, as Minecraft does); a double slab is a full block to place on.
#[test]
fn another_slab_fills_the_empty_half_and_a_double_one_places_above() {
    let mut scene = Scene::new();
    scene.set(SLAB_AT, "mossholm:stone_slab[half_cell=bottom]");
    let upper = scene.id("mossholm:oak_slab[half_cell=top]");
    assert_eq!(
        scene.place(SLAB_AT, Face::PosY, "mossholm:oak_slab", ON_HALF_TOP, &[]),
        Ok(Resolution {
            pos: SLAB_AT,
            state: upper,
            cell: game_voxel::Cell {
                first: scene.id("mossholm:stone_slab[half_cell=bottom]"),
                second: upper,
            },
            others: Vec::new(),
        })
    );
    scene.set(SLAB_AT, "mossholm:stone_slab[half_cell=double]");
    assert_eq!(
        scene.place(
            SLAB_AT,
            Face::PosY,
            "mossholm:stone_slab",
            [128, 255, 128],
            &[]
        ),
        scene.placed(
            BlockPos::new(1, 2, 1),
            "mossholm:stone_slab[half_cell=bottom]"
        )
    );
}

/// Study test 5's rule: a click on a slab completed since (its top no longer at half height)
/// is refused, never redirected above it.
#[test]
fn a_second_click_on_a_slab_completed_meanwhile_is_refused() {
    let mut scene = Scene::new();
    scene.set(SLAB_AT, "mossholm:stone_slab[half_cell=bottom]");
    let first = scene
        .place(SLAB_AT, Face::PosY, "mossholm:stone_slab", ON_HALF_TOP, &[])
        .unwrap();
    scene.world.set_block(first.pos, first.state);
    assert_eq!(
        scene.place(SLAB_AT, Face::PosY, "mossholm:stone_slab", ON_HALF_TOP, &[]),
        Err(EditError::TargetChanged)
    );
    // A hit on no face of the aimed block: refused too (and on air, nothing to aim at).
    assert_eq!(
        scene.place(
            BlockPos::new(1, 0, 1),
            Face::PosY,
            "mossholm:stone",
            [128, 128, 128],
            &[]
        ),
        Err(EditError::TargetChanged)
    );
    assert_eq!(
        scene.place(
            BlockPos::new(1, 3, 1),
            Face::PosY,
            "mossholm:stone",
            [128, 255, 128],
            &[]
        ),
        Err(EditError::TargetChanged)
    );
}

/// Step M1: vertical halves complete as top and bottom do: a click on a vertical slab's open
/// face, or a vertical slab placed into the cell beside it against the other side, gives the
/// double slab.
#[test]
fn opposite_vertical_halves_make_the_double_slab() {
    let registry = game_content::load_engine_pack(
        ENGINE_DIR,
        ENGINE_MANIFEST,
        &[
            ("air.ron", "(solid: false, opaque: false, color: (0, 0, 0))"),
            (
                "slab.ron",
                "(color: (1, 1, 1), components: [half_cell, shape(collision: boxes([(0, 0, 0, 16, 8, 16)]))])",
            ),
            ("stone.ron", "(color: (1, 1, 1))"),
        ],
    )
    .unwrap();
    let id = |key: &str| registry.id_of(key).unwrap();
    let mut world = VoxelWorld::default();
    world.insert_chunk(ChunkPos::new(0, 0, 0), ChunkStorage::default());
    let at = BlockPos::new(2, 2, 2);
    world.set_block(at, id("mossholm:slab[half_cell=north]"));
    // Its open face looks south (+Z), at the cell's middle (hit z = 128).
    let slab = id("mossholm:slab[half_cell=bottom]");
    let resolution = resolve_place(
        &world,
        &registry,
        at,
        Face::PosZ,
        slab,
        &PlaceAim {
            hit: [128, 128, 128],
            yaw: 0,
            pitch: 0,
            sneak: true,
        },
        &[],
    )
    .unwrap();
    assert_eq!(resolution.pos, at);
    assert_eq!(resolution.state, id("mossholm:slab[half_cell=double]"));
    // A west half beside an east one: placed from the stone east of the cell, sneaking, on its
    // west face, it lies against that stone (east) and completes the west half there.
    let cell = BlockPos::new(5, 2, 2);
    world.set_block(cell, id("mossholm:slab[half_cell=west]"));
    world.set_block(Face::PosX.neighbor(cell), id("mossholm:stone"));
    let resolution = resolve_place(
        &world,
        &registry,
        Face::PosX.neighbor(cell),
        Face::NegX,
        slab,
        &PlaceAim {
            hit: [0, 128, 128],
            yaw: 0,
            pitch: 0,
            sneak: true,
        },
        &[],
    )
    .unwrap();
    assert_eq!(
        (resolution.pos, resolution.state),
        (cell, id("mossholm:slab[half_cell=double]"))
    );
}

/// Review of M1: only opposite halves of one slab complete a cell; a perpendicular vertical
/// half, a vertical half on a bottom one, or the same half again is refused as occupied. A
/// vertical half collides and is aimed at as its own half.
#[test]
fn only_opposite_halves_complete_and_vertical_halves_are_their_half() {
    let registry = game_content::load_engine_pack(
        ENGINE_DIR,
        ENGINE_MANIFEST,
        &[
            ("air.ron", "(solid: false, opaque: false, color: (0, 0, 0))"),
            (
                "slab.ron",
                "(color: (1, 1, 1), components: [half_cell, shape(collision: boxes([(0, 0, 0, 16, 8, 16)]))])",
            ),
            ("stone.ron", "(color: (1, 1, 1))"),
        ],
    )
    .unwrap();
    let id = |key: &str| registry.id_of(key).unwrap();
    let slab = id("mossholm:slab[half_cell=bottom]");
    let cell = BlockPos::new(5, 2, 2);
    let wall = Face::PosX.neighbor(cell);
    // From the stone east of the cell, sneaking on its west face: an `east` half is placed.
    let place_east = |there: &str, players: &[Aabb]| {
        let mut world = VoxelWorld::default();
        world.insert_chunk(ChunkPos::new(0, 0, 0), ChunkStorage::default());
        world.set_block(wall, id("mossholm:stone"));
        if !there.is_empty() {
            world.set_block(cell, id(there));
        }
        resolve_place(
            &world,
            &registry,
            wall,
            Face::NegX,
            slab,
            &PlaceAim {
                hit: [0, 128, 128],
                yaw: 0,
                pitch: 0,
                sneak: true,
            },
            players,
        )
        .map(|resolution| registry.name(resolution.state).unwrap().to_owned())
    };
    assert_eq!(
        place_east("", &[]),
        Ok("mossholm:slab[half_cell=east]".to_owned())
    );
    for there in [
        "mossholm:slab[half_cell=north]",
        "mossholm:slab[half_cell=bottom]",
        "mossholm:slab[half_cell=east]",
    ] {
        assert_eq!(place_east(there, &[]), Err(EditError::Occupied), "{there}");
    }
    // A body in the east half of the cell blocks an east half; one in the west half does not.
    let unit = SUB_BLOCK_UNITS / 16;
    let body = |x0: i32, x1: i32| Aabb {
        min: SubBlockPos::new(
            cell.x * SUB_BLOCK_UNITS + x0 * unit,
            cell.y * SUB_BLOCK_UNITS + 2 * unit,
            cell.z * SUB_BLOCK_UNITS + 2 * unit,
        ),
        max: SubBlockPos::new(
            cell.x * SUB_BLOCK_UNITS + x1 * unit,
            cell.y * SUB_BLOCK_UNITS + 14 * unit,
            cell.z * SUB_BLOCK_UNITS + 14 * unit,
        ),
    };
    assert_eq!(
        place_east("", &[body(10, 14)]),
        Err(EditError::ObstructedByPlayer)
    );
    assert_eq!(
        place_east("", &[body(2, 6)]),
        Ok("mossholm:slab[half_cell=east]".to_owned())
    );
    // A west half's +X face is at the cell's middle: a hit on the cube's old plane (x = 255)
    // is off it.
    let mut world = VoxelWorld::default();
    world.insert_chunk(ChunkPos::new(0, 0, 0), ChunkStorage::default());
    world.set_block(cell, id("mossholm:slab[half_cell=west]"));
    let aimed = |x: u8| {
        resolve_place(
            &world,
            &registry,
            cell,
            Face::PosX,
            id("mossholm:stone"),
            &PlaceAim {
                hit: [x, 128, 128],
                yaw: 0,
                pitch: 0,
                sneak: false,
            },
            &[],
        )
    };
    assert_eq!(aimed(255), Err(EditError::TargetChanged));
    assert!(aimed(128).is_ok());
}
