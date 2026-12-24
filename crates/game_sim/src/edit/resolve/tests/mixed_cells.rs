//! A cell two half blocks share: placed one after the other, broken a part at a time, and the part
//! a hit names.

use super::*;

/// Step M3: two slabs of different materials share a cell. From the side (a slab placed into
/// a neighbour cell holding the other's half: here the ceiling's bottom face places an upper
/// half into the stone slab's cell) and on a vertical slab's open face; a mixed cell is then
/// full: a click on its top places above, one into it is refused.
#[test]
fn slabs_of_two_materials_share_a_cell() {
    let mut scene = Scene::new();
    let stone_bottom = scene.id("mossholm:stone_slab[half_cell=bottom]");
    let oak_top = scene.id("mossholm:oak_slab[half_cell=top]");
    scene.set(SLAB_AT, "mossholm:stone_slab[half_cell=bottom]");
    let ceiling = BlockPos::new(1, 2, 1);
    scene.set(ceiling, "mossholm:stone");
    let mixed = game_voxel::Cell {
        first: stone_bottom,
        second: oak_top,
    };
    assert_eq!(
        scene.place(ceiling, Face::NegY, "mossholm:oak_slab", [128, 0, 128], &[]),
        Ok(Resolution {
            pos: SLAB_AT,
            state: oak_top,
            cell: mixed,
            others: Vec::new(),
        })
    );
    scene.set(ceiling, "mossholm:air");
    scene.world.set_cell(SLAB_AT, mixed);
    // Full now: its top is the cell's (a click at half height hits nothing), and a slab
    // placed into it from beside is refused.
    assert_eq!(
        scene.place(SLAB_AT, Face::PosY, "mossholm:oak_slab", ON_HALF_TOP, &[]),
        Err(EditError::TargetChanged)
    );
    assert_eq!(
        scene
            .place(SLAB_AT, Face::PosY, "mossholm:stone", [128, 255, 128], &[])
            .map(|resolution| resolution.pos),
        Ok(Face::PosY.neighbor(SLAB_AT))
    );
    let beside = BlockPos::new(2, 1, 1);
    scene.set(beside, "mossholm:stone");
    assert_eq!(
        scene.place(beside, Face::NegX, "mossholm:oak_slab", [0, 64, 128], &[]),
        Err(EditError::Occupied)
    );
    // A vertical stone half, clicked on its open face with oak: the oak takes the other side.
    let cell = BlockPos::new(3, 1, 3);
    scene.set(cell, "mossholm:stone_slab[half_cell=north]");
    let oak_south = scene.id("mossholm:oak_slab[half_cell=south]");
    assert_eq!(
        scene.place(cell, Face::PosZ, "mossholm:oak_slab", [128, 128, 128], &[]),
        Ok(Resolution {
            pos: cell,
            state: oak_south,
            cell: game_voxel::Cell {
                first: scene.id("mossholm:stone_slab[half_cell=north]"),
                second: oak_south,
            },
            others: Vec::new(),
        })
    );
}

/// Step M3: the part a hit lands on, and what breaking it leaves. On a mixed cell (stone
/// below, oak above) a side hit picks the half by height, the top hit the upper half; the
/// band just above the plane between them (128, the client rounding down) goes to the upper
/// (review of V4-4a); a hit on no part is refused; a single cell breaks whole.
#[test]
fn a_hit_names_the_part_it_breaks() {
    let scene = Scene::new();
    let (stone, oak) = (
        scene.id("mossholm:stone_slab[half_cell=bottom]"),
        scene.id("mossholm:oak_slab[half_cell=top]"),
    );
    let cell = game_voxel::Cell {
        first: stone,
        second: oak,
    };
    let r = &scene.registry;
    assert_eq!(part_at(r, cell, Face::PosX, [255, 64, 128]), Some(stone));
    assert_eq!(part_at(r, cell, Face::PosX, [255, 200, 128]), Some(oak));
    // 128 is the band just above the seam (the client rounds down): the upper half.
    assert_eq!(part_at(r, cell, Face::PosX, [255, 128, 128]), Some(oak));
    assert_eq!(part_at(r, cell, Face::PosX, [255, 127, 128]), Some(stone));
    assert_eq!(part_at(r, cell, Face::PosY, [128, 255, 128]), Some(oak));
    assert_eq!(part_at(r, cell, Face::NegY, [128, 0, 128]), Some(stone));
    assert_eq!(
        part_at(r, cell, Face::PosX, [128, 64, 128]),
        None,
        "inside, on no face"
    );
    assert_eq!(
        without_part(r, cell, Face::PosY, [128, 255, 128]),
        Ok((oak, game_voxel::Cell::single(stone)))
    );
    assert_eq!(
        without_part(r, cell, Face::NegY, [128, 0, 128]),
        Ok((stone, game_voxel::Cell::single(oak)))
    );
    assert_eq!(
        without_part(
            r,
            game_voxel::Cell::single(stone),
            Face::PosY,
            [128, 128, 128]
        ),
        Ok((stone, game_voxel::Cell::single(BlockId::AIR)))
    );
    assert_eq!(
        without_part(r, cell, Face::PosX, [128, 64, 128]),
        Err(EditError::TargetChanged)
    );
}

/// Step M6d: `try_edit` writes the mixed cell a placement makes (in M3 to M5 it refused it
/// until the wire, the disk and the client carried them), and the cell holds both parts.
#[test]
fn try_edit_places_a_mixed_cell() {
    let mut scene = Scene::new();
    scene.set(SLAB_AT, "mossholm:stone_slab[half_cell=bottom]");
    let before = scene.world.clone();
    let mut cooldown = crate::EditCooldown::default();
    let oak = scene.id("mossholm:oak_slab");
    assert_eq!(
        crate::try_edit(
            &mut scene.world,
            &scene.registry,
            crate::Edit::Place {
                against: SLAB_AT,
                face: Face::PosY,
                block: oak,
                aim: PlaceAim {
                    hit: ON_HALF_TOP,
                    yaw: 0,
                    pitch: 0,
                    sneak: false,
                },
            },
            &[],
            &mut cooldown,
            crate::Tick(100),
        )
        .map(|applied| applied.new),
        Ok(game_voxel::Cell {
            first: scene.id("mossholm:stone_slab[half_cell=bottom]"),
            second: scene.id("mossholm:oak_slab[half_cell=top]"),
        })
    );
    assert_ne!(scene.world, before);
    assert_eq!(
        scene.world.second(SLAB_AT),
        Some(scene.id("mossholm:oak_slab[half_cell=top]"))
    );
}

/// Step M4: `try_edit` breaks a mixed cell a part at a time (`Edit::BreakPart`, the part the
/// hit lands on), refuses a plain `Break` of it and a hit on no part, and changes nothing
/// when it refuses.
#[test]
fn try_edit_breaks_a_mixed_cell_a_part_at_a_time() {
    let mut scene = Scene::new();
    let (stone, oak) = (
        scene.id("mossholm:stone_slab[half_cell=bottom]"),
        scene.id("mossholm:oak_slab[half_cell=top]"),
    );
    let mixed = game_voxel::Cell {
        first: stone,
        second: oak,
    };
    scene.world.set_cell(SLAB_AT, mixed);
    let mut cooldown = crate::EditCooldown::default();
    let before = scene.world.clone();
    let mut edit = |world: &mut VoxelWorld, edit| {
        crate::try_edit(
            world,
            &scene.registry,
            edit,
            &[],
            &mut cooldown,
            crate::Tick(100),
        )
    };
    let part = |face, hit| crate::Edit::BreakPart {
        block: SLAB_AT,
        face,
        hit,
    };
    let mut world = before.clone();
    assert_eq!(
        edit(&mut world, crate::Edit::Break { block: SLAB_AT }),
        Err(EditError::TargetChanged)
    );
    assert_eq!(
        edit(&mut world, part(Face::PosX, [128, 64, 128])),
        Err(EditError::TargetChanged),
        "inside the cell, on no face"
    );
    assert_eq!(world, before);
    let applied = edit(&mut world, part(Face::NegY, [128, 0, 128])).unwrap();
    assert_eq!(
        (applied.old, applied.new),
        (mixed, game_voxel::Cell::single(oak))
    );
    assert_eq!(world.cell(SLAB_AT), Some(game_voxel::Cell::single(oak)));
    assert_eq!(world.second(SLAB_AT), None);
}

/// Step M4 (review): a `BreakPart` of a single block breaks it whole when its hit lies on its
/// selection (a slab's top at half height), refuses a hit on its empty half, and arms the
/// cooldown only when it breaks.
#[test]
fn break_part_of_a_single_block_reads_its_selection() {
    let mut scene = Scene::new();
    scene.set(SLAB_AT, "mossholm:stone_slab[half_cell=bottom]");
    let mut cooldown = crate::EditCooldown::default();
    let part = |hit| crate::Edit::BreakPart {
        block: SLAB_AT,
        face: Face::PosY,
        hit,
    };
    assert_eq!(
        crate::try_edit(
            &mut scene.world,
            &scene.registry,
            part([128, 255, 128]),
            &[],
            &mut cooldown,
            crate::Tick(100)
        ),
        Err(EditError::TargetChanged)
    );
    assert_eq!(cooldown, crate::EditCooldown::default());
    let applied = crate::try_edit(
        &mut scene.world,
        &scene.registry,
        part(ON_HALF_TOP),
        &[],
        &mut cooldown,
        crate::Tick(100),
    )
    .unwrap();
    assert_eq!(applied.new, game_voxel::Cell::single(BlockId::AIR));
    assert_eq!(cooldown.last_edit, Some(crate::Tick(100)));
}

/// Audit V4-4a: near the seam of a mixed cell, the part the hit point is in wins; the
/// tolerance only helps when the point is in neither (just past an edge). The client rounds
/// its hit down, so 128 is the band just above a half-height seam: the high side's part (127
/// the low side's), on both machines. Every seam axis (a horizontal pair, a
/// north-south and an east-west vertical pair), every face the seam crosses, both materials
/// on each side.
#[test]
fn a_hit_near_the_seam_names_the_part_it_is_in() {
    let scene = Scene::new();
    let r = &scene.registry;
    let pairs = [
        (1, "bottom", "top"),
        (2, "north", "south"),
        (0, "west", "east"),
    ];
    for (seam, low_side, high_side) in pairs {
        for (low_material, high_material) in
            [("stone_slab", "oak_slab"), ("oak_slab", "stone_slab")]
        {
            let low = scene.id(&format!("mossholm:{low_material}[half_cell={low_side}]"));
            let high = scene.id(&format!("mossholm:{high_material}[half_cell={high_side}]"));
            let cell = r.normalize_cell(low, high).unwrap();
            assert_eq!(cell.first, low, "{low_side} first");
            for face in Face::ALL {
                let (axis, positive) = face_axis(face);
                if axis == seam {
                    continue;
                }
                for (value, expected) in [
                    (123, low),
                    (127, low),
                    (128, high),
                    (129, high),
                    (132, high),
                    (133, high),
                ] {
                    let mut hit = [64_u8; 3];
                    hit[axis] = if positive { 255 } else { 0 };
                    hit[seam] = value;
                    assert_eq!(
                        part_at(r, cell, face, hit),
                        Some(expected),
                        "{low_material} {low_side} / {high_material} {high_side}, {face:?} at {value}"
                    );
                }
            }
        }
    }
}
