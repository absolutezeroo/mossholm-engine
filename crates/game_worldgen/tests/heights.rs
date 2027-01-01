//! The shipped heights (`docs/specs/geography.md`, delivery 1): every region of the land is somewhere, height
//! makes the cold, far climates hardly touch, and the rivers that run on the raised land stand still.

use game_content::worldgen::{BiomeSettings, WorldgenSettings};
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

#[expect(clippy::unwrap_used, reason = "test helper: the shipped pack loads")]
fn world() -> World {
    let registry = game_content::test_support::shipped_registry();
    let settings = game_content::worldgen::load_worldgen(
        include_str!("../../../content/mossholm_survival/world/worldgen.ron"),
        &registry,
    )
    .unwrap();
    let fluids = game_content::test_support::shipped_fluids();
    let generator = WorldGenerator::with_fluids(SEED, &settings, &registry, &fluids).unwrap();
    World {
        registry,
        settings,
        generator,
    }
}

impl World {
    /// Each column of the map, row by row; `None` under the sea.
    fn land(&self) -> Vec<Option<ColumnEstimate>> {
        let line = || (-EDGE..=EDGE).step_by(STEP as usize);
        line()
            .flat_map(|z| line().map(move |x| (x, z)))
            .map(|(x, z)| self.generator.estimate(x, z))
            .map(|at| (at.surface > self.settings.sea_level).then_some(at))
            .collect()
    }

    fn biome(&self, at: &ColumnEstimate) -> &BiomeSettings {
        &self.settings.biomes[usize::from(at.biome.0)]
    }
}

#[test]
fn every_region_of_the_land_is_on_the_map() {
    let world = world();
    let land = world.land();
    for biome in world.settings.biomes.iter().filter(|b| b.depth.is_none()) {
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
    /// Reaches looked at of each kind, no two nearer than `APART` blocks.
    const REACHES: usize = 12;
    const APART: i32 = 2_000;
    let world = world();
    let courses = world.generator.courses().unwrap();
    let most = |of: &dyn Fn(&Reach) -> i32| {
        let mut reaches: Vec<Reach> = courses.reaches().to_vec();
        reaches.sort_by_key(|reach| (-of(reach), reach.from.node));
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
    let highest = most(&|reach| reach.from.level);
    let falling = most(&|reach| reach.from.level - reach.to.level);
    let level = |parts: i32| parts.div_euclid(LEVEL_PARTS);
    let uplift = FieldSampler::new(SEED, &world.settings, "mossholm_survival:uplift")
        .unwrap()
        .unwrap();
    let raised = |reach: &&Reach| uplift.at(reach.from.x, reach.from.z) > 20.0;
    let raised = highest.iter().filter(raised).count();
    assert!(raised > REACHES / 2, "{raised} on the raised land");
    for (place, reaches) in [("high", highest), ("falling", falling)] {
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
