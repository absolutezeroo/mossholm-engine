//! Shapes the neighbours choose: corners, connected blocks and stacks, which never close on a
//! player.

use super::*;

/// The aim's hit is checked against the corner the aimed stairs form. Facing
/// north with one facing east behind it, the upper step is only the back left quarter: a hit
/// on the upper step's top at the back right is off the shape (`TargetChanged`), one at the
/// back left is on it; straight, both are.
#[test]
fn the_hit_is_checked_against_the_corner_the_stairs_form() {
    let registry = game_content::blocks::load_engine_pack(
        ENGINE_DIR,
        ENGINE_MANIFEST,
        &[
            ("air.ron", "(solid: false, opaque: false, color: (0, 0, 0))"),
            (
                "stairs.ron",
                "(color: (1, 1, 1), components: [orientable(family: horizontal), half, corners, \
                 shape(collision: boxes([(0, 0, 0, 16, 8, 16), (0, 8, 8, 16, 16, 16)]))])",
            ),
            ("stone.ron", "(color: (1, 1, 1))"),
        ],
    )
    .unwrap();
    let id = |key: &str| registry.id_of(key).unwrap();
    let stone = id("mossholm:stone");
    let mut world = VoxelWorld::default();
    world.insert_chunk(ChunkPos::new(0, 0, 0), ChunkStorage::default());
    let at = BlockPos::new(1, 1, 1);
    world.set_block(at, id("mossholm:stairs[facing=north,half=bottom]"));
    let place = |world: &VoxelWorld, x: u8| {
        resolve_place(
            world,
            &registry,
            at,
            Face::PosY,
            stone,
            &PlaceAim {
                hit: [x, 255, 220],
                yaw: 0,
                pitch: 0,
                sneak: false,
            },
            &[],
        )
        .map(|resolution| resolution.pos)
    };
    assert_eq!(place(&world, 200), Ok(Face::PosY.neighbor(at)));
    assert_eq!(place(&world, 60), Ok(Face::PosY.neighbor(at)));
    world.set_block(
        Face::PosZ.neighbor(at),
        id("mossholm:stairs[facing=east,half=bottom]"),
    );
    assert_eq!(place(&world, 200), Err(EditError::TargetChanged));
    assert_eq!(place(&world, 60), Ok(Face::PosY.neighbor(at)));
    assert_eq!(
        selection_in(&world, &registry, world.block(at).unwrap(), at),
        registry.selection_at(
            world.block(at).unwrap(),
            Some(game_voxel::shape::ShapeVariant::Corner(
                game_voxel::shape::Corner::OuterLeft
            ))
        )
    );
}

/// An edit changing the corner a neighbour forms is refused when
/// that neighbour would then hold a player. Stairs facing north with one facing east behind
/// are an outer corner (upper step only on the back left); breaking the one behind makes them
/// straight, whose upper step covers the back right, where a player stands: refused. A stair
/// placed in front, facing east, makes them an inner corner, which adds the front left.
#[test]
fn an_edit_never_turns_a_neighbours_corner_around_a_player() {
    let registry = game_content::blocks::load_engine_pack(
        ENGINE_DIR,
        ENGINE_MANIFEST,
        &[
            ("air.ron", "(solid: false, opaque: false, color: (0, 0, 0))"),
            (
                "stairs.ron",
                "(color: (1, 1, 1), components: [orientable(family: horizontal), half, corners, \
                 shape(collision: boxes([(0, 0, 0, 16, 8, 16), (0, 8, 8, 16, 16, 16)]))])",
            ),
            ("stone.ron", "(color: (1, 1, 1))"),
        ],
    )
    .unwrap();
    let id = |key: &str| registry.id_of(key).unwrap();
    let (north, east) = (
        id("mossholm:stairs[facing=north,half=bottom]"),
        id("mossholm:stairs[facing=east,half=bottom]"),
    );
    let at = BlockPos::new(1, 1, 1);
    let mut world = VoxelWorld::default();
    world.insert_chunk(ChunkPos::new(0, 0, 0), ChunkStorage::default());
    world.set_block(at, north);
    world.set_block(Face::PosZ.neighbor(at), east);
    // A small body in a quarter of the upper half: (x, z) in sixteenths of the cell.
    let body = |x: i32, z: i32| {
        let unit = SUB_BLOCK_UNITS / 16;
        let corner = |dx: i32, dz: i32| {
            SubBlockPos::new(
                at.x * SUB_BLOCK_UNITS + dx * unit,
                at.y * SUB_BLOCK_UNITS + 10 * unit,
                at.z * SUB_BLOCK_UNITS + dz * unit,
            )
        };
        Aabb {
            min: corner(x, z),
            max: SubBlockPos::new(
                corner(x + 4, z + 4).x,
                at.y * SUB_BLOCK_UNITS + 14 * unit,
                corner(x + 4, z + 4).z,
            ),
        }
    };
    let back_right = body(10, 10);
    let front_left = body(2, 2);
    // Breaking the stair behind: straight again around the body at the back right.
    let behind = Face::PosZ.neighbor(at);
    assert!(neighbours_obstruct(
        &world,
        &registry,
        behind,
        game_voxel::Cell::single(BlockId::AIR),
        &[back_right]
    ));
    assert!(!neighbours_obstruct(
        &world,
        &registry,
        behind,
        game_voxel::Cell::single(BlockId::AIR),
        &[front_left]
    ));
    let mut cooldown = crate::EditCooldown::default();
    assert_eq!(
        crate::try_edit(
            &mut world.clone(),
            &registry,
            crate::Edit::Break { block: behind },
            &[back_right],
            &mut cooldown,
            crate::Tick(100),
        ),
        Err(EditError::ObstructedByPlayer)
    );
    assert!(
        crate::try_edit(
            &mut world.clone(),
            &registry,
            crate::Edit::Break { block: behind },
            &[],
            &mut cooldown,
            crate::Tick(100),
        )
        .is_ok()
    );
    // Without the stair behind: one placed in front facing east makes an inner corner on the
    // front left.
    world.set_block(behind, BlockId::AIR);
    let in_front = Face::NegZ.neighbor(at);
    assert!(neighbours_obstruct(
        &world,
        &registry,
        in_front,
        game_voxel::Cell::single(east),
        &[front_left]
    ));
    // The front right stays open (the back right is the straight shape's own upper step).
    assert!(!neighbours_obstruct(
        &world,
        &registry,
        in_front,
        game_voxel::Cell::single(east),
        &[body(10, 2)]
    ));
    assert!(!neighbours_obstruct(
        &world,
        &registry,
        in_front,
        game_voxel::Cell::single(id("mossholm:stone")),
        &[front_left]
    ));
}

/// Review of B3-6b: a placement is refused when its own corner, or a neighbour's new one,
/// would hold a player; checked through `resolve_place`.
#[test]
fn a_placement_is_refused_when_a_corner_it_makes_holds_a_player() {
    let registry = game_content::blocks::load_engine_pack(
        ENGINE_DIR,
        ENGINE_MANIFEST,
        &[
            ("air.ron", "(solid: false, opaque: false, color: (0, 0, 0))"),
            (
                "stairs.ron",
                "(color: (1, 1, 1), components: [orientable(family: horizontal), half, corners, \
                 shape(collision: boxes([(0, 0, 0, 16, 8, 16), (0, 8, 8, 16, 16, 16)]))])",
            ),
            ("stone.ron", "(color: (1, 1, 1))"),
        ],
    )
    .unwrap();
    let id = |key: &str| registry.id_of(key).unwrap();
    let stairs = registry
        .default_state(registry.type_of("mossholm:stairs").unwrap())
        .unwrap();
    let (north, east) = (
        id("mossholm:stairs[facing=north,half=bottom]"),
        id("mossholm:stairs[facing=east,half=bottom]"),
    );
    let mut world = VoxelWorld::default();
    world.insert_chunk(ChunkPos::new(0, 0, 0), ChunkStorage::default());
    for x in 0..4 {
        for z in 0..4 {
            world.set_block(BlockPos::new(x, 0, z), id("mossholm:stone"));
        }
    }
    // A small body in the upper half of `cell`, over sixteenths `x..x + 4`, `z..z + 4`.
    let body = |cell: BlockPos, x: i32, z: i32| {
        let unit = SUB_BLOCK_UNITS / 16;
        let at = |dx: i32, dy: i32, dz: i32| {
            SubBlockPos::new(
                cell.x * SUB_BLOCK_UNITS + dx * unit,
                cell.y * SUB_BLOCK_UNITS + dy * unit,
                cell.z * SUB_BLOCK_UNITS + dz * unit,
            )
        };
        Aabb {
            min: at(x, 10, z),
            max: at(x + 4, 14, z + 4),
        }
    };
    // Placed on the stone below `cell`, looking along `yaw`.
    let place = |world: &VoxelWorld, cell: BlockPos, yaw: u16, players: &[Aabb]| {
        resolve_place(
            world,
            &registry,
            Face::NegY.neighbor(cell),
            Face::PosY,
            stairs,
            &PlaceAim {
                hit: [128, 255, 128],
                yaw,
                pitch: 0,
                sneak: false,
            },
            players,
        )
        .map(|resolution| registry.name(resolution.state).unwrap().to_owned())
    };
    // (a) A stair facing north at `a`; one placed in front of it facing east (looking west)
    // makes it an inner corner over its front left, where a body is.
    let a = BlockPos::new(1, 1, 2);
    let mut with_a = world.clone();
    with_a.set_block(a, north);
    let in_front = Face::NegZ.neighbor(a);
    assert_eq!(
        place(&with_a, in_front, 16_384, &[]),
        Ok("mossholm:stairs[facing=east,half=bottom]".to_owned())
    );
    assert_eq!(
        place(&with_a, in_front, 16_384, &[body(a, 2, 2)]),
        Err(EditError::ObstructedByPlayer)
    );
    // (b) A stair facing east at `b`; one placed behind it facing north (looking south) is
    // itself an inner corner over its front left (straight, that quarter is the lower step).
    let b = BlockPos::new(1, 1, 1);
    let mut with_b = world.clone();
    with_b.set_block(b, east);
    let behind_b = Face::PosZ.neighbor(b);
    assert_eq!(
        place(&with_b, behind_b, 32_768, &[]),
        Ok("mossholm:stairs[facing=north,half=bottom]".to_owned())
    );
    assert_eq!(
        place(&with_b, behind_b, 32_768, &[body(behind_b, 2, 2)]),
        Err(EditError::ObstructedByPlayer)
    );
    let _ = north;
}

/// Fences (ADR 0034 amendment of 2026-12-19): two fences of one group on either side of a
/// chunk border (x, then z; never across y) collide and are aimed at with the arm between them; the neighbour chunk not
/// loaded, the arm toward it is not there (an unknown cell never connects); and a fence
/// placed next to another, whose arm would grow around a player, is refused.
#[test]
fn fences_join_across_chunk_borders_and_never_grow_an_arm_around_a_player() {
    let registry = game_content::blocks::load_engine_pack(
        ENGINE_DIR,
        ENGINE_MANIFEST,
        &[
            ("air.ron", "(solid: false, opaque: false, color: (0, 0, 0))"),
            (
                "fence.ron",
                "(color: (1, 1, 1), opaque: false, components: [connects(group: \
                 \"mossholm:wood\"), connected(post: [(6, 0, 6, 10, 16, 10)], arm: [(7, 6, 0, \
                 9, 9, 6), (7, 12, 0, 9, 15, 6)])])",
            ),
            ("stone.ron", "(color: (1, 1, 1))"),
        ],
    )
    .unwrap();
    let fence = registry.id_of("mossholm:fence").unwrap();
    let (west, east) = (BlockPos::new(31, 1, 5), BlockPos::new(32, 1, 5));
    assert_ne!(west.chunk(), east.chunk());
    let mut world = VoxelWorld::default();
    world.insert_chunk(west.chunk(), ChunkStorage::default());
    world.insert_chunk(east.chunk(), ChunkStorage::default());
    world.set_block(west, fence);
    world.set_block(east, fence);
    let east_arm = game_voxel::shape::Box16 {
        min: [10, 6, 7],
        max: [16, 9, 9],
    };
    let west_arm = game_voxel::shape::Box16 {
        min: [0, 6, 7],
        max: [6, 9, 9],
    };
    let rails = |shape: &game_voxel::shape::Shape, arm: game_voxel::shape::Box16| {
        shape.boxes().iter().any(|one| {
            one.min[1] == arm.min[1]
                && one.min[0] <= arm.min[0]
                && one.max[0] >= arm.max[0]
                && one.min[2] <= arm.min[2]
                && one.max[2] >= arm.max[2]
        })
    };
    assert!(rails(
        &crate::collision_in(&world, &registry, fence, west),
        east_arm
    ));
    assert!(rails(
        &selection_in(&world, &registry, fence, east),
        west_arm
    ));
    // The east chunk not loaded: no arm toward it.
    let mut half = world.clone();
    half.remove_chunk(east.chunk());
    assert!(!rails(
        &crate::collision_in(&half, &registry, fence, west),
        east_arm
    ));
    // Across a border of the other horizontal axis: north and south of z 32. Above and below
    // a border of y 32, two fences never join (only the four sides connect).
    let (north, south) = (BlockPos::new(5, 1, 31), BlockPos::new(5, 1, 32));
    let (low, high) = (BlockPos::new(5, 31, 5), BlockPos::new(5, 32, 5));
    for pos in [north, south, low, high] {
        // Loaded once: loading a chunk again would empty it (and `west` with it).
        if world.block(pos).is_none() {
            world.insert_chunk(pos.chunk(), ChunkStorage::default());
        }
        world.set_block(pos, fence);
    }
    let south_arm = game_voxel::shape::Box16 {
        min: [7, 6, 10],
        max: [9, 9, 16],
    };
    assert!(rails(
        &crate::collision_in(&world, &registry, fence, north),
        south_arm
    ));
    let post = [game_voxel::shape::Box16 {
        min: [6, 0, 6],
        max: [10, 16, 10],
    }];
    assert_eq!(
        crate::collision_in(&world, &registry, fence, low).boxes(),
        post
    );
    assert_eq!(
        crate::collision_in(&world, &registry, fence, high).boxes(),
        post
    );
    for pos in [north, south, low, high] {
        world.set_block(pos, BlockId::AIR);
    }
    // A small body in the cell east of `west`, where its east arm grows once a fence goes
    // there: placing that fence is refused; with the body elsewhere, it is not.
    world.set_block(east, BlockId::AIR);
    let unit = SUB_BLOCK_UNITS / 16;
    let body = |x: i32| Aabb {
        min: SubBlockPos::new(
            west.x * SUB_BLOCK_UNITS + x * unit,
            west.y * SUB_BLOCK_UNITS + 6 * unit,
            west.z * SUB_BLOCK_UNITS + 7 * unit,
        ),
        max: SubBlockPos::new(
            west.x * SUB_BLOCK_UNITS + (x + 2) * unit,
            west.y * SUB_BLOCK_UNITS + 9 * unit,
            west.z * SUB_BLOCK_UNITS + 9 * unit,
        ),
    };
    assert!(neighbours_obstruct(
        &world,
        &registry,
        east,
        game_voxel::Cell::single(fence),
        &[body(12)]
    ));
    assert!(!neighbours_obstruct(
        &world,
        &registry,
        east,
        game_voxel::Cell::single(fence),
        &[body(2)]
    ));
    // Witness T4's last part: placing a fence beside another writes exactly its own cell; the
    // neighbour's arm is read, never written (its stored block is unchanged).
    let mut expected = world.clone();
    expected.set_block(east, fence);
    let applied = crate::try_edit(
        &mut world,
        &registry,
        crate::Edit::Place {
            against: west,
            face: Face::PosX,
            block: fence,
            aim: PlaceAim {
                hit: [160, 128, 128],
                yaw: 0,
                pitch: 0,
                sneak: false,
            },
        },
        &[],
        &mut crate::EditCooldown::default(),
        crate::Tick(100),
    )
    .unwrap();
    assert_eq!(
        (applied.pos, applied.new),
        (east, game_voxel::Cell::single(fence))
    );
    assert_eq!(world, expected);
    assert!(rails(
        &crate::collision_in(&world, &registry, fence, west),
        east_arm
    ));
}

/// Review of C1-C4: a slab completing a mixed cell beside a fence that joins full faces makes
/// that side full (the halves together), so the fence grows an arm there; a player inside
/// that arm refuses the placement, as for any arm. Read on the cell written, never on the
/// placed half alone (which offers half a face and grows nothing).
#[test]
fn a_mixed_cell_written_beside_a_fence_checks_the_arm_it_grows() {
    let mut scene = Scene::new();
    let registry = game_content::blocks::load_engine_pack(
        ENGINE_DIR,
        ENGINE_MANIFEST,
        &[
            ("air.ron", "(solid: false, opaque: false, color: (0, 0, 0))"),
            (
                "fence.ron",
                "(color: (1, 1, 1), opaque: false, components: [connects(group: \
                 \"mossholm:wood\"), connected(post: [(6, 0, 6, 10, 16, 10)], arm: [(7, 6, 0, \
                 9, 9, 6), (7, 12, 0, 9, 15, 6)])])",
            ),
            (
                "oak_slab.ron",
                &format!("(color: (1, 1, 1), components: [half_cell, {SLAB_SHAPE}])"),
            ),
            ("stone.ron", "(color: (1, 1, 1))"),
            (
                "stone_slab.ron",
                &format!("(color: (1, 1, 1), components: [half_cell, {SLAB_SHAPE}])"),
            ),
        ],
    )
    .unwrap();
    scene.registry = registry;
    let west = Face::NegX.neighbor(SLAB_AT);
    scene.set(west, "mossholm:fence");
    scene.set(SLAB_AT, "mossholm:stone_slab[half_cell=bottom]");
    // A small body in the fence's east rail, inside the fence's cell.
    let unit = SUB_BLOCK_UNITS / 16;
    let at = |x: i32, y: i32, z: i32| {
        SubBlockPos::new(
            west.x * SUB_BLOCK_UNITS + x * unit,
            west.y * SUB_BLOCK_UNITS + y * unit,
            west.z * SUB_BLOCK_UNITS + z * unit,
        )
    };
    let body = Aabb {
        min: at(12, 7, 7),
        max: at(14, 8, 9),
    };
    assert_eq!(
        scene.place(
            SLAB_AT,
            Face::PosY,
            "mossholm:oak_slab",
            ON_HALF_TOP,
            &[body]
        ),
        Err(EditError::ObstructedByPlayer)
    );
    assert!(
        scene
            .place(SLAB_AT, Face::PosY, "mossholm:oak_slab", ON_HALF_TOP, &[])
            .is_ok()
    );
}

/// Speleothems take their part from the cells above and below: a segment
/// placed on a lone stalagmite's tip turns it into a wide base, so the edit is refused when
/// that base would hold a player standing against the thin tip (review of C6 to C8).
#[test]
fn a_speleothem_never_widens_around_a_player() {
    let registry = game_content::blocks::load_engine_pack(
        ENGINE_DIR,
        ENGINE_MANIFEST,
        &[
            ("air.ron", "(solid: false, opaque: false, color: (0, 0, 0))"),
            (
                "spike.ron",
                "(color: (1, 1, 1), opaque: false, components: [half, connects(group: \
                 \"mossholm:spikes\"), tapered(base: [(2, 0, 2, 14, 16, 14)], middle: [(4, \
                 0, 4, 12, 16, 12)], tip: [(6, 0, 6, 10, 16, 10)])])",
            ),
            ("stone.ron", "(color: (1, 1, 1))"),
        ],
    )
    .unwrap();
    let spike = registry.id_of("mossholm:spike[half=bottom]").unwrap();
    let stone = registry.id_of("mossholm:stone").unwrap();
    let mut world = VoxelWorld::default();
    world.insert_chunk(ChunkPos::new(0, 0, 0), ChunkStorage::default());
    let (tip, above) = (BlockPos::new(5, 1, 5), BlockPos::new(5, 2, 5));
    world.set_block(BlockPos::new(5, 0, 5), stone);
    world.set_block(tip, spike);
    // Against the tip's west side (x 5.375), inside where the base would reach (x 5.125).
    let beside = player([4.9, 1.0, 5.5]);
    assert!(!crate::block_collides(
        &world, &registry, spike, tip, beside
    ));
    let written = game_voxel::Cell::single(spike);
    assert!(neighbours_obstruct(
        &world,
        &registry,
        above,
        written,
        &[beside]
    ));
    // Away from it, the same edit is free.
    assert!(!neighbours_obstruct(
        &world,
        &registry,
        above,
        written,
        &[player([3.0, 1.0, 5.5])]
    ));
}
