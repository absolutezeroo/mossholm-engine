//! Blocks of several cells (ADR 0056): placed whole or not at all, pressed and broken as one,
//! whichever part is named.

use game_content::test_support::{ENGINE_DIR, ENGINE_MANIFEST};
use game_protocol::PlaceAim;
use game_voxel::{ChunkPos, ChunkStorage, SUB_BLOCK_UNITS, SubBlockPos};
use proptest::prelude::*;

use super::*;
use crate::{Applied, Edit, EditCooldown, PlaceStep, PlaceTrace, Tick, edit_cells};

const FLOOR: BlockPos = BlockPos::new(4, 0, 4);
const ON_TOP: [u8; 3] = [128, 255, 128];

struct Scene {
    registry: BlockRegistry,
    world: VoxelWorld,
}

impl Scene {
    /// Stone at y = 0 under the chunk (0, 0, 0), air above, the chunk over it loaded too. Blocks:
    /// a door (two cells up, the lower one on a floor, `open`), a bed (its foot behind it, both on
    /// a floor), a hatch that also goes in downwards, a statue that replaces nothing, a tall plant
    /// one builds through, and a crate that leaves an empty one.
    fn new() -> Self {
        let files = [
            ("air.ron", "(solid: false, opaque: false, color: (0, 0, 0))"),
            (
                "bed.ron",
                "(color: (1, 1, 1), components: [orientable(family: horizontal), \
                 requires_support(side: below), multi_cell(cells: [(0, 0, 1)])])",
            ),
            (
                "crate.ron",
                "(color: (1, 1, 1), components: [multi_cell(cells: [(0, 1, 0)]), \
                 becomes(on_break: \"mossholm:emptied\")])",
            ),
            (
                "door.ron",
                r#"(color: (1, 1, 1), opaque: false, properties: { "open": bool },
                    components: [
                        orientable(family: horizontal),
                        requires_support(side: below),
                        multi_cell(cells: [(0, 1, 0)]),
                        interact(property: "open", action: toggle),
                        shape(collision: boxes([(0, 0, 13, 16, 16, 16)])),
                    ],
                    permutations: [
                        (when: { "open": "true" },
                         components: [shape(collision: boxes([(0, 0, 0, 3, 16, 16)]))]),
                    ])"#,
            ),
            (
                "emptied.ron",
                "(color: (1, 1, 1), components: [multi_cell(cells: [(0, 1, 0)])])",
            ),
            (
                "hatch.ron",
                "(color: (1, 1, 1), components: [multi_cell(cells: [(0, 1, 0)], anchors: [0, 1])])",
            ),
            (
                "statue.ron",
                "(color: (1, 1, 1), components: [multi_cell(cells: [(0, 1, 0), (0, 2, 0)], \
                 replaces: false)])",
            ),
            ("stone.ron", "(color: (1, 1, 1))"),
            (
                "tall_plant.ron",
                "(solid: false, opaque: false, color: (0, 9, 0), components: [replaceable, \
                 requires_support(side: below), multi_cell(cells: [(0, 1, 0)])])",
            ),
        ];
        let registry =
            game_content::blocks::load_engine_pack(ENGINE_DIR, ENGINE_MANIFEST, &files).unwrap();
        let mut world = VoxelWorld::default();
        world.insert_chunk(ChunkPos::new(0, 0, 0), ChunkStorage::default());
        world.insert_chunk(ChunkPos::new(0, 1, 0), ChunkStorage::default());
        let mut scene = Self { registry, world };
        for x in 0..32 {
            for z in 0..32 {
                scene.set(BlockPos::new(x, 0, z), "stone");
            }
        }
        scene
    }

    /// `key` in the engine pack; a bare name is its default state.
    fn id(&self, key: &str) -> BlockId {
        self.registry
            .resolve_name(&format!("mossholm:{key}"))
            .and_then(|full| self.registry.id_of(&full))
            .unwrap_or_else(|| panic!("no {key}"))
    }

    fn set(&mut self, pos: BlockPos, key: &str) {
        let id = self.id(key);
        self.world.set_block(pos, id);
    }

    fn block(&self, pos: BlockPos) -> &str {
        let id = self.world.block(pos).unwrap();
        self.registry.name(id).unwrap()
    }

    /// A placement of `key` through `face` of `against`, looking north (`yaw` 0): an `orientable`
    /// block then faces south.
    fn placing(&self, against: BlockPos, face: Face, key: &str, hit: [u8; 3]) -> Edit {
        Edit::Place {
            against,
            face,
            block: self.id(key),
            aim: PlaceAim {
                hit,
                yaw: 0,
                pitch: 0,
                sneak: false,
            },
        }
    }

    fn place_on(&self, against: BlockPos, key: &str) -> Edit {
        self.placing(against, Face::PosY, key, ON_TOP)
    }

    /// An interact with the block at `pos`, through the face its closed shape touches.
    fn press(&self, pos: BlockPos) -> Edit {
        let expected = self.world.block(pos).unwrap();
        let hit_face = Face::ALL
            .into_iter()
            .find_map(|face| {
                let shape = self.registry.selection(expected);
                let one = shape.boxes().first()?;
                let (axis, positive) = game_voxel::shape::face_axis(face);
                let mut hit: [u8; 3] = std::array::from_fn(|at| (one.min[at] + one.max[at]) * 8);
                let plane = if positive {
                    one.max[axis]
                } else {
                    one.min[axis]
                };
                hit[axis] = u8::try_from(u16::from(plane) * 16).unwrap_or(255);
                super::super::resolve::hit_on_selection(shape, face, hit).then_some((face, hit))
            })
            .unwrap();
        Edit::Interact {
            block: pos,
            face: hit_face.0,
            hit: hit_face.1,
            expected,
        }
    }

    fn edit(&mut self, edit: Edit, players: &[Aabb]) -> Result<Applied, EditError> {
        crate::try_edit(
            &mut self.world,
            &self.registry,
            edit,
            players,
            &mut EditCooldown::default(),
            Tick(0),
        )
    }

    /// `edit` is refused with `expected`, and writes nothing.
    fn refused(&mut self, edit: Edit, players: &[Aabb], expected: EditError) {
        let before = self.world.clone();
        let mut cooldown = EditCooldown::default();
        let refused = crate::try_edit(
            &mut self.world,
            &self.registry,
            edit,
            players,
            &mut cooldown,
            Tick(0),
        );
        assert_eq!(refused, Err(expected), "{edit:?}");
        assert_eq!(self.world, before, "changed by {edit:?}");
        assert_eq!(cooldown, EditCooldown::default());
    }

    /// Every cell of `key`'s default state placed on [`FLOOR`], its first part first.
    fn cells_of(&mut self, key: &str) -> Vec<BlockPos> {
        let applied = self.edit(self.place_on(FLOOR, key), &[]).unwrap();
        applied.cells().map(|change| change.pos).collect()
    }
}

/// A player standing with its feet at `feet`, in blocks.
fn player(feet: [f64; 3]) -> Aabb {
    let [x, y, z] = feet.map(|at| (at * f64::from(SUB_BLOCK_UNITS)) as i32);
    crate::player_aabb(SubBlockPos { x, y, z })
}

fn up(pos: BlockPos, by: i32) -> BlockPos {
    BlockPos::new(pos.x, pos.y + by, pos.z)
}

/// Every part is written at once, each with the state of its part, the aimed cell first; the cells
/// the edit is said to change are those it changes.
#[test]
fn a_block_of_several_cells_is_placed_whole() {
    let mut scene = Scene::new();
    let at = up(FLOOR, 1);
    let place = scene.place_on(FLOOR, "door");
    let named = edit_cells(&scene.world, &scene.registry, place, &[], None).unwrap();
    let applied = scene.edit(place, &[]).unwrap();
    let written: Vec<_> = applied.cells().map(|change| change.pos).collect();
    assert_eq!(written, [at, up(at, 1)]);
    assert_eq!(written, named);
    assert!(
        applied
            .cells()
            .all(|change| change.old == Cell::single(BlockId::AIR))
    );
    let [lower, upper] = [at, up(at, 1)].map(|pos| scene.block(pos).to_owned());
    assert!(lower.starts_with("mossholm:door[facing="), "{lower}");
    assert!(lower.contains("part=0"), "{lower}");
    assert_eq!(upper, lower.replace("part=0", "part=1"));
    // The foot of the bed lies behind it, whichever way it was placed.
    let mut scene = Scene::new();
    let cells = scene.cells_of("bed");
    let [head, foot] = cells[..] else {
        panic!("{cells:?}");
    };
    let id = scene.world.block(head).unwrap();
    let others: Vec<_> = scene.registry.other_parts(id, head).collect();
    assert_eq!(others, [(foot, scene.world.block(foot).unwrap())]);
    assert_eq!(
        (foot.y, (foot.x - head.x).abs() + (foot.z - head.z).abs()),
        (1, 1)
    );
}

/// Each other cell in turn taken, without its floor or unknown: nothing is written, and the world
/// is as it was.
#[test]
fn a_block_is_not_placed_where_a_part_cannot_be() {
    for part in 1..3 {
        let mut scene = Scene::new();
        scene.set(up(FLOOR, 1 + part), "stone");
        let place = scene.place_on(FLOOR, "statue");
        scene.refused(place, &[], EditError::Occupied);
    }
    // The floor under the foot alone.
    let mut scene = Scene::new();
    let cells = scene.cells_of("bed");
    let mut scene = Scene::new();
    scene.set(up(cells[1], -1), "air");
    let place = scene.place_on(FLOOR, "bed");
    scene.refused(place, &[], EditError::NoSupport);
    // The upper cell in a chunk that is not loaded, then past the top of the world.
    let mut scene = Scene::new();
    let top = BlockPos::new(4, 30, 4);
    scene.set(top, "stone");
    scene.world.remove_chunk(ChunkPos::new(0, 1, 0));
    let place = scene.place_on(top, "door");
    let above = up(top, 2);
    scene.refused(place, &[], EditError::NotLoaded(above));
    let mut scene = Scene::new();
    let last = BlockPos::new(4, game_voxel::WORLD_MAX_Y - 1, 4);
    scene
        .world
        .insert_chunk(last.chunk(), ChunkStorage::default());
    scene.set(up(last, -1), "stone");
    let place = scene.place_on(up(last, -1), "door");
    scene.refused(place, &[], EditError::OutOfWorld(up(last, 1)));
}

/// A player inside any part, not only the one the aim chose.
#[test]
fn a_block_is_not_placed_over_a_player() {
    let mut scene = Scene::new();
    let cells = scene.cells_of("bed");
    let mut scene = Scene::new();
    let foot = cells[1];
    let body = player([f64::from(foot.x) + 0.5, 1.0, f64::from(foot.z) + 0.5]);
    let place = scene.place_on(FLOOR, "bed");
    scene.refused(place, &[body], EditError::ObstructedByPlayer);
    // Standing on what is above the first cell.
    let over = player([4.5, 2.5, 4.5]);
    let place = scene.place_on(FLOOR, "hatch");
    scene.refused(place, &[over], EditError::ObstructedByPlayer);
}

/// `anchors`: the parts that may take the cell aimed at, in order; when none fits, the first one's
/// refusal.
#[test]
fn the_first_anchor_that_fits_is_taken() {
    let mut scene = Scene::new();
    let at = up(FLOOR, 1);
    let place = scene.place_on(FLOOR, "hatch");
    scene.edit(place, &[]).unwrap();
    assert_eq!(scene.block(at), "mossholm:hatch[part=0]");
    // Under a ceiling, against its lower side: the second part goes there, the first below it.
    let mut scene = Scene::new();
    let ceiling = up(FLOOR, 5);
    scene.set(ceiling, "stone");
    let place = scene.placing(ceiling, Face::NegY, "hatch", [128, 0, 128]);
    let applied = scene.edit(place, &[]).unwrap();
    assert_eq!(applied.pos, up(ceiling, -1));
    assert_eq!(scene.block(up(ceiling, -1)), "mossholm:hatch[part=1]");
    assert_eq!(scene.block(up(ceiling, -2)), "mossholm:hatch[part=0]");
    // One free cell alone.
    let mut scene = Scene::new();
    scene.set(up(FLOOR, 2), "stone");
    let place = scene.place_on(FLOOR, "hatch");
    scene.refused(place, &[], EditError::Occupied);
}

/// The steps told are those of the placement answered, each kind once.
#[test]
fn the_trace_tells_the_room_of_the_other_cells() {
    let trace = |scene: &Scene, edit: Edit| {
        let Edit::Place {
            against,
            face,
            block,
            aim,
        } = edit
        else {
            panic!("no placement");
        };
        let mut trace = PlaceTrace::default();
        let result = crate::resolve_place_traced(
            &scene.world,
            &scene.registry,
            against,
            face,
            block,
            &aim,
            &[],
            &mut trace,
        );
        let plain = crate::resolve_place(
            &scene.world,
            &scene.registry,
            against,
            face,
            block,
            &aim,
            &[],
        );
        assert_eq!(result, plain);
        (result.is_ok(), trace.steps)
    };
    let mut scene = Scene::new();
    let (placed, steps) = trace(&scene, scene.place_on(FLOOR, "door"));
    assert!(placed);
    assert_eq!(steps.len(), crate::MAX_PLACE_STEPS);
    assert!(steps.contains(&PlaceStep::Room {
        cells: 1,
        taken: None
    }));
    let above = up(FLOOR, 2);
    scene.set(above, "stone");
    // Neither anchor fits: the first one's, up.
    let (placed, steps) = trace(&scene, scene.place_on(FLOOR, "hatch"));
    assert!(!placed);
    let taken = PlaceStep::Room {
        cells: 1,
        taken: Some((above, Cell::single(scene.id("stone")))),
    };
    assert_eq!(PlaceTrace::deciding(&steps), Some(&taken));
    let rooms = steps
        .iter()
        .filter(|step| matches!(step, PlaceStep::Room { .. }));
    assert_eq!(rooms.count(), 1);
}

/// What the parts replace goes, whole: of a tall plant, the cell no part takes too. `replaces:
/// false` asks for air.
#[test]
fn what_a_part_replaces_goes_whole() {
    let mut scene = Scene::new();
    scene.cells_of("tall_plant");
    let at = up(FLOOR, 1);
    // Aimed at the plant's lower half, a full block takes its place: nothing is left above.
    let place = scene.placing(at, Face::NegZ, "stone", [128, 128, 0]);
    let applied = scene.edit(place, &[]).unwrap();
    assert_eq!(applied.cells().count(), 2);
    assert_eq!(scene.block(at), "mossholm:stone");
    assert_eq!(scene.block(up(at, 1)), "mossholm:air");
    // Its upper half taken alone: the lower one goes with it.
    let mut scene = Scene::new();
    scene.cells_of("tall_plant");
    let place = scene.placing(up(at, 1), Face::NegZ, "hatch", [128, 128, 0]);
    scene.edit(place, &[]).unwrap();
    let blocks = [0, 1, 2].map(|by| scene.block(up(at, by)).to_owned());
    assert_eq!(
        blocks,
        [
            "mossholm:air",
            "mossholm:hatch[part=0]",
            "mossholm:hatch[part=1]"
        ]
    );
    // The first cell may take a replaceable block's, the others only an empty one.
    let mut scene = Scene::new();
    scene.cells_of("tall_plant");
    let place = scene.placing(at, Face::NegZ, "statue", [128, 128, 0]);
    scene.refused(place, &[], EditError::Occupied);
}

/// A press on any part opens them all, and the next closes them.
#[test]
fn a_press_moves_every_part() {
    for pressed in 0..2 {
        let mut scene = Scene::new();
        let cells = scene.cells_of("door");
        let applied = scene.edit(scene.press(cells[pressed]), &[]).unwrap();
        assert_eq!(applied.pos, cells[pressed]);
        assert_eq!(applied.cells().count(), 2);
        for &cell in &cells {
            assert!(scene.block(cell).contains("open=true"));
        }
        scene.edit(scene.press(cells[1 - pressed]), &[]).unwrap();
        for &cell in &cells {
            assert!(scene.block(cell).contains("open=false"));
        }
    }
}

/// A press writes all the parts or none: refused where one is missing or unknown, or would close
/// on a player.
#[test]
fn a_press_is_refused_when_a_part_cannot_follow() {
    let mut scene = Scene::new();
    let cells = scene.cells_of("door");
    let press = scene.press(cells[0]);
    scene.set(cells[1], "air");
    scene.refused(press, &[], EditError::Stale);
    // Of another state than its own.
    let open = scene
        .block(cells[0])
        .replace("mossholm:", "")
        .replace("open=false", "open=true")
        .replace("part=0", "part=1");
    scene.set(cells[1], &open);
    scene.refused(press, &[], EditError::Stale);
    let mut scene = Scene::new();
    let top = BlockPos::new(4, 30, 4);
    scene.set(top, "stone");
    scene.edit(scene.place_on(top, "door"), &[]).unwrap();
    let lower = up(top, 1);
    let press = scene.press(lower);
    scene.world.remove_chunk(ChunkPos::new(0, 1, 0));
    scene.refused(press, &[], EditError::NotLoaded(up(lower, 1)));
}

/// A body where only the upper part closes: the whole stays open.
#[test]
fn a_door_never_closes_on_a_player() {
    let mut scene = Scene::new();
    let cells = scene.cells_of("door");
    scene.edit(scene.press(cells[0]), &[]).unwrap();
    // Where the upper part closes: across the cell at the side its closed box is on.
    let closed = scene
        .block(cells[1])
        .replace("mossholm:", "")
        .replace("open=true", "open=false");
    let one = scene.registry.collision(scene.id(&closed)).boxes()[0].aabb_in(cells[1]);
    let body = Aabb {
        min: SubBlockPos {
            y: one.min.y + SUB_BLOCK_UNITS / 2,
            ..one.min
        },
        max: one.max,
    };
    let press = scene.press(cells[0]);
    scene.refused(press, &[body], EditError::ObstructedByPlayer);
    scene.edit(press, &[]).unwrap();
}

/// A break of any part takes them all; a part already gone, or not known, is left out.
#[test]
fn a_break_of_any_part_takes_them_all() {
    for broken in 0..3 {
        let mut scene = Scene::new();
        let cells = scene.cells_of("statue");
        let applied = scene
            .edit(
                Edit::Break {
                    block: cells[broken],
                },
                &[],
            )
            .unwrap();
        assert_eq!(applied.pos, cells[broken]);
        assert_eq!(applied.others.len(), 2);
        for &cell in &cells {
            assert_eq!(scene.block(cell), "mossholm:air");
        }
    }
    let mut scene = Scene::new();
    let cells = scene.cells_of("statue");
    scene.set(cells[2], "stone");
    let applied = scene.edit(Edit::Break { block: cells[0] }, &[]).unwrap();
    assert_eq!(applied.others.len(), 1);
    assert_eq!(scene.block(cells[2]), "mossholm:stone");
    // Its upper part unknown: that chunk's load will judge it.
    let mut scene = Scene::new();
    let top = BlockPos::new(4, 30, 4);
    scene.set(top, "stone");
    scene.edit(scene.place_on(top, "door"), &[]).unwrap();
    scene.world.remove_chunk(ChunkPos::new(0, 1, 0));
    let applied = scene.edit(Edit::Break { block: up(top, 1) }, &[]).unwrap();
    assert!(applied.others.is_empty());
}

/// `becomes(on_break)`: the block of the same cells it leaves stands whole, or not at all.
#[test]
fn a_break_leaves_a_whole_block_or_nothing() {
    let mut scene = Scene::new();
    let cells = scene.cells_of("crate");
    scene.edit(Edit::Break { block: cells[1] }, &[]).unwrap();
    assert_eq!(scene.block(cells[0]), "mossholm:emptied[part=0]");
    assert_eq!(scene.block(cells[1]), "mossholm:emptied[part=1]");
    // A part of it gone already: the other would have nothing beside it.
    let mut scene = Scene::new();
    let cells = scene.cells_of("crate");
    scene.set(cells[1], "air");
    scene.edit(Edit::Break { block: cells[0] }, &[]).unwrap();
    assert_eq!(scene.block(cells[0]), "mossholm:air");
    // Its upper part unknown: the break is made all the same, and that part goes with its
    // chunk's load.
    let mut scene = Scene::new();
    let top = BlockPos::new(4, 30, 4);
    scene.set(top, "stone");
    scene.edit(scene.place_on(top, "crate"), &[]).unwrap();
    scene.world.remove_chunk(ChunkPos::new(0, 1, 0));
    let applied = scene.edit(Edit::Break { block: up(top, 1) }, &[]).unwrap();
    assert!(applied.others.is_empty());
    assert_eq!(scene.block(up(top, 1)), "mossholm:air");
}

proptest! {
    /// Whatever players do, in any order and with bodies in the way, an edit leaves no part
    /// without the others: refused edits write nothing, accepted ones exactly the cells named.
    #[test]
    fn edits_never_leave_half_a_block(
        edits in proptest::collection::vec(
            (0..3_u8, 2..6_i32, 0..5_i32, 2..6_i32, 0..6_usize, 0..6_usize),
            1..24,
        ),
        body in proptest::option::of((2..6_i32, 1..4_i32, 2..6_i32)),
    ) {
        const PLACED: [&str; 6] = ["door", "bed", "hatch", "statue", "tall_plant", "stone"];
        let mut scene = Scene::new();
        let bodies: Vec<Aabb> = body
            .map(|(x, y, z)| player([f64::from(x) + 0.5, f64::from(y), f64::from(z) + 0.5]))
            .into_iter()
            .collect();
        for (kind, x, y, z, face, placed) in edits {
            let pos = BlockPos::new(x, y, z);
            let edit = match kind {
                // The floor stays: what stands on it is judged after the edit, by the server.
                0 if y > 0 => Edit::Break { block: pos },
                1 if scene.block(pos).contains("open=") => scene.press(pos),
                _ => {
                    let face = Face::ALL[face];
                    let (axis, positive) = game_voxel::shape::face_axis(face);
                    let mut hit = [128; 3];
                    hit[axis] = if positive { 255 } else { 0 };
                    scene.placing(pos, face, PLACED[placed], hit)
                }
            };
            let before = scene.world.clone();
            let named = edit_cells(&scene.world, &scene.registry, edit, &bodies, None);
            match scene.edit(edit, &bodies) {
                Ok(applied) => {
                    let written: Vec<_> = applied.cells().map(|change| change.pos).collect();
                    prop_assert_eq!(Ok(written), named);
                    for change in applied.cells() {
                        prop_assert_eq!(before.cell(change.pos), Some(change.old));
                        prop_assert_eq!(scene.world.cell(change.pos), Some(change.new));
                    }
                }
                Err(_) => prop_assert_eq!(&scene.world, &before),
            }
        }
        // Every cell the edits could reach.
        for x in 0..8 {
            for y in 0..9 {
                for z in 0..8 {
                    let pos = BlockPos::new(x, y, z);
                    let id = scene.world.block(pos).unwrap();
                    let parts = scene.registry.other_parts(id, pos).count();
                    let standing = standing_parts(&scene.world, &scene.registry, id, pos);
                    prop_assert_eq!(standing.len(), parts, "{} at {:?}", scene.block(pos), pos);
                }
            }
        }
    }
}
