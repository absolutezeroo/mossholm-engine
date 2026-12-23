//! The resolver (step B3-2b): the study's tests (`reports/Slab placement study.md`, "Tests that
//! decide between A and B") on one slab type, and the rules around them.

use game_content::test_support::{ENGINE_DIR, ENGINE_MANIFEST};
use game_voxel::{ChunkPos, ChunkStorage, SUB_BLOCK_UNITS, SubBlockPos};

use super::super::writes::neighbours_obstruct;
use super::*;
use crate::Edit;

const SLAB_SHAPE: &str = "shape(collision: boxes([(0, 0, 0, 16, 8, 16)]))";

struct Scene {
    registry: BlockRegistry,
    world: VoxelWorld,
}

impl Scene {
    /// Stone at y = 0 under x, z in 0..4; air above. Blocks: stone, a stone slab, an oak slab,
    /// a replaceable plant, a flower that needs a support, a post (not solid, not replaceable).
    fn new() -> Self {
        let slab = format!("(color: (1, 1, 1), components: [half_cell, {SLAB_SHAPE}])");
        let registry = game_content::load_engine_pack(
            ENGINE_DIR,
            ENGINE_MANIFEST,
            &[
                ("air.ron", "(solid: false, opaque: false, color: (0, 0, 0))"),
                (
                    "flower.ron",
                    "(solid: false, opaque: false, color: (9, 0, 0), \
                     components: [requires_support(side: below)])",
                ),
                ("oak_slab.ron", slab.as_str()),
                (
                    "plant.ron",
                    "(solid: false, opaque: false, color: (0, 9, 0), components: [replaceable])",
                ),
                (
                    "post.ron",
                    "(solid: false, opaque: false, color: (5, 5, 5))",
                ),
                ("stone.ron", "(color: (1, 1, 1))"),
                ("stone_slab.ron", slab.as_str()),
            ],
        )
        .unwrap();
        let mut world = VoxelWorld::default();
        world.insert_chunk(ChunkPos::new(0, 0, 0), ChunkStorage::default());
        let mut scene = Self { registry, world };
        for x in 0..4 {
            for z in 0..4 {
                scene.set(BlockPos::new(x, 0, z), "mossholm:stone");
            }
        }
        scene
    }

    fn id(&self, key: &str) -> BlockId {
        // A bare name is its default state.
        self.registry
            .resolve_name(key)
            .and_then(|full| self.registry.id_of(&full))
            .unwrap_or_else(|| panic!("no {key}"))
    }

    fn set(&mut self, pos: BlockPos, key: &str) {
        let id = self.id(key);
        self.world.set_block(pos, id);
    }

    /// Places `block` (by name, its default state) against `against` through `face`, the hit
    /// at `hit` (1/256 of the aimed cell).
    fn place(
        &self,
        against: BlockPos,
        face: Face,
        block: &str,
        hit: [u8; 3],
        players: &[Aabb],
    ) -> Result<Resolution, EditError> {
        let aim = PlaceAim {
            hit,
            yaw: 0,
            pitch: 0,
            sneak: false,
        };
        resolve_place(
            &self.world,
            &self.registry,
            against,
            face,
            self.id(block),
            &aim,
            players,
        )
    }

    fn placed(&self, pos: BlockPos, key: &str) -> Result<Resolution, EditError> {
        Ok(Resolution {
            pos,
            state: self.id(key),
            cell: game_voxel::Cell::single(self.id(key)),
            others: Vec::new(),
        })
    }
}

const SLAB_AT: BlockPos = BlockPos::new(1, 1, 1);
/// A bottom slab's top: y at half height, the centre of the face.
const ON_HALF_TOP: [u8; 3] = [128, 128, 128];
/// A top slab's bottom.
const ON_HALF_BOTTOM: [u8; 3] = [128, 128, 128];

/// A player's box (0.6 wide, 1.8 high) with its feet at `feet` blocks.
fn player(feet: [f32; 3]) -> Aabb {
    let units = |blocks: f32| (blocks * 4096.0) as i32;
    Aabb::from_feet(
        SubBlockPos::new(units(feet[0]), units(feet[1]), units(feet[2])),
        1229,
        7373,
    )
}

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

/// The hit's tolerance: four units of 1/256 on either side of the face, never more.
#[test]
fn the_hit_may_be_a_few_units_off_its_face() {
    let mut scene = Scene::new();
    scene.set(SLAB_AT, "mossholm:stone_slab[half_cell=bottom]");
    for y in [124, 132] {
        assert!(
            scene
                .place(
                    SLAB_AT,
                    Face::PosY,
                    "mossholm:stone_slab",
                    [128, y, 128],
                    &[]
                )
                .is_ok(),
            "{y}"
        );
    }
    for y in [123, 133] {
        assert_eq!(
            scene.place(
                SLAB_AT,
                Face::PosY,
                "mossholm:stone_slab",
                [128, y, 128],
                &[]
            ),
            Err(EditError::TargetChanged),
            "{y}"
        );
    }
}

/// Study test 3: a player standing on a bottom slab blocks its top half; one beside it does
/// not; a block without collision may go where a player stands.
#[test]
fn players_are_tested_against_the_collision_of_the_state_written() {
    let mut scene = Scene::new();
    scene.set(SLAB_AT, "mossholm:stone_slab[half_cell=bottom]");
    let on_the_slab = player([1.5, 1.5, 1.5]);
    assert_eq!(
        scene.place(
            SLAB_AT,
            Face::PosY,
            "mossholm:stone_slab",
            ON_HALF_TOP,
            &[on_the_slab]
        ),
        Err(EditError::ObstructedByPlayer)
    );
    let beside = player([3.5, 1.0, 1.5]);
    assert!(
        scene
            .place(
                SLAB_AT,
                Face::PosY,
                "mossholm:stone_slab",
                ON_HALF_TOP,
                &[beside]
            )
            .is_ok()
    );
    // A bottom slab placed under a player standing at y = 1.5 (above its top half) is free.
    let floor = BlockPos::new(2, 0, 1);
    let above_half = player([2.5, 1.5, 1.5]);
    assert_eq!(
        scene.place(
            floor,
            Face::PosY,
            "mossholm:stone_slab",
            [128, 255, 128],
            &[above_half]
        ),
        scene.placed(
            BlockPos::new(2, 1, 1),
            "mossholm:stone_slab[half_cell=bottom]"
        )
    );
    // A full block there is not; a plant (no collision) is.
    assert_eq!(
        scene.place(
            floor,
            Face::PosY,
            "mossholm:stone",
            [128, 255, 128],
            &[above_half]
        ),
        Err(EditError::ObstructedByPlayer)
    );
    let inside = player([2.5, 1.0, 1.5]);
    assert_eq!(
        scene.place(
            floor,
            Face::PosY,
            "mossholm:plant",
            [128, 255, 128],
            &[inside]
        ),
        scene.placed(BlockPos::new(2, 1, 1), "mossholm:plant")
    );
}

/// Study test 4 (the audit's D01, flipped on purpose): a plant clicked on its side is replaced
/// in its own cell, whatever lies behind it along the ray; a block that needs a support still
/// needs one there.
#[test]
fn a_plant_is_replaced_from_any_side() {
    let mut scene = Scene::new();
    scene.set(SLAB_AT, "mossholm:plant");
    for (face, hit) in [
        (Face::PosX, [255, 128, 128]),
        (Face::NegZ, [128, 128, 0]),
        (Face::PosY, [128, 255, 128]),
    ] {
        assert_eq!(
            scene.place(SLAB_AT, face, "mossholm:stone", hit, &[]),
            scene.placed(SLAB_AT, "mossholm:stone"),
            "{face:?}"
        );
    }
    // A floating plant: stone replaces it; a flower needs the ground under it.
    let floating = BlockPos::new(1, 3, 1);
    scene.set(floating, "mossholm:plant");
    assert_eq!(
        scene.place(floating, Face::PosX, "mossholm:stone", [255, 128, 128], &[]),
        scene.placed(floating, "mossholm:stone")
    );
    assert_eq!(
        scene.place(
            floating,
            Face::PosX,
            "mossholm:flower",
            [255, 128, 128],
            &[]
        ),
        Err(EditError::NoSupport)
    );
    assert_eq!(
        scene.place(SLAB_AT, Face::PosX, "mossholm:flower", [255, 128, 128], &[]),
        scene.placed(SLAB_AT, "mossholm:flower")
    );
}

/// Beside a block that is neither solid nor replaceable, nothing is placed: nothing to place
/// against (as before B3-2b).
#[test]
fn nothing_is_placed_against_a_block_that_is_not_solid() {
    let mut scene = Scene::new();
    scene.set(SLAB_AT, "mossholm:post");
    assert_eq!(
        scene.place(SLAB_AT, Face::PosX, "mossholm:stone", [255, 128, 128], &[]),
        Err(EditError::NoSupport)
    );
}

/// Step B3-5a: a block that needs a support stands only where the neighbour's face offers it:
/// a flower needs the whole face below (not a bottom slab's top, which offers nothing), a
/// torch needing only the centre stands on a fence post's top.
#[test]
fn a_needed_support_is_compared_with_the_offered_one() {
    let registry = game_content::load_engine_pack(
        ENGINE_DIR,
        ENGINE_MANIFEST,
        &[
            ("air.ron", "(solid: false, opaque: false, color: (0, 0, 0))"),
            (
                "daisy.ron",
                r#"(solid: false, opaque: false, color: (9, 9, 9), components: [requires_support(side: below, on: ["mossholm:dirt"])])"#,
            ),
            ("dirt.ron", "(color: (1, 1, 1))"),
            (
                "flower.ron",
                "(solid: false, opaque: false, color: (9, 0, 0), \
                 components: [requires_support(side: below)])",
            ),
            (
                "post.ron",
                "(color: (1, 1, 1), components: [shape(collision: boxes([(6, 0, 6, 10, 16, 10)]))])",
            ),
            (
                "sconce.ron",
                "(solid: false, opaque: false, color: (9, 9, 0), \
                 components: [orientable(family: horizontal), requires_support(side: behind)])",
            ),
            (
                "slab.ron",
                "(color: (1, 1, 1), components: [half_cell, shape(collision: boxes([(0, 0, 0, 16, 8, 16)]))])",
            ),
            (
                "small_sconce.ron",
                "(solid: false, opaque: false, color: (9, 9, 0), \
                 components: [orientable(family: horizontal), \
                 requires_support(side: behind, area: area([(7, 2, 9, 6)]))])",
            ),
            ("stone.ron", "(color: (1, 1, 1))"),
            (
                "torch.ron",
                "(solid: false, opaque: false, color: (9, 9, 0), \
                 components: [requires_support(side: below, area: area([(7, 7, 9, 9)]))])",
            ),
        ],
    )
    .unwrap();
    let id = |name: &str| {
        registry
            .resolve_name(name)
            .and_then(|key| registry.id_of(&key))
            .unwrap()
    };
    let mut world = VoxelWorld::default();
    world.insert_chunk(ChunkPos::new(0, 0, 0), ChunkStorage::default());
    let (slab_at, post_at, stone_at) = (
        BlockPos::new(1, 0, 1),
        BlockPos::new(3, 0, 1),
        BlockPos::new(5, 0, 1),
    );
    world.set_block(slab_at, id("mossholm:slab"));
    world.set_block(post_at, id("mossholm:post"));
    world.set_block(stone_at, id("mossholm:stone"));
    let dirt_at = BlockPos::new(7, 0, 1);
    world.set_block(dirt_at, id("mossholm:dirt"));
    let place = |against: BlockPos, block: &str, hit_y: u8| {
        resolve_place(
            &world,
            &registry,
            against,
            Face::PosY,
            id(block),
            &PlaceAim {
                hit: [128, hit_y, 128],
                yaw: 0,
                pitch: 0,
                sneak: false,
            },
            &[],
        )
        .map(|resolution| resolution.pos)
    };
    // The slab's top is at half height (hit 128): what lies on it would be in the cell above,
    // with nothing under it.
    assert_eq!(
        place(slab_at, "mossholm:flower", 128),
        Err(EditError::NoSupport)
    );
    assert_eq!(
        place(post_at, "mossholm:flower", 255),
        Err(EditError::NoSupport)
    );
    assert_eq!(
        place(post_at, "mossholm:torch", 255),
        Ok(Face::PosY.neighbor(post_at))
    );
    assert_eq!(
        place(stone_at, "mossholm:flower", 255),
        Ok(Face::PosY.neighbor(stone_at))
    );
    assert_eq!(
        place(stone_at, "mossholm:torch", 255),
        Ok(Face::PosY.neighbor(stone_at))
    );
    // Step B3-5b: a sconce goes on a wall's side, its back against it; on a bottom slab's side
    // (its lower half) only the small one, whose needed area lies in that half.
    let side = |against: BlockPos, block: &str, hit_y: u8| {
        resolve_place(
            &world,
            &registry,
            against,
            Face::PosX,
            id(block),
            &PlaceAim {
                hit: [255, hit_y, 128],
                yaw: 0,
                pitch: 0,
                sneak: false,
            },
            &[],
        )
        .map(|resolution| {
            (
                resolution.pos,
                registry.name(resolution.state).unwrap().to_owned(),
            )
        })
    };
    assert_eq!(
        side(stone_at, "mossholm:sconce", 128),
        Ok((
            Face::PosX.neighbor(stone_at),
            "mossholm:sconce[facing=east]".to_owned()
        ))
    );
    assert_eq!(
        side(slab_at, "mossholm:sconce", 64),
        Err(EditError::NoSupport)
    );
    assert_eq!(
        side(slab_at, "mossholm:small_sconce", 64),
        Ok((
            Face::PosX.neighbor(slab_at),
            "mossholm:small_sconce[facing=east]".to_owned()
        ))
    );
    // A daisy stands only on what its `on` names: dirt, not stone.
    assert_eq!(
        place(dirt_at, "mossholm:daisy", 255),
        Ok(Face::PosY.neighbor(dirt_at))
    );
    assert_eq!(
        place(stone_at, "mossholm:daisy", 255),
        Err(EditError::NoSupport)
    );
}

/// Step B3-6b: the aim's hit is checked against the corner the aimed stairs form. Facing
/// north with one facing east behind it, the upper step is only the back left quarter: a hit
/// on the upper step's top at the back right is off the shape (`TargetChanged`), one at the
/// back left is on it; straight, both are.
#[test]
fn the_hit_is_checked_against_the_corner_the_stairs_form() {
    let registry = game_content::load_engine_pack(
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
            Some(game_voxel::ShapeVariant::Corner(
                game_voxel::Corner::OuterLeft
            ))
        )
    );
}

/// Step B3-6b (review of B3-6a): an edit changing the corner a neighbour forms is refused when
/// that neighbour would then hold a player. Stairs facing north with one facing east behind
/// are an outer corner (upper step only on the back left); breaking the one behind makes them
/// straight, whose upper step covers the back right, where a player stands: refused. A stair
/// placed in front, facing east, makes them an inner corner, which adds the front left.
#[test]
fn an_edit_never_turns_a_neighbours_corner_around_a_player() {
    let registry = game_content::load_engine_pack(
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
    let registry = game_content::load_engine_pack(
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

/// Fences (ADR 0034 amendment of 2026-12-19): two fences of one group on either side of a
/// chunk border (x, then z; never across y) collide and are aimed at with the arm between them; the neighbour chunk not
/// loaded, the arm toward it is not there (an unknown cell never connects); and a fence
/// placed next to another, whose arm would grow around a player, is refused.
#[test]
fn fences_join_across_chunk_borders_and_never_grow_an_arm_around_a_player() {
    let registry = game_content::load_engine_pack(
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
    let east_arm = game_voxel::Box16 {
        min: [10, 6, 7],
        max: [16, 9, 9],
    };
    let west_arm = game_voxel::Box16 {
        min: [0, 6, 7],
        max: [6, 9, 9],
    };
    let rails = |shape: &game_voxel::Shape, arm: game_voxel::Box16| {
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
    let south_arm = game_voxel::Box16 {
        min: [7, 6, 10],
        max: [9, 9, 16],
    };
    assert!(rails(
        &crate::collision_in(&world, &registry, fence, north),
        south_arm
    ));
    let post = [game_voxel::Box16 {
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
    let registry = game_content::load_engine_pack(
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

/// A gate (ADR 0041): a thin panel across its cell when closed, no collision when open (the same
/// panel still aimed at), swung by an interact.
const GATE: &str = r#"(
    color: (1, 2, 3),
    properties: { "open": enum(["closed", "front", "back"]) },
    components: [
        orientable(family: horizontal),
        swing(property: "open"),
        shape(collision: boxes([(0, 0, 7, 16, 16, 9)])),
    ],
    permutations: [(
        when: { "open": ["front", "back"] },
        components: [shape(collision: empty, selection: boxes([(0, 0, 7, 16, 16, 9)]))],
    )],
)"#;

const GATE_AT: BlockPos = BlockPos::new(1, 1, 1);

/// Stone under x, z in 0..4, an east-facing closed gate at `GATE_AT`.
fn gate_scene() -> (BlockRegistry, VoxelWorld) {
    let registry = game_content::load_engine_pack(
        ENGINE_DIR,
        ENGINE_MANIFEST,
        &[
            ("air.ron", "(solid: false, opaque: false, color: (0, 0, 0))"),
            ("gate.ron", GATE),
            ("stone.ron", "(color: (1, 1, 1))"),
        ],
    )
    .unwrap();
    let mut world = VoxelWorld::default();
    world.insert_chunk(ChunkPos::new(0, 0, 0), ChunkStorage::default());
    let stone = registry.id_of("mossholm:stone").unwrap();
    for x in 0..4 {
        for z in 0..4 {
            world.set_block(BlockPos::new(x, 0, z), stone);
        }
    }
    let gate = registry
        .id_of("mossholm:gate[facing=east,open=closed]")
        .unwrap();
    world.set_block(GATE_AT, gate);
    (registry, world)
}

fn gate(registry: &BlockRegistry, open: &str) -> BlockId {
    registry
        .id_of(&format!("mossholm:gate[facing=east,open={open}]"))
        .unwrap()
}

/// An interact on the gate's east face (its panel's), expecting `expected`.
fn interact(expected: BlockId) -> Edit {
    Edit::Interact {
        block: GATE_AT,
        face: Face::PosX,
        hit: [144, 128, 128],
        expected,
    }
}

fn apply(
    world: &mut VoxelWorld,
    registry: &BlockRegistry,
    edit: Edit,
    players: &[Aabb],
    actor: Option<&Aabb>,
) -> Result<crate::Applied, EditError> {
    crate::try_edit_by(
        world,
        registry,
        edit,
        players,
        actor,
        &mut crate::EditCooldown::default(),
        crate::Tick(0),
    )
}

/// ADR 0041: a closed gate opens away from the player (one standing in front, east of an
/// east-facing gate, opens it toward the back; one behind, toward the front), and closes.
#[test]
fn a_gate_opens_away_from_the_player_and_closes() {
    let (registry, mut world) = gate_scene();
    let closed = gate(&registry, "closed");
    let in_front = player([2.5, 1.0, 1.5]);
    let applied = apply(
        &mut world,
        &registry,
        interact(closed),
        &[in_front],
        Some(&in_front),
    );
    assert_eq!(applied.unwrap().new.first, gate(&registry, "back"));
    let closed_again = apply(
        &mut world,
        &registry,
        interact(gate(&registry, "back")),
        &[in_front],
        Some(&in_front),
    );
    assert_eq!(closed_again.unwrap().new.first, closed);
    let behind = player([0.4, 1.0, 1.5]);
    let applied = apply(
        &mut world,
        &registry,
        interact(closed),
        &[behind],
        Some(&behind),
    );
    assert_eq!(applied.unwrap().new.first, gate(&registry, "front"));
}

/// Two interacts expecting one state (two players in one frame, or a duplicated request): the
/// first applies, the second is refused as stale, never undoing the first.
#[test]
fn a_second_interact_on_the_same_state_is_refused() {
    let (registry, mut world) = gate_scene();
    let closed = gate(&registry, "closed");
    let one = player([2.5, 1.0, 1.5]);
    let other = player([2.5, 1.0, 2.5]);
    apply(
        &mut world,
        &registry,
        interact(closed),
        &[one, other],
        Some(&one),
    )
    .unwrap();
    assert_eq!(
        apply(
            &mut world,
            &registry,
            interact(closed),
            &[one, other],
            Some(&other)
        ),
        Err(EditError::Stale)
    );
    assert_eq!(world.block(GATE_AT), Some(gate(&registry, "back")));
}

/// A gate never closes on anyone, the one closing it included; opening is never refused.
#[test]
fn a_gate_never_closes_on_a_player() {
    let (registry, mut world) = gate_scene();
    let open = gate(&registry, "front");
    world.set_block(GATE_AT, open);
    let inside = player([1.5, 1.0, 1.5]);
    let outside = player([3.5, 1.0, 3.5]);
    for actor in [inside, outside] {
        assert_eq!(
            apply(
                &mut world,
                &registry,
                interact(open),
                &[inside, outside],
                Some(&actor)
            ),
            Err(EditError::ObstructedByPlayer)
        );
    }
    assert_eq!(world.block(GATE_AT), Some(open));
    // Nobody in it: it closes.
    assert!(
        apply(
            &mut world,
            &registry,
            interact(open),
            &[outside],
            Some(&outside)
        )
        .is_ok()
    );
}

/// An interact on a block no transition changes, or whose hit misses the aimed state, changes
/// nothing.
#[test]
fn an_interact_needs_a_transition_and_a_hit_on_the_block() {
    let (registry, mut world) = gate_scene();
    let stone = registry.id_of("mossholm:stone").unwrap();
    let on_stone = Edit::Interact {
        block: BlockPos::new(2, 0, 2),
        face: Face::PosY,
        hit: [128, 255, 128],
        expected: stone,
    };
    assert_eq!(
        apply(&mut world, &registry, on_stone, &[], None),
        Err(EditError::NotInteractive)
    );
    let missed = Edit::Interact {
        block: GATE_AT,
        face: Face::PosX,
        hit: [255, 128, 128],
        expected: gate(&registry, "closed"),
    };
    assert_eq!(
        apply(&mut world, &registry, missed, &[], None),
        Err(EditError::TargetChanged)
    );
}

/// Speleothems (caves step C7) take their part from the cells above and below: a segment
/// placed on a lone stalagmite's tip turns it into a wide base, so the edit is refused when
/// that base would hold a player standing against the thin tip (review of C6 to C8).
#[test]
fn a_speleothem_never_widens_around_a_player() {
    let registry = game_content::load_engine_pack(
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

mod trace;

/// ADR 0041's amendment: a press writes what the block's `interact` says; a second press
/// expecting the first state is stale, one on a face or from a state it does not answer does
/// nothing, and none closes a block on a player.
#[test]
fn a_press_changes_a_block_once() {
    let hatch = r#"(color: (1, 2, 3), properties: { "shut": bool },
        components: [interact(property: "shut", action: set(value: "true"), faces: [up])],
        permutations: [(when: { "shut": false }, components: [shape(
            collision: empty, selection: boxes([(0, 0, 0, 16, 16, 16)]))])])"#;
    let registry = game_content::load_engine_pack(
        game_content::test_support::ENGINE_DIR,
        game_content::test_support::ENGINE_MANIFEST,
        &[
            ("air.ron", "(solid: false, color: (0, 0, 0))"),
            ("hatch.ron", hatch),
        ],
    )
    .unwrap();
    let id = |key: &str| registry.id_of(key).unwrap();
    let (open, shut) = (
        id("mossholm:hatch[shut=false]"),
        id("mossholm:hatch[shut=true]"),
    );
    let mut world = VoxelWorld::default();
    world.insert_chunk(
        game_voxel::ChunkPos::new(0, 0, 0),
        game_voxel::ChunkStorage::default(),
    );
    world.set_block(GATE_AT, open);
    let press = |face, expected| Edit::Interact {
        block: GATE_AT,
        face,
        hit: if face == Face::PosY {
            [128, 255, 128]
        } else {
            [255, 128, 128]
        },
        expected,
    };
    let inside = player([1.5, 1.0, 1.5]);
    let mut run = |edit, players: &[Aabb]| apply(&mut world, &registry, edit, players, None);
    let top = press(Face::PosY, open);
    assert_eq!(run(top, &[inside]), Err(EditError::ObstructedByPlayer));
    let side = press(Face::PosX, open);
    assert_eq!(run(side, &[]), Err(EditError::NotInteractive));
    assert_eq!(run(top, &[]).unwrap().new.first, shut);
    assert_eq!(run(top, &[]), Err(EditError::Stale));
    let again = press(Face::PosY, shut);
    assert_eq!(run(again, &[]), Err(EditError::NotInteractive));
}
