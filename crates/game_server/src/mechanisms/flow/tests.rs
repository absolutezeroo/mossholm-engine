//! The rules of one cell, on the shipped fluids: the ticks its data give, and names a registry
//! lacks.

use std::collections::BTreeMap;

use game_worldgen::{LEVEL_PARTS, Reach};

use super::*;

/// Delays become ticks, never none; the pack's names find their ids.
#[test]
fn the_packs_rules_are_resolved_on_the_worlds_ids() {
    let loaded = game_content::test_support::shipped();
    let rules = FlowRules::new(
        &loaded.rules.fluids,
        &loaded.rules.floodable,
        &loaded.registry,
    );
    assert_eq!(rules.fluids.len(), 2);
    let id = |name: &str| {
        let key = loaded.registry.resolve_name(name).unwrap();
        loaded.registry.id_of(&key).unwrap()
    };
    let (_, lava) = rules.rule(id("mossholm_survival:lava")).unwrap();
    assert_eq!((lava.delay, lava.drain_delay), (45, 22));
    assert_eq!(lava.reactions.len(), 5);
    let falling = loaded.registry.fluid(lava.falling).unwrap();
    assert_eq!((falling.level, falling.falling), (1, true));
    for (level, &state) in lava.levels.iter().enumerate() {
        let state = loaded.registry.fluid(state).unwrap();
        assert_eq!((usize::from(state.level), state.falling), (level, false));
    }
    let web = usize::from(id("mossholm_survival:cobweb").0);
    assert_eq!(rules.floods[web], Floods::Every);
    assert!(rules.rule(id("mossholm_survival:stone")).is_none());
}

/// Content without fluid makes no rule, and rules on names a world lacks do nothing.
#[test]
fn a_world_without_the_fluids_never_flows() {
    let loaded = game_content::test_support::shipped();
    let empty = FlowRules::new(&BTreeMap::new(), &loaded.rules.floodable, &loaded.registry);
    assert!(empty.is_empty());
    let bare = BlockRegistry::new(Vec::new());
    if let Ok(bare) = bare {
        assert!(FlowRules::new(&loaded.rules.fluids, &loaded.rules.floodable, &bare).is_empty());
    }
}

/// The shipped land, its generator and its flow.
struct Shipped {
    registry: BlockRegistry,
    rules: FlowRules,
    settings: game_content::worldgen::WorldgenSettings,
    generator: game_worldgen::WorldGenerator,
}

/// `change` moves its settings first.
fn shipped_land(change: impl FnOnce(&mut game_content::worldgen::WorldgenSettings)) -> Shipped {
    let loaded = game_content::test_support::shipped();
    let rules = FlowRules::new(
        &loaded.rules.fluids,
        &loaded.rules.floodable,
        &loaded.registry,
    );
    let mut settings = game_content::worldgen::load_worldgen(
        include_str!("../../../../../content/mossholm_survival/world/worldgen.ron"),
        &loaded.registry,
    )
    .unwrap();
    change(&mut settings);
    let generator = game_worldgen::WorldGenerator::with_fluids(
        42,
        &settings,
        &loaded.registry,
        &loaded.rules.fluids,
    )
    .unwrap();
    Shipped {
        registry: loaded.registry,
        rules,
        settings,
        generator,
    }
}

const MOLTEN: &str = r#"block("mossholm_survival:lava")"#;

/// The shipped land as a pack changes it with the fragment `text`.
fn packed_land(text: &str) -> Shipped {
    let fragment = game_content::worldgen::FragmentSource {
        pack: "mymod",
        file: "mymod/world/worldgen/courses.ron",
        text,
    };
    let registry = game_content::test_support::shipped_registry();
    shipped_land(|settings| {
        *settings =
            game_content::worldgen::merge_worldgen(settings, &[fragment], &registry).unwrap();
    })
}

impl Shipped {
    /// Generates chunk column `(cx, cz)` between two layers with everything beside it, and
    /// requires that no fluid in it has anything to do. What it generated, and how many cells of
    /// fluid the column holds.
    fn still(
        &self,
        (cx, cz): (i32, i32),
        layers: std::ops::RangeInclusive<i32>,
    ) -> (VoxelWorld, usize) {
        let mut world = VoxelWorld::default();
        for (dx, dz) in (-1..=1).flat_map(|dx| (-1..=1).map(move |dz| (dx, dz))) {
            for y in layers.start() - 1..=layers.end() + 1 {
                let pos = ChunkPos::new(cx + dx, y, cz + dz);
                let generated = self.generator.generate(pos);
                world.insert_chunk(pos, generated.blocks);
                if let Some(layer) = generated.fluids {
                    world.insert_fluid_layer(pos, layer);
                }
            }
        }
        let mut fluids = 0;
        for pos in layers.map(|y| ChunkPos::new(cx, y, cz)) {
            for at in LocalPos::all().map(|local| pos.block(local)) {
                if world.fluid(at) == Some(BlockId::AIR) {
                    continue;
                }
                fluids += 1;
                let writes = self
                    .rules
                    .step(&world, &self.registry, at, |contact| contact.map(|_| 0));
                assert!(writes.is_empty(), "{at:?}: {writes:?}");
            }
        }
        (world, fluids)
    }
}

/// INV-33 on the shipped world: no fluid the generator writes has anything to do, across
/// chunks included, along a coast.
#[test]
fn a_generated_coast_never_flows() {
    let shipped = shipped_land(|_| {});
    let sea = shipped.settings.sea_level;
    // Chunk columns the shore crosses, spread over 19 km: wherever the settings put the coasts.
    let coasts: Vec<(i32, i32)> = (-300..300)
        .flat_map(|x| (-300..300).step_by(5).map(move |z| (x, z)))
        .filter(|&(x, z)| {
            let wet = |x: i32, z: i32| shipped.generator.estimate(x * 32, z * 32).surface < sea;
            wet(x, z) != wet(x + 1, z)
        })
        .step_by(37)
        .take(6)
        .collect();
    assert_eq!(coasts.len(), 6);
    let fluids: usize = coasts
        .into_iter()
        .map(|at| shipped.still(at, -1..=0).1)
        .sum();
    assert!(fluids > 1000, "{fluids}: too little sea to prove anything");
}

/// INV-33 on the shipped courses.
#[test]
fn a_generated_course_never_flows() {
    sweep_courses(&shipped_land(|_| {}));
}

/// Courses of another fluid than the sea's are at rest too, and end before it: a fluid that has
/// something to do beside another one would do it here.
#[test]
fn a_molten_course_never_flows_nor_meets_the_sea() {
    let shipped = packed_land(&format!("(courses: Some((fluid: Some({MOLTEN}))))"));
    sweep_courses(&shipped);
    // Up each mouth from the sea to the first column that holds the courses' own fluid.
    let courses = shipped.generator.courses().unwrap();
    let mouths: Vec<&Reach> = courses
        .reaches()
        .iter()
        .filter(|reach| reach.to.outlet && reach.from.level > reach.to.level)
        .collect();
    let mut met = 0;
    for reach in mouths.iter().step_by(mouths.len() / 24).take(24) {
        let along = |i: i32| {
            let between = |to: i32, from: i32| to + (from - to) * i / 32;
            (
                between(reach.to.x, reach.from.x),
                between(reach.to.z, reach.from.z),
            )
        };
        let last = (0..=32)
            .map(along)
            .find(|&(x, z)| shipped.generator.column(x, z).course);
        let Some((x, z)) = last else {
            continue;
        };
        let chunk = (x.div_euclid(32), z.div_euclid(32));
        let (world, _) = shipped.still(chunk, -1..=0);
        let fluid = |x, y, z| world.fluid(BlockPos::new(x, y, z)).unwrap();
        let kind = |held| shipped.registry.block_type(held);
        let (mut own, mut seas) = (0, 0);
        for i in 0..32 * 32 {
            let (x, z) = (chunk.0 * 32 + i % 32, chunk.1 * 32 + i / 32);
            let column = shipped.generator.column(x, z);
            seas += usize::from(!column.course && column.height < column.level);
            if !column.course {
                continue;
            }
            own += 1;
            for y in column.height + 1..=column.level.min(31) {
                let held = fluid(x, y, z);
                for (x, z) in [(x - 1, z), (x + 1, z), (x, z - 1), (x, z + 1)] {
                    let beside = fluid(x, y, z);
                    assert!(
                        beside == BlockId::AIR || kind(beside) == kind(held),
                        "({x}, {y}, {z}) touches another fluid"
                    );
                }
            }
        }
        met += usize::from(own > 0 && seas > 0);
    }
    assert!(met >= 4, "{met} chunks with both: nothing is proved");
}

/// Without a sea, nothing but its banks holds a course.
#[test]
fn a_molten_course_never_flows_without_a_sea() {
    sweep_courses(&packed_land(&format!(
        "(courses: Some((fluid: Some({MOLTEN}))), without: [sea])"
    )));
}

/// Dry beds: the shape of the courses, and no fluid over the sea.
#[test]
fn a_dry_bed_holds_nothing() {
    let wet = shipped_land(|_| {});
    let dry = packed_land("(courses: Some((fluid: Some(dry))))");
    let sea = wet.settings.sea_level;
    let courses = dry.generator.courses().unwrap();
    let mut beds = 0;
    for reach in courses
        .reaches()
        .iter()
        .step_by(courses.reaches().len() / 8)
    {
        let at = (
            (reach.from.x + reach.to.x) / 2,
            (reach.from.z + reach.to.z) / 2,
        );
        let (cx, cz) = (at.0.div_euclid(32), at.1.div_euclid(32));
        let columns = (0..1024).map(|i| (cx * 32 + i % 32, cz * 32 + i / 32));
        let columns: Vec<_> = columns
            .map(|(x, z)| (wet.generator.column(x, z), dry.generator.column(x, z)))
            .collect();
        let layer = columns.iter().map(|(_, dry)| dry.height).min().unwrap();
        dry.still((cx, cz), layer.div_euclid(32)..=layer.div_euclid(32) + 1);
        for (wet, dry) in columns {
            assert!(!dry.course && dry.level == sea);
            if wet.course && wet.level > sea {
                // As deep as under the fluid, but for the rocks that hold it.
                beds += usize::from(dry.height < wet.level);
            }
        }
    }
    assert!(beds > 500, "{beds} columns of beds");
}

/// The same land with a cliff twelve blocks high across every course: the shipped ones are too
/// gentle for more than ramps.
#[test]
fn a_generated_fall_never_flows() {
    let shipped = shipped_land(|settings| {
        let field = &settings.courses.as_ref().unwrap().level;
        let level = settings.fields.get_mut(field).unwrap();
        let cliff = [(-200.0, -200.0), (7.0, 7.0), (7.4, 19.0), (200.0, 212.0)];
        *level = game_content::worldgen::FieldNode::Spline {
            of: Box::new(level.clone()),
            points: cliff
                .map(|(x, y)| game_content::worldgen::SplinePoint { x, y })
                .to_vec(),
        };
    });
    let falling = sweep_courses(&shipped);
    assert!(falling > 20, "{falling} cells that fall");
}

/// Looks at the courses where they do the most: where they go down fast or gently, where two join
/// and where they reach the sea. Nothing in them has anything to do, nothing takes the place of
/// their fluid, and nothing opens their beds. How many cells of fluid fall.
fn sweep_courses(shipped: &Shipped) -> usize {
    let courses = shipped.generator.courses().unwrap();
    let reaches = courses.reaches();
    let drop = |reach: &Reach| (reach.from.level - reach.to.level) / LEVEL_PARTS;
    let mut ends = BTreeMap::new();
    for reach in reaches {
        *ends.entry(reach.to.node).or_insert(0) += 1;
    }
    let joins = |reach: &Reach| ends.get(&reach.to.node).is_some_and(|&there| there > 1);
    let kinds: [(&str, &dyn Fn(&Reach) -> bool); 4] = [
        ("rapids", &|reach| drop(reach) >= 6),
        ("ramps", &|reach| (2..6).contains(&drop(reach))),
        ("joins", &|reach| drop(reach) > 0 && joins(reach)),
        ("mouths", &|reach| reach.to.outlet && drop(reach) > 0),
    ];
    let mut falling = 0;
    for (kind, is) in kinds {
        let found: Vec<&Reach> = reaches.iter().filter(|reach| is(reach)).collect();
        // Four of them are looked at.
        assert!(found.len() >= 8, "{} {kind}", found.len());
        let (mut fluids, mut flowing) = (0, 0);
        for reach in found.iter().step_by(found.len() / 4).take(4) {
            // Its middle, where it steps, and its end, where it meets what is there.
            let middle = (
                (reach.from.x + reach.to.x) / 2,
                (reach.from.z + reach.to.z) / 2,
            );
            for at in [middle, (reach.to.x, reach.to.z)] {
                let seen = look(shipped, at);
                fluids += seen.fluids;
                flowing += seen.flowing;
                falling += seen.falling;
            }
        }
        assert!(fluids > 500, "{kind}: {fluids} cells of fluid");
        // Of another fluid than the sea's, a course ends before its last step.
        let ends = kind == "mouths" && {
            let held = shipped.settings.course_fluid();
            let sea = shipped.settings.sea.as_ref();
            sea.is_some_and(|sea| held != Some(sea.fluid.as_str()))
        };
        assert!(ends || flowing > 4, "{kind}: {flowing} cells that flow");
    }
    falling
}

/// Cells of fluid in a chunk column.
#[derive(Default)]
struct Seen {
    fluids: usize,
    flowing: usize,
    falling: usize,
}

/// Looks at the chunk column of `(x, z)`, whose courses must be at rest, whole, over their beds.
/// Empty when no course is in it: a bend may cut its corner outside the node's own.
fn look(shipped: &Shipped, (x, z): (i32, i32)) -> Seen {
    let (cx, cz) = (x.div_euclid(32), z.div_euclid(32));
    let columns: Vec<(i32, i32, game_worldgen::Column)> = (0..32 * 32)
        .map(|i| (cx * 32 + i % 32, cz * 32 + i / 32))
        .map(|(x, z)| (x, z, shipped.generator.column(x, z)))
        .filter(|(_, _, column)| column.course)
        .collect();
    let beds = columns.iter().map(|(_, _, column)| column.height).min();
    let tops = columns.iter().map(|(_, _, column)| column.level).max();
    let (Some(bed), Some(top)) = (beds, tops) else {
        return Seen::default();
    };
    let (world, fluids) = shipped.still((cx, cz), bed.div_euclid(32)..=top.div_euclid(32));
    let mut seen = Seen {
        fluids,
        ..Seen::default()
    };
    for (x, z, column) in columns {
        assert!(column.height < column.level, "({x}, {z}) {column:?}");
        for y in column.height + 1..=column.level {
            let held = world.fluid(BlockPos::new(x, y, z)).unwrap();
            let state = shipped.registry.fluid(held);
            assert!(state.is_some(), "({x}, {y}, {z}) {column:?}");
            let state = state.unwrap();
            seen.flowing += usize::from(!state.is_source());
            seen.falling += usize::from(state.falling);
        }
    }
    seen
}

/// What the courses come from is at rest too: the pools of every kind, in their middle, where
/// they let their course go and on the far side, those that stand alone, and the hollows, inside and along
/// their shores.
#[test]
fn what_a_course_springs_from_never_flows() {
    let shipped = shipped_land(|_| {});
    let courses = shipped.generator.courses().unwrap();
    let kinds = shipped.settings.courses.as_ref().unwrap().heads.len();
    assert!(kinds > 0);
    for kind in 0..kinds {
        let found: Vec<_> = courses.pools().iter().filter(|p| p.kind == kind).collect();
        assert!(found.len() >= 8, "{} pools of kind {kind}", found.len());
        let mut fluids = 0;
        for pool in found.iter().step_by(found.len() / 4).take(4) {
            let from = courses.reaches().iter().map(|reach| reach.from);
            let start = from
                .into_iter()
                .find(|stop| stop.node == pool.node)
                .unwrap();
            let across = (2 * pool.x - start.x, 2 * pool.z - start.z);
            for at in [(pool.x, pool.z), (start.x, start.z), across] {
                fluids += look(&shipped, at).fluids;
            }
        }
        assert!(fluids > 300, "kind {kind}: {fluids} cells of fluid");
    }
    let kinds = shipped.settings.courses.as_ref().unwrap().pools.len();
    for kind in 0..kinds {
        let found = courses.lone_pools().iter().filter(|p| p.kind == kind);
        let found: Vec<_> = found.collect();
        assert!(
            found.len() >= 8,
            "{} lone pools of kind {kind}",
            found.len()
        );
        let mut fluids = 0;
        for pool in found.iter().step_by(found.len() / 6).take(6) {
            fluids += look(&shipped, (pool.x, pool.z)).fluids;
        }
        assert!(fluids > 100, "lone kind {kind}: {fluids} cells of fluid");
    }
    let hollows = courses.hollows();
    assert!(hollows.len() >= 100, "{}", hollows.len());
    let mut fluids = 0;
    for hollow in hollows.iter().step_by(hollows.len() / 6).take(6) {
        fluids += look(&shipped, (hollow.x, hollow.z)).fluids;
        // Eastward to the shore.
        let shore = (hollow.x..hollow.x + 2000)
            .step_by(16)
            .find(|&x| !shipped.generator.column(x, hollow.z).course);
        fluids += shore.map_or(0, |x| look(&shipped, (x, hollow.z)).fluids);
    }
    assert!(fluids > 5000, "{fluids} cells of fluid in the hollows");
}
