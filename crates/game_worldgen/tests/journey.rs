//! What the water makes of the shipped land (`docs/specs/geography-2-journey-of-the-river.md`): rivers run in
//! valleys without a step, the places that follow them are on the map and where they should be, and what runs
//! through them stands still.

use std::collections::BTreeMap;

use game_content::worldgen::{
    CourseValue, FieldNode, FragmentSource, WorldgenSettings, merge_worldgen,
};
use game_voxel::{BlockId, BlockPos, BlockRegistry, LocalPos};
use game_worldgen::{FieldSampler, LEVEL_PARTS, Reach, WorldGenerator};

#[path = "support/still.rs"]
mod still;

use still::Cells;

const SEED: u64 = 42;
/// The map read, from the middle to each side, one block column every `STEP`.
const EDGE: i32 = 20_000;
const STEP: i32 = 200;

struct World {
    registry: BlockRegistry,
    settings: WorldgenSettings,
    generator: WorldGenerator,
}

/// The shipped world, `change` having moved its settings first.
#[expect(clippy::unwrap_used, reason = "test helper: the shipped pack loads")]
fn world_with(change: impl FnOnce(&mut WorldgenSettings)) -> World {
    let registry = game_content::test_support::shipped_registry();
    let mut settings = game_content::worldgen::load_worldgen(
        include_str!("../../../content/mossholm_survival/world/worldgen.ron"),
        &registry,
    )
    .unwrap();
    change(&mut settings);
    let fluids = game_content::test_support::shipped_fluids();
    let generator = WorldGenerator::with_fluids(SEED, &settings, &registry, &fluids).unwrap();
    World {
        registry,
        settings,
        generator,
    }
}

impl World {
    /// The place that holds a block column of the land, or its region.
    fn biome(&self, x: i32, z: i32) -> &str {
        let at = self.generator.estimate(x, z);
        &self.settings.biomes[usize::from(at.biome.0)].name
    }

    /// Reaches `width` blocks wide or more, no two of them within `apart` blocks.
    #[expect(clippy::unwrap_used, reason = "test helper: the shipped land has some")]
    fn reaches(&self, width: f32, apart: i32, most: usize) -> Vec<Reach> {
        let mut chosen: Vec<Reach> = Vec::new();
        for &reach in self.generator.courses().unwrap().reaches() {
            let near = |other: &Reach| {
                (other.from.x - reach.from.x).abs() < apart
                    && (other.from.z - reach.from.z).abs() < apart
            };
            if chosen.len() < most
                && reach.from.width >= width
                && !reach.to.outlet
                && !chosen.iter().any(near)
            {
                chosen.push(reach);
            }
        }
        chosen
    }
}

/// The land as it is, and as it would be if the water made nothing of it.
fn both() -> (World, World) {
    (
        world_with(|_| ()),
        world_with(|settings| {
            assert!(!settings.course_relief.is_empty());
            settings.course_relief.clear();
        }),
    )
}

/// The middle of a reach, and the way across it, one block long.
fn across(reach: &Reach) -> ((f32, f32), (f32, f32)) {
    let (from, to) = (&reach.from, &reach.to);
    let along = ((to.x - from.x) as f32, (to.z - from.z) as f32);
    let length = (along.0 * along.0 + along.1 * along.1).sqrt().max(1.0);
    let middle = ((from.x + to.x) as f32 / 2.0, (from.z + to.z) as f32 / 2.0);
    (middle, (-along.1 / length, along.0 / length))
}

/// From river to river over what parts them, no step that the land did not have: half way the nearest water
/// changes, and with it its height and its width.
#[test]
fn a_valley_has_no_step() {
    /// Blocks walked to each side of a river, and the highest step a slope has.
    const WALK: i32 = 700;
    const RISE: i32 = 6;
    let (made, plain) = both();
    let mut steps = Vec::new();
    let reaches = made.reaches(6.0, 900, 100);
    assert!(reaches.len() > 60, "{} rivers", reaches.len());
    for reach in &reaches {
        let ((x, z), (by_x, by_z)) = across(reach);
        let at = |away: i32| {
            let away = away as f32;
            ((x + by_x * away) as i32, (z + by_z * away) as i32)
        };
        let mut before = None;
        for away in -WALK..=WALK {
            let (x, z) = at(away);
            let (new, old) = (
                made.generator.estimate(x, z),
                plain.generator.estimate(x, z),
            );
            let here = (new.surface, old.surface);
            // The beds of the courses are their own.
            let bed = new.course_level.is_some() || old.course_level.is_some();
            if let Some((new, old)) = before
                && !bed
            {
                let (rise, was): (i32, i32) = (here.0 - new, here.1 - old);
                if rise.abs() > RISE.max(was.abs()) {
                    steps.push((x, z, rise, was));
                }
            }
            before = (!bed).then_some(here);
        }
    }
    assert!(steps.is_empty(), "{} steps: {steps:?}", steps.len());
}

/// Where the land stood high right beside a river, it has a floor now. Few places do: rivers go around the heights.
#[test]
fn a_river_has_its_valley() {
    /// Blocks from its middle: past its bank, on its floor.
    const ASIDE: [f32; 2] = [-60.0, 60.0];
    let (made, plain) = both();
    let (mut high, mut lowered, mut raised) = (0, 0, 0);
    for reach in made.reaches(9.0, 300, 2000) {
        let ((x, z), (by_x, by_z)) = across(&reach);
        let level = (reach.from.level + reach.to.level) / 2 / LEVEL_PARTS;
        for away in ASIDE {
            let (x, z) = ((x + by_x * away) as i32, (z + by_z * away) as i32);
            let (new, old) = (
                made.generator.estimate(x, z).surface,
                plain.generator.estimate(x, z).surface,
            );
            raised += usize::from(new > old);
            if old > level + 12 {
                high += 1;
                lowered += usize::from(new <= level + 12);
            }
        }
    }
    assert!(high >= 20, "{high} sides of a river are high");
    assert!(lowered * 10 >= high * 9, "{lowered} of {high}");
    assert_eq!(raised, 0, "a valley only takes away");
}

/// Each takes its share of the land, none takes it over.
#[test]
fn each_place_of_the_water_is_on_the_map() {
    let world = world_with(|_| ());
    let (mut found, mut land) = (BTreeMap::<&str, usize>::new(), 0);
    for z in (-EDGE..=EDGE).step_by(STEP as usize) {
        for x in (-EDGE..=EDGE).step_by(STEP as usize) {
            if world.generator.estimate(x, z).surface > world.settings.sea_level {
                land += 1;
                *found.entry(world.biome(x, z)).or_default() += 1;
            }
        }
    }
    // The ice and the water of a desert are small on purpose.
    for (place, least) in [
        ("flood_plain", 0.005),
        ("marsh", 0.005),
        ("bog", 0.005),
        ("glacier", 0.000_3),
        ("oasis", 0.000_2),
        ("hot_springs", 0.000_05),
        ("delta", 0.000_5),
    ] {
        let name = format!("mossholm_survival:{place}");
        let of = found.get(name.as_str()).copied().unwrap_or(0);
        let share = of as f32 / land as f32;
        assert!(
            (least..0.10).contains(&share),
            "{place}: {of} of {land}, {found:?}"
        );
    }
}

/// High and cold, a river begins in the ice: a pool on blue ice, and a glacier around it.
#[test]
fn rivers_begin_in_the_ice() {
    let world = world_with(|_| ());
    let heads = &world.settings.courses.as_ref().unwrap().heads;
    let kinds = game_content::worldgen::course_heads(heads);
    let ice = kinds
        .iter()
        .position(|kind| kind.name.ends_with(":ice_mouth"));
    let courses = world.generator.courses().unwrap();
    let mouths = courses.pools().iter().filter(|pool| Some(pool.kind) == ice);
    let (mut all, mut iced) = (0, 0);
    for pool in mouths {
        all += 1;
        // The rough lands that are neither peaks nor high woods have none.
        if world.biome(pool.x, pool.z) == "mossholm_survival:glacier" {
            iced += 1;
            let bed = world.generator.column(pool.x, pool.z);
            let bed = BlockPos::new(pool.x, bed.height, pool.z);
            let mut cells = Cells::of(&world.generator, &world.registry);
            let (block, _) = cells.at_rest(bed, "glacier");
            let name = world.registry.name(block).unwrap();
            assert_eq!(name, "mossholm_survival:blue_ice", "{pool:?}");
        }
    }
    assert!(all >= 8 && iced * 2 >= all, "{iced} in a glacier of {all}");
}

/// The large rivers end in arms, between which there is a delta, and no cell of them has anywhere to flow.
#[test]
fn large_rivers_end_in_deltas() {
    let world = world_with(|_| ());
    let courses = world.generator.courses().unwrap();
    let fans = courses.fans();
    assert!(fans.len() >= 5, "{} deltas", fans.len());
    let (mut inside, mut places) = (0, 0);
    for fan in fans {
        for arm in &fan.arms {
            // Half way: between two tongues of land, or on the bank of one.
            let (x, z) = arm.points[2];
            places += 1;
            inside += usize::from(world.biome(x, z).ends_with("delta"));
        }
    }
    // The cold and the dry lands have no delta of their own.
    assert!(inside * 2 >= places, "{inside} of {places}");
    for fan in fans.iter().step_by((fans.len() / 5).max(1)).take(5) {
        let mut cells = Cells::of(&world.generator, &world.registry);
        let parts = [(fan.x, fan.z), fan.arms[0].points[2], fan.arms[1].points[3]];
        let mut wet = 0;
        for (x, z) in parts {
            let chunk = BlockPos::new(x, world.settings.sea_level, z).chunk();
            for pos in (-1..=1).map(|up| chunk.offset(0, up, 0)) {
                for local in LocalPos::all() {
                    let (_, fluid) = cells.at_rest(pos.block(local), "delta");
                    wet += usize::from(fluid != BlockId::AIR);
                }
            }
        }
        assert!(wet > 300, "{wet} cells of water");
    }
}

/// The hot springs are in the country of ash alone, on a bed of its rock where magma glows, and nothing grows there.
#[test]
fn hot_springs_lie_in_the_ash_lands() {
    let world = world_with(|_| ());
    let pools = &world.settings.courses.as_ref().unwrap().pools;
    let kinds = game_content::worldgen::course_pools(pools);
    let index = kinds
        .iter()
        .position(|one| one.name.ends_with(":hot_spring"));
    let courses = world.generator.courses().unwrap();
    let springs = courses
        .lone_pools()
        .iter()
        .filter(|pool| Some(pool.kind) == index);
    let springs: Vec<_> = springs.collect();
    println!(
        "{} hot springs, the first at {:?}",
        springs.len(),
        springs.first()
    );
    let (mut magma, mut rock, mut crust, mut others) = (0, 0, 0, 0);
    for spring in &springs {
        let province = world.generator.province(spring.x, spring.z);
        assert_eq!(province, Some("mossholm_survival:ash_lands"), "{spring:?}");
    }
    for spring in springs.iter().take(12) {
        let level = spring.level.div_euclid(LEVEL_PARTS);
        let mut cells = Cells::of(&world.generator, &world.registry);
        for (dx, dz) in (-14..=14).flat_map(|dz| (-14..=14).map(move |dx| (dx, dz))) {
            let (x, z) = (spring.x + dx, spring.z + dz);
            if world.biome(x, z) != "mossholm_survival:hot_springs" {
                continue;
            }
            let top = world.generator.column(x, z).height;
            let (block, _) = cells.at_rest(BlockPos::new(x, top, z), "a hot spring");
            match world.registry.name(block) {
                Some("mossholm_survival:magma_block") => {
                    assert!(top <= level, "{spring:?}: dry magma at {x}, {z}");
                    magma += 1;
                }
                Some("mossholm_survival:tuff") => rock += 1,
                Some("mossholm_survival:calcite") => crust += 1,
                _ => others += 1,
            }
            // The ground is bare but for what leans over from beside, the water over it aside.
            let (over, _) = cells.at_rest(BlockPos::new(x, top + 1, z), "a hot spring");
            others += usize::from(over != BlockId::AIR);
        }
    }
    let found = format!("{magma} of magma, {rock} of tuff, {crust} of calcite, {others} others");
    assert!(magma > 20 && rock > 200 && crust > 200, "{found}");
    assert!(others * 50 < magma + rock + crust, "{found}");
}

/// The pools that no river feeds: each where its place is, the place around it, still water in it.
#[test]
fn lone_pools_have_their_places() {
    let world = world_with(|_| ());
    let pools = &world.settings.courses.as_ref().unwrap().pools;
    let kinds = game_content::worldgen::course_pools(pools);
    let courses = world.generator.courses().unwrap();
    for (kind, place) in [
        ("oasis", "oasis"),
        ("bog_pool", "bog"),
        ("hot_spring", "hot_springs"),
    ] {
        let index = kinds.iter().position(|one| one.name.ends_with(kind));
        let found = courses.lone_pools().iter();
        let found: Vec<_> = found.filter(|pool| Some(pool.kind) == index).collect();
        assert!(found.len() >= 10, "{kind}: {}", found.len());
        let name = format!("mossholm_survival:{place}");
        let around = |pool: &&&game_worldgen::Pool| {
            world.biome(pool.x + pool.radius as i32 + 6, pool.z) == name
        };
        let inside = found.iter().filter(around).count();
        assert!(
            inside * 10 >= found.len() * 7,
            "{kind}: {inside} of {}",
            found.len()
        );
        for pool in found.iter().step_by(found.len() / 4).take(4) {
            let mut cells = Cells::of(&world.generator, &world.registry);
            let level = pool.level.div_euclid(LEVEL_PARTS);
            let centre = BlockPos::new(pool.x, level, pool.z).chunk();
            let mut wet = 0;
            for pos in (-1..=1).map(|up| centre.offset(0, up, 0)) {
                for local in LocalPos::all() {
                    let (_, fluid) = cells.at_rest(pos.block(local), kind);
                    wet += usize::from(fluid != BlockId::AIR);
                }
            }
            assert!(wet > 20, "{pool:?}: {wet} cells of water");
        }
    }
}

/// What another pack says of the water (`content/examples_land`): its pools lie in its own region with its place
/// around them, and its mouth takes rivers that the game's leaves, which still has its own.
#[test]
fn another_pack_has_its_pools_its_place_and_its_mouth() {
    let world = world_with(|settings| {
        let source = |file, text| FragmentSource {
            pack: "examples_land",
            file,
            text,
        };
        let fragments = [
            source(
                "examples_land/world/worldgen/red_hills.ron",
                include_str!("../../../content/examples_land/world/worldgen/red_hills.ron"),
            ),
            source(
                "examples_land/world/worldgen/red_pools.ron",
                include_str!("../../../content/examples_land/world/worldgen/red_pools.ron"),
            ),
        ];
        let registry = game_content::test_support::shipped_registry();
        *settings = merge_worldgen(settings, &fragments, &registry).unwrap();
    });
    let settings = world.settings.courses.as_ref().unwrap();
    let courses = world.generator.courses().unwrap();

    let kinds = game_content::worldgen::course_pools(&settings.pools);
    let ours = kinds
        .iter()
        .position(|kind| kind.name == "examples_land:red_pool");
    let pools = courses.lone_pools().iter();
    let pools: Vec<_> = pools.filter(|pool| Some(pool.kind) == ours).collect();
    assert!(pools.len() >= 5, "{} pools", pools.len());
    let beside = pools.iter().filter(|pool| {
        let edge = pool.x + pool.radius as i32 + 6;
        world.biome(edge, pool.z) == "examples_land:waterside"
    });
    let beside = beside.count();
    assert!(
        beside * 10 >= pools.len() * 7,
        "{beside} of {}",
        pools.len()
    );

    let kinds = game_content::worldgen::course_mouths(&settings.mouths);
    let fans = |name: &str| {
        let fans = courses.fans().iter();
        fans.filter(|fan| kinds[fan.kind].name == name).count()
    };
    let (forks, deltas) = (fans("examples_land:fork"), fans("mossholm_survival:delta"));
    assert!(forks >= 3 && deltas >= 3, "{forks} forks, {deltas} deltas");
}

/// What the climate alone would not do: a marsh lies low, and beside the water.
#[test]
fn a_marsh_is_low_and_near_water() {
    let world = world_with(|settings| {
        for (name, value) in [
            ("test:distance", CourseValue::Distance),
            ("test:level", CourseValue::Level),
        ] {
            let fields = &mut settings.fields;
            fields.insert(name.to_owned(), FieldNode::Course(value));
        }
    });
    let field = |name: &str| FieldSampler::new(SEED, &world.settings, name).unwrap();
    let (distance, level) = (
        field("test:distance").unwrap(),
        field("test:level").unwrap(),
    );
    let mut marshes = 0;
    for z in (-EDGE..=EDGE).step_by(STEP as usize) {
        for x in (-EDGE..=EDGE).step_by(STEP as usize) {
            if world.biome(x, z) != "mossholm_survival:marsh" {
                continue;
            }
            marshes += 1;
            let over = world.generator.estimate(x, z).surface as f32 - level.at(x, z);
            assert!(distance.at(x, z) < 220.0, "{x}, {z}: {}", distance.at(x, z));
            assert!(over < 6.0, "{x}, {z}: {over} over the water");
        }
    }
    assert!(marshes > 50, "{marshes}");
}

/// In the places of the water too: no source of a course has a dry cell beside or under it, and all that grows
/// there, the reeds first, stands on what holds it.
#[test]
fn nothing_flows_by_the_water() {
    /// Rivers looked at in each place.
    const RIVERS: usize = 8;
    let world = world_with(|_| ());
    let reeds = |name: &str| name.contains(":reeds");
    let reaches = world.reaches(4.0, 300, usize::MAX);
    let (mut wet, mut grown) = (0, 0);
    for place in [
        "mossholm_survival:flood_plain",
        "mossholm_survival:marsh",
        "mossholm_survival:glacier",
    ] {
        let of_place: Vec<&Reach> = reaches
            .iter()
            .filter(|reach| {
                let ((x, z), _) = across(reach);
                world.biome(x as i32, z as i32) == place
            })
            .take(RIVERS)
            .collect();
        assert!(of_place.len() >= RIVERS / 2, "{place}: {}", of_place.len());
        for reach in of_place {
            let mut cells = Cells::of(&world.generator, &world.registry);
            let ((x, z), _) = across(reach);
            let level = ((reach.from.level + reach.to.level) / 2).div_euclid(LEVEL_PARTS);
            let centre = BlockPos::new(x as i32, level, z as i32).chunk();
            for pos in (-1..=1).map(|up| centre.offset(0, up, 0)) {
                for local in LocalPos::all() {
                    let (block, fluid) = cells.at_rest(pos.block(local), place);
                    wet += usize::from(fluid != BlockId::AIR);
                    grown += usize::from(world.registry.name(block).is_some_and(reeds));
                }
            }
        }
    }
    assert!(wet > 2_000, "{wet} cells of water");
    assert!(grown > 100, "{grown} cells of reeds");
}
