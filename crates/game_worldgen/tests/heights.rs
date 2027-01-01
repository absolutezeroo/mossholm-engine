//! The shipped heights (`docs/specs/geography.md`, delivery 1): every region of the land is somewhere, height
//! makes the cold, far climates hardly touch, and the rivers that run on the raised land stand still.

use game_content::worldgen::{BiomeSettings, FieldNode, WorldgenSettings};
use game_voxel::{BlockId, BlockPos, BlockRegistry, LocalPos};
use game_worldgen::{ColumnEstimate, FieldSampler, LEVEL_PARTS, Reach, WorldGenerator};

#[path = "support/still.rs"]
mod still;

use still::Cells;

const SEED: u64 = 42;
/// The map read, from the middle to each side, one block column every `STEP`.
const EDGE: i32 = 20_000;
const STEP: i32 = 400;
/// Columns on a side of it.
const SIDE: usize = (2 * EDGE / STEP + 1) as usize;

struct World {
    registry: BlockRegistry,
    settings: WorldgenSettings,
    generator: WorldGenerator,
}

fn world() -> World {
    world_with(|_| ())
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

/// The block columns of the map, row by row.
fn map() -> impl Iterator<Item = (i32, i32)> {
    let line = || (-EDGE..=EDGE).step_by(STEP as usize);
    line().flat_map(move |z| line().map(move |x| (x, z)))
}

impl World {
    /// Each column of the map, row by row; `None` under the sea.
    fn land(&self) -> Vec<Option<ColumnEstimate>> {
        map()
            .map(|(x, z)| self.generator.estimate(x, z))
            .map(|at| (at.surface > self.settings.sea_level).then_some(at))
            .collect()
    }

    #[expect(clippy::unwrap_used, reason = "test helper: the field is the pack's")]
    fn field(&self, name: &str) -> FieldSampler {
        let name = format!("mossholm_survival:{name}");
        let sampler = FieldSampler::new(SEED, &self.settings, &name);
        sampler.unwrap().unwrap()
    }

    fn biome(&self, at: &ColumnEstimate) -> &BiomeSettings {
        &self.settings.biomes[usize::from(at.biome.0)]
    }
}

#[test]
fn every_region_of_the_land_is_on_the_map() {
    let world = world();
    let land = world.land();
    // Those of the water are judged by `journey.rs`.
    let regions = world.settings.biomes.iter();
    for biome in regions.filter(|b| b.depth.is_none() && b.place.is_none()) {
        let columns = land.iter().flatten();
        let found = columns.filter(|at| world.biome(at).name == biome.name);
        assert!(found.count() > 0, "{} is nowhere", biome.name);
    }
}

/// Of the rough lands, the highest are colder than the lowest.
#[test]
fn height_makes_cold() {
    let world = world();
    let mut rough: Vec<(i32, f32)> = (world.land().iter().flatten())
        .filter(|at| at.climate.erosion < -0.5)
        .map(|at| (at.surface, at.climate.temperature))
        .collect();
    rough.sort_by_key(|&(surface, _)| surface);
    let quarter = rough.len() / 4;
    assert!(quarter > 50, "{} columns", rough.len());
    let mean = |of: &[(i32, f32)]| of.iter().map(|at| at.1).sum::<f32>() / of.len() as f32;
    let (low, high) = (
        mean(&rough[..quarter]),
        mean(&rough[rough.len() - quarter..]),
    );
    assert!(high < low - 0.15, "{low} low, {high} high");
}

/// Snow is not beside sand.
#[test]
fn far_climates_hardly_touch() {
    let world = world();
    let land = world.land();
    let (mut borders, mut far) = (0, 0);
    for (i, at) in land.iter().enumerate() {
        let across = (i % SIDE + 1 < SIDE).then_some(i + 1);
        for next in across.into_iter().chain([i + SIDE]) {
            let (Some(at), Some(Some(next))) = (at, land.get(next)) else {
                continue;
            };
            if at.biome == next.biome {
                continue;
            }
            let (one, other) = (world.biome(at), world.biome(next));
            let apart = |a: &BiomeSettings, b: &BiomeSettings| {
                a.is_named("#mossholm_survival:cold") && b.is_named("#mossholm_survival:hot")
            };
            borders += 1;
            far += usize::from(apart(one, other) || apart(other, one));
        }
    }
    assert!(borders > 1_000, "{borders}");
    assert!(far * 100 <= borders, "{far} of {borders}");
}

/// Raised with the land, the rivers run high and fall far at its foot: no source of them has a dry cell
/// beside or under it.
#[test]
fn rivers_of_the_heights_stand_still() {
    /// Reaches looked at of each kind, no two of one nearer than `APART` blocks.
    const REACHES: usize = 12;
    const APART: i32 = 2_000;
    let world = world();
    let courses = world.generator.courses().unwrap();
    let most = |of: &dyn Fn(&Reach) -> i32| {
        let mut reaches: Vec<Reach> = courses.reaches().to_vec();
        reaches.sort_by_cached_key(|reach| (-of(reach), reach.from.node));
        let mut chosen: Vec<Reach> = Vec::new();
        for reach in reaches {
            let near = |other: &Reach| {
                (other.from.x - reach.from.x).abs() < APART
                    && (other.from.z - reach.from.z).abs() < APART
            };
            if chosen.len() < REACHES && !chosen.iter().any(near) {
                chosen.push(reach);
            }
        }
        chosen
    };
    let uplift = world.field("uplift");
    let raised_by = |reach: &Reach| uplift.at(reach.from.x, reach.from.z);
    let highest = most(&|reach| reach.from.level);
    // Not the same: the middle of a wide land is as high, and no uplift made it so.
    let raised = most(&|reach| (raised_by(reach) * LEVEL_PARTS as f32) as i32);
    let falling = most(&|reach| reach.from.level - reach.to.level);
    let level = |parts: i32| parts.div_euclid(LEVEL_PARTS);
    let uplifts: Vec<f32> = raised.iter().map(raised_by).collect();
    // Not by how much: courses go round the crests, and few begin in the middle of a massif.
    assert!(
        uplifts.len() == REACHES && uplifts.iter().all(|&by| by > 0.0),
        "raised by {uplifts:?}"
    );
    for (place, reaches) in [("high", highest), ("raised", raised), ("falling", falling)] {
        let mut wet = 0;
        for reach in reaches {
            let mut cells = Cells::of(&world.generator, &world.registry);
            let (from, to) = (&reach.from, &reach.to);
            let middle = (
                (from.x + to.x) / 2,
                (from.level + to.level) / 2,
                (from.z + to.z) / 2,
            );
            for (x, parts, z) in [(from.x, from.level, from.z), middle] {
                let centre = BlockPos::new(x, level(parts), z).chunk();
                for pos in (-1..=1).map(|up| centre.offset(0, up, 0)) {
                    for local in LocalPos::all() {
                        let (_, fluid) = cells.at_rest(pos.block(local), place);
                        wet += usize::from(fluid != BlockId::AIR);
                    }
                }
            }
        }
        assert!(wet > 500, "{place}: {wet} cells of fluid");
    }
}

/// The dunes and the terraces are their region's: nothing of them is far outside it, and where it ends they are
/// hardly there, on either side.
#[test]
fn a_regions_relief_ends_at_its_border() {
    // Without the places: what water makes within a region is no border of it.
    let world = world_with(|settings| {
        let places = settings
            .biomes
            .iter()
            .filter_map(|biome| biome.place.as_ref());
        let masks: Vec<String> = places.map(|place| place.mask.clone()).collect();
        for mask in masks {
            settings.fields.insert(mask, FieldNode::Const(0.0));
        }
    });
    let land = world.land();
    let all = land.iter().flatten().count();
    for (region, heart, relief) in [
        ("core:desert", "desert_heart", "sand_waves"),
        ("core:savanna", "savanna_heart", "terraces"),
    ] {
        let (heart, relief) = (world.field(heart), world.field(relief));
        let inside = |x: i32, z: i32| {
            let at = world.generator.estimate(x, z);
            (at.surface > world.settings.sea_level).then(|| world.biome(&at).name == region)
        };
        let (mut outside, mut highest) = (0, 0.0_f32);
        let (mut borders, mut steps) = (0, Vec::new());
        for (x, z) in map() {
            let Some(here) = inside(x, z) else {
                continue;
            };
            outside += usize::from(!here && heart.at(x, z) > 0.05);
            highest = highest.max(relief.at(x, z));
            // To the next column of the map: halved until the border is between two blocks.
            if borders == 200 || inside(x + STEP, z).is_none_or(|there| there == here) {
                continue;
            }
            let (mut near, mut far) = (x, x + STEP);
            while far - near > 1 {
                let middle = near + (far - near) / 2;
                if inside(middle, z) == Some(here) {
                    near = middle;
                } else {
                    far = middle;
                }
            }
            borders += 1;
            let (one, other) = (relief.at(near, z), relief.at(far, z));
            if one.max(other) > 3.0 {
                steps.push((near, z, one, other));
            }
        }
        assert!(borders >= 50, "{region}: {borders} borders");
        assert!(highest > 6.0, "{region}: {highest} blocks at most");
        assert!(outside * 100 < all, "{region}: {outside} of {all}");
        assert!(steps.is_empty(), "{region}: {steps:?}");
    }
}

/// The bare patches of a wood take few of its trees.
#[test]
fn trees_keep_their_ground() {
    /// Chunk columns looked at in each wood.
    const PLACES: usize = 12;
    let patched = world();
    let plain = world_with(|settings| {
        let patches = [
            "mossholm_survival:birch_gravel",
            "mossholm_survival:needle_floor",
        ];
        let rules = &mut settings.surface;
        let before = rules.len();
        rules.retain(|rule| !patches.contains(&rule.name.as_str()));
        assert_eq!(rules.len() + patches.len(), before);
    });
    for (wood, patch) in [
        ("core:birch_forest", "gravel"),
        ("core:dark_forest", "podzol"),
    ] {
        let places: Vec<(i32, i32)> = map()
            .filter(|&(x, z)| {
                let at = patched.generator.estimate(x, z);
                patched.biome(&at).name == wood && at.surface > 35
            })
            .collect();
        assert!(places.len() >= PLACES, "{wood}: {} places", places.len());
        // The trunks that stand on the ground, and the patches.
        let count = |world: &World| {
            let (mut trunks, mut patches) = (0, 0);
            for &(x, z) in places.iter().step_by(places.len() / PLACES).take(PLACES) {
                let mut cells = Cells::of(&world.generator, &world.registry);
                let origin = BlockPos::new(x, 0, z).chunk().block(LocalPos::default());
                for (dx, dz) in (0..32).flat_map(|dz| (0..32).map(move |dx| (dx, dz))) {
                    let (x, z) = (origin.x + dx, origin.z + dz);
                    let ground = BlockPos::new(x, world.generator.column(x, z).height, z);
                    let mut name = |up| {
                        let at = BlockPos::new(ground.x, ground.y + up, ground.z);
                        let block = cells.at_rest(at, wood).0;
                        world.registry.name(block).unwrap_or_default()
                    };
                    trunks += usize::from(name(1).contains("_branch"));
                    patches += usize::from(name(0).ends_with(patch));
                }
            }
            (trunks, patches)
        };
        let ((trunks, patches), (all, _)) = (count(&patched), count(&plain));
        assert!(all > 50, "{wood}: {all} trees");
        // The patches take about a tenth of the ground, and birches do not stand on gravel.
        assert!(trunks * 10 >= all * 8, "{wood}: {trunks} of {all} trees");
        assert!(patches > 100, "{wood}: {patches} blocks of {patch}");
    }
}
