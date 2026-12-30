//! A collapse planned on a small world (ADR 0045): what falls, what stays, the cap, the
//! unknown, the owned cells and a neighbour's, a structure of plain blocks.

use std::collections::BTreeMap;

use game_content::test_support::shipped_with;

use super::*;

/// A branching stem and another branching type of one structure, owning `leaf` one cell
/// around their thin parts; a plain block of another structure; a leaf (solid, a full face as
/// a cover is: only its being owned keeps it from holding a member); the ground.
const FILES: [(&str, &str); 5] = [
    (
        "stem.ron",
        r#"(color: (1, 1, 1), placeable: false, components: [branching(solid_from: 3), collapse(structure: "test:growth", cap: 64, owns: Some((blocks: ["mossholm_survival:leaf"], around: 2, radius: 1, height: 0)))])"#,
    ),
    (
        "other.ron",
        r#"(color: (1, 1, 1), placeable: false, components: [branching(solid_from: 3), collapse(structure: "test:growth", cap: 64, owns: Some((blocks: ["mossholm_survival:leaf"], around: 2, radius: 1, height: 0)))])"#,
    ),
    (
        "pillar.ron",
        r#"(color: (1, 1, 1), components: [collapse(structure: "test:pillars", cap: 8)])"#,
    ),
    (
        "leaf.ron",
        "(opaque: false, render: cutout, color: (1, 1, 1), components: [placed])",
    ),
    ("ground.ron", "(color: (1, 1, 1))"),
];

/// The loaded content and a world: blocks by position, air elsewhere inside the box
/// x and z in -20..=20, y in -4..=40, unknown outside it.
struct Scene {
    registry: BlockRegistry,
    rules: CollapseRules,
    blocks: BTreeMap<BlockPos, BlockId>,
}

impl Scene {
    fn new() -> Self {
        let loaded = shipped_with(&FILES).unwrap();
        let rules = CollapseRules::new(&loaded.rules.collapse, &loaded.registry);
        let mut scene = Self {
            registry: loaded.registry,
            rules,
            blocks: BTreeMap::new(),
        };
        // The ground: a full layer at y 0.
        let ground = scene.id("mossholm_survival:ground");
        for x in -20..=20 {
            for z in -20..=20 {
                scene.blocks.insert(BlockPos::new(x, 0, z), ground);
            }
        }
        scene
    }

    fn id(&self, key: &str) -> BlockId {
        self.registry.id_of(key).unwrap()
    }

    fn put(&mut self, at: (i32, i32, i32), key: &str) {
        let id = self.id(key);
        self.blocks.insert(BlockPos::new(at.0, at.1, at.2), id);
    }

    /// A stem cell of `radius`.
    fn stem(&mut self, at: (i32, i32, i32), radius: u8) {
        self.put(at, &format!("mossholm_survival:stem[radius={radius}]"));
    }

    fn read(&self, pos: BlockPos) -> Option<Cell> {
        let inside = (-20..=20).contains(&pos.x)
            && (-20..=20).contains(&pos.z)
            && (-4..=40).contains(&pos.y);
        inside.then(|| Cell::single(self.blocks.get(&pos).copied().unwrap_or(BlockId::AIR)))
    }

    /// Breaks the block at `at` and plans its collapse.
    fn cut(&mut self, at: (i32, i32, i32), max_cells: usize) -> Plan {
        let pos = BlockPos::new(at.0, at.1, at.2);
        let broken = self.blocks.remove(&pos).unwrap();
        self.rules
            .plan(&self.registry, pos, broken, max_cells, |p| self.read(p))
    }

    /// A small structure: a stem rising from the ground at (0, 1, 0) to (0, 4, 0), radius 4,
    /// a limb (1, 4, 0) and (2, 4, 0) of radius 1, leaves around the limb.
    fn small() -> Self {
        let mut scene = Self::new();
        for y in 1..=4 {
            scene.stem((0, y, 0), 4);
        }
        scene.stem((1, 4, 0), 1);
        scene.stem((2, 4, 0), 1);
        for at in [(3, 4, 0), (1, 4, 1), (2, 4, 1), (1, 4, -1), (2, 4, -1)] {
            scene.put(at, "mossholm_survival:leaf[placed=false]");
        }
        scene
    }
}

fn at(x: i32, y: i32, z: i32) -> BlockPos {
    BlockPos::new(x, y, z)
}

fn falls(plan: Plan) -> (Vec<BlockPos>, Vec<BlockPos>) {
    match plan {
        Plan::Falls { mut members, owned } => {
            members.sort_unstable();
            (members, owned)
        }
        other => panic!("expected a fall, got {other:?}"),
    }
}

#[test]
fn cutting_the_base_brings_down_everything_above_with_its_owned_cells() {
    let mut scene = Scene::small();
    let (members, owned) = falls(scene.cut((0, 1, 0), 4096));
    assert_eq!(
        members,
        [
            at(0, 2, 0),
            at(0, 3, 0),
            at(0, 4, 0),
            at(1, 4, 0),
            at(2, 4, 0)
        ]
    );
    // Every leaf is stamped by the limb (radius 1, one around), none by the thick stem.
    assert_eq!(
        owned,
        [
            at(1, 4, -1),
            at(1, 4, 1),
            at(2, 4, -1),
            at(2, 4, 1),
            at(3, 4, 0)
        ]
    );
}

#[test]
fn cutting_a_limb_brings_down_only_what_lies_beyond_it() {
    let mut scene = Scene::small();
    let (members, owned) = falls(scene.cut((1, 4, 0), 4096));
    assert_eq!(members, [at(2, 4, 0)]);
    // The leaves around the cut cell go with what it held: no member left stamps them.
    assert_eq!(owned.len(), 5, "{owned:?}");
}

#[test]
fn cutting_above_the_ground_leaves_the_stump() {
    let mut scene = Scene::small();
    let (members, _) = falls(scene.cut((0, 2, 0), 4096));
    assert!(!members.contains(&at(0, 1, 0)));
    assert_eq!(members.len(), 4);
}

/// ADR 0033's amendment of 2026-12-23: a cut that leaves a member there keeps the cells that
/// member owns.
#[test]
fn a_member_left_by_the_cut_keeps_its_owned_cells() {
    let mut scene = Scene::small();
    let tip = at(2, 4, 0);
    let broken = scene.blocks.get(&tip).copied().unwrap();
    // The other branching type, which owns the same blocks and is not joined to the limb.
    scene.put((2, 4, 0), "mossholm_survival:other[radius=1]");
    let plan = scene
        .rules
        .plan(&scene.registry, tip, broken, 4096, |p| scene.read(p));
    assert_eq!(plan, Plan::Nothing);
}

#[test]
fn cutting_a_tip_takes_only_the_cells_it_alone_owned() {
    let mut scene = Scene::small();
    // The limb's tip cut: no member falls; of its leaves only the one no member left stamps
    // goes (the others are in the disc of the limb cell left at (1, 4, 0)).
    assert_eq!(
        scene.cut((2, 4, 0), 4096),
        Plan::Falls {
            members: vec![],
            owned: vec![at(3, 4, 0)],
        }
    );
    // Not a member: nothing.
    assert_eq!(scene.cut((3, 4, 0), 4096), Plan::Nothing);
    // A thick cell owns nothing: cutting the top of a lone stem brings nothing down.
    let mut scene = Scene::new();
    for y in 1..=3 {
        scene.stem((0, y, 0), 8);
    }
    scene.put((1, 3, 0), "mossholm_survival:leaf[placed=false]");
    assert_eq!(scene.cut((0, 3, 0), 4096), Plan::Nothing);
}

/// ADR 0038's "unknown never breaks" for owned cells too: a cell a member could keep from a
/// place that is not known stays.
#[test]
fn an_owned_cell_a_keeper_may_hold_from_the_unknown_stays() {
    let mut scene = Scene::new();
    // At the box's east edge (x 20): beyond it the world is unknown.
    for y in 1..=4 {
        scene.stem((18, y, 0), 4);
    }
    scene.stem((19, 4, 0), 1);
    scene.put((20, 4, 0), "mossholm_survival:leaf[placed=false]");
    scene.put((19, 4, 1), "mossholm_survival:leaf[placed=false]");
    let (members, owned) = falls(scene.cut((18, 1, 0), 4096));
    assert_eq!(members.len(), 4);
    // (20, 4, 0)'s keepers could stand at x 21, unknown: it stays; (19, 4, 1)'s are known.
    assert_eq!(owned, [at(19, 4, 1)]);
}

#[test]
fn past_the_cap_only_the_cut_breaks() {
    let mut scene = Scene::new();
    for y in 1..=30 {
        scene.stem((0, y, 0), 8);
    }
    // 29 cells above the cut: past a server cap of 20, and past the rule's 64 in a taller one.
    assert_eq!(scene.cut((0, 1, 0), 20), Plan::OverCap);
    let mut scene = Scene::new();
    for y in 1..=30 {
        scene.stem((0, y, 0), 8);
    }
    assert_eq!(falls(scene.cut((0, 1, 0), 29)).0.len(), 29);
}

#[test]
fn an_unknown_cell_holds_what_reaches_it() {
    let mut scene = Scene::new();
    // A stem up to the box's top (y 40): beyond it the world is unknown.
    for y in 1..=40 {
        scene.stem((0, y, 0), 8);
    }
    assert_eq!(scene.cut((0, 1, 0), 4096), Plan::Nothing);
}

#[test]
fn a_neighbours_owned_cells_stay_where_its_own_members_stamp_them() {
    let mut scene = Scene::small();
    // A second structure whose limb (radius 1) stamps the leaf at (3, 4, 0) too.
    for y in 1..=4 {
        scene.stem((5, y, 0), 4);
    }
    scene.stem((4, 4, 0), 1);
    let (members, owned) = falls(scene.cut((0, 1, 0), 4096));
    assert!(!members.contains(&at(4, 4, 0)) && !members.contains(&at(5, 4, 0)));
    assert!(!owned.contains(&at(3, 4, 0)), "{owned:?}");
    assert_eq!(owned.len(), 4);
}

#[test]
fn a_member_of_another_type_neither_links_nor_holds_sideways() {
    let mut scene = Scene::small();
    // Another branching type of the same structure touches the limb's tip from beside and
    // stands on the ground: no arm joins them, so it is not taken and does not hold the limb.
    for y in 1..=4 {
        scene.put((2, y, 1), "mossholm_survival:other[radius=8]");
    }
    scene.blocks.remove(&at(2, 4, 1));
    scene.put((2, 4, 1), "mossholm_survival:other[radius=8]");
    let (members, _) = falls(scene.cut((0, 1, 0), 4096));
    assert!(members.contains(&at(2, 4, 0)));
    assert!(members.iter().all(|pos| pos.z == 0), "{members:?}");
}

#[test]
fn a_branch_resting_on_its_owned_cells_is_not_held_by_them() {
    let mut scene = Scene::small();
    // A leaf full block under the limb would be a full top face: owned, it holds nothing.
    scene.put((2, 3, 0), "mossholm_survival:leaf[placed=false]");
    let (members, _) = falls(scene.cut((0, 1, 0), 4096));
    assert!(members.contains(&at(2, 4, 0)));
}

#[test]
fn plain_members_fall_unless_a_full_face_holds_them() {
    let mut scene = Scene::new();
    for y in 1..=3 {
        scene.put((0, y, 0), "mossholm_survival:pillar");
    }
    let (members, owned) = falls(scene.cut((0, 1, 0), 4096));
    assert_eq!(members, [at(0, 2, 0), at(0, 3, 0)]);
    assert!(owned.is_empty());
    // Against a wall beside it, the stack holds.
    let mut scene = Scene::new();
    for y in 1..=3 {
        scene.put((0, y, 0), "mossholm_survival:pillar");
        scene.put((1, y, 0), "mossholm_survival:ground");
    }
    assert_eq!(scene.cut((0, 1, 0), 4096), Plan::Nothing);
}

/// The cost of planning the collapse of the shipped pack's generated structures (ADR 0045's
/// confirmation: a capped collapse must fit a tick): every member of a generated jungle with
/// no member under it (bases, and the limbs' undersides) cut, the slowest plan and the
/// largest fall reported (2026-12-21, release: 2,085 cuts, slowest 3.9 ms, largest fall 185
/// members and 594 owned cells; a 2×2 base holds while one of its four cells stands). A
/// measurement, run in release: `cargo nextest run -p game_server --release --run-ignored
/// only --no-capture collapse_of_generated`.
#[test]
#[ignore = "measurement: run it in release"]
fn collapse_of_generated_structures_measured() {
    let loaded = game_content::test_support::shipped();
    let registry = loaded.registry;
    let text = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../content/mossholm_survival/world/worldgen.ron"
    ))
    .unwrap();
    let settings = game_content::worldgen::load_worldgen(&text, &registry).unwrap();
    let generator =
        game_worldgen::WorldGenerator::with_fluids(42, &settings, &registry, &loaded.rules.fluids)
            .unwrap();
    let rules = CollapseRules::new(&loaded.rules.collapse, &registry);
    let mut world = game_sim::VoxelWorld::default();
    for x in -66..=-62 {
        for z in 42..=46 {
            for y in -1..=2 {
                let pos = game_voxel::ChunkPos::new(x, y, z);
                world.insert_chunk(pos, generator.generate_chunk(pos));
            }
        }
    }
    let (mut slowest, mut largest, mut bases) = (std::time::Duration::ZERO, (0, 0), 0);
    for x in -64 * 32..-63 * 32 + 32 {
        for z in 43 * 32..45 * 32 {
            for y in -20..60 {
                let pos = BlockPos::new(x, y, z);
                let below = BlockPos::new(x, y - 1, z);
                let member = |p| {
                    world
                        .cell(p)
                        .is_some_and(|c| rules.rule_of(c.first).is_some())
                };
                if !member(pos) || member(below) {
                    continue;
                }
                let broken = world.cell(pos).unwrap().first;
                let mut cut = world.clone();
                cut.set_block(pos, BlockId::AIR);
                let started = std::time::Instant::now();
                let plan = rules.plan(&registry, pos, broken, 4096, |p| cut.cell(p));
                let took = started.elapsed();
                bases += 1;
                slowest = slowest.max(took);
                if let Plan::Falls { members, owned } = plan
                    && members.len() + owned.len() > largest.0 + largest.1
                {
                    largest = (members.len(), owned.len());
                }
            }
        }
    }
    println!(
        "collapse plans: {bases} bases cut, slowest {slowest:?}, largest fall {} members and {} owned cells",
        largest.0, largest.1
    );
    assert!(bases > 10, "{bases} bases");
}

/// The owner's choice of 2026-12-21: an owned block a player placed (`placed=true`) is never
/// taken by a collapse, even where a fallen member stamps it alone.
#[test]
fn a_placed_owned_block_stays() {
    let mut scene = Scene::small();
    scene.put((3, 4, 0), "mossholm_survival:leaf[placed=true]");
    let (members, owned) = falls(scene.cut((0, 1, 0), 4096));
    assert_eq!(members.len(), 5);
    assert!(!owned.contains(&at(3, 4, 0)), "{owned:?}");
    assert_eq!(owned.len(), 4);
}
