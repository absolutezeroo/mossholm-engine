//! The shipped seas (step R5 of `docs/specs/worldgen.md`): each has its ground and its life, what
//! stands there stands (ADR 0038), nothing there can flow (INV-33), and the relief of their floor
//! leaves the land alone.

use std::collections::{BTreeMap, BTreeSet};

use game_content::worldgen::WorldgenSettings;
use game_voxel::{
    BlockId, BlockPos, BlockRegistry, Cell, ChunkPos, Face, LocalPos, TILE_SAMPLES,
    far::{TileKey, Under},
};
use game_worldgen::{FieldSampler, Generated, TilePath, WorldGenerator};

const SEED: u64 = 42;
/// The map read, from one side of the world to the other, one block column every `STEP`.
const EDGE: i32 = 30_000;
const STEP: i32 = 400;
/// Chunk columns looked at in each sea.
const PLACES: usize = 8;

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

/// The block columns of the map.
fn map() -> impl Iterator<Item = (i32, i32)> {
    let line = || (-EDGE..=EDGE).step_by(STEP as usize);
    line().flat_map(move |z| line().map(move |x| (x, z)))
}

impl World {
    fn name(&self, id: BlockId) -> &str {
        let name = self.registry.name(id).unwrap_or_default();
        name.trim_start_matches("mossholm_survival:")
    }

    /// Up to [`PLACES`] columns in the middle of each sea, spread over the map.
    fn places(&self) -> BTreeMap<String, Vec<(i32, i32)>> {
        let mut found: BTreeMap<String, Vec<(i32, i32)>> = BTreeMap::new();
        for (x, z) in map() {
            let biome = self.generator.estimate(x, z).biome;
            let name = self.generator.biome_name(biome).unwrap_or_default();
            if name.ends_with("_sea") || name.ends_with(":sea") {
                found.entry(name.to_owned()).or_default().push((x, z));
            }
        }
        for places in found.values_mut() {
            let every = places.len().div_ceil(PLACES);
            *places = places.iter().copied().step_by(every).collect();
        }
        found
    }
}

/// Generated chunks, read cell by cell.
struct Cells<'w> {
    world: &'w World,
    chunks: BTreeMap<ChunkPos, Generated>,
}

impl Cells<'_> {
    fn at(&mut self, pos: BlockPos) -> (BlockId, BlockId) {
        let (chunk, local) = pos.split();
        let generator = &self.world.generator;
        let generated = self
            .chunks
            .entry(chunk)
            .or_insert_with(|| generator.generate(chunk));
        let fluid = generated.fluids.as_ref();
        (
            generated.blocks.get(local),
            fluid.map_or(BlockId::AIR, |fluids| fluids.get(local)),
        )
    }
}

/// Every sea of the pack is on the map, and in each: its own blocks, none without its support, no
/// source beside a cell it would flow into.
#[test]
fn every_sea_has_its_life_and_it_stands_still() {
    let world = world();
    let registry = &world.registry;
    let expected: [(&str, &[&str]); 8] = [
        (
            "warm_sea",
            &[
                "sand",
                "seagrass",
                "tall_seagrass_upper",
                "*_coral_block",
                "*_coral",
                "*_coral_fan",
            ],
        ),
        ("sea", &["sand", "gravel", "seagrass", "kelp", "kelp_plant"]),
        ("cold_sea", &["gravel", "kelp", "kelp_plant"]),
        ("frozen_sea", &["gravel", "stone", "ice", "packed_ice"]),
        ("deep_warm_sea", &["mud"]),
        ("deep_sea", &["gravel", "sand"]),
        ("deep_cold_sea", &["stone", "gravel"]),
        ("deep_frozen_sea", &["stone", "ice", "packed_ice"]),
    ];
    let places = world.places();
    assert_eq!(places.len(), expected.len(), "{:?}", places.keys());
    for (sea, blocks) in expected {
        let mut cells = Cells {
            world: &world,
            chunks: BTreeMap::new(),
        };
        let mut seen = BTreeSet::new();
        for &(x, z) in &places[&format!("mossholm_survival:{sea}")] {
            let ground = world.generator.column(x, z).height;
            let lowest = BlockPos::new(x, ground, z).chunk().offset(0, -1, 0);
            for up in 0..=(1 - lowest.y) {
                let pos = lowest.offset(0, up, 0);
                for local in LocalPos::all() {
                    let at = pos.block(local);
                    let (block, fluid) = cells.at(at);
                    if let Some(need) = registry.required_support(block) {
                        let under = cells.at(need.face.neighbor(at)).0;
                        assert!(
                            registry.stands_on(block, under),
                            "{sea} {at:?}: {} on {}",
                            world.name(block),
                            world.name(under)
                        );
                    }
                    if fluid != BlockId::AIR {
                        assert!(registry.fits_fluid(Cell::single(block), fluid), "{at:?}");
                        for face in Face::ALL.into_iter().filter(|&face| face != Face::PosY) {
                            let (beside, wet) = cells.at(face.neighbor(at));
                            assert!(
                                wet != BlockId::AIR
                                    || !registry.fits_fluid(Cell::single(beside), fluid),
                                "{sea} {at:?} flows across {face:?}"
                            );
                        }
                    }
                    seen.insert(world.name(block).to_owned());
                }
            }
        }
        for block in blocks {
            let found = match block.strip_prefix('*') {
                // Three kinds of coral at least.
                Some(end) => seen.iter().filter(|name| name.ends_with(end)).count() >= 3,
                None => seen.contains(*block),
            };
            assert!(found, "{sea} has no {block}: {seen:?}");
        }
    }
}

/// The relief of the sea floor is nothing where the land is, and never lifts the floor out of the
/// sea; the seas have their rifts and their places, and magma where the field of the embers says.
#[test]
fn the_relief_of_the_sea_floor_stays_under_the_sea() {
    let world = world();
    let field = |name: &str| {
        FieldSampler::new(SEED, &world.settings, &format!("mossholm_survival:{name}"))
            .unwrap()
            .unwrap()
    };
    let (relief, base) = (field("sea_relief"), field("base_height"));
    let (embers, rift, site) = (field("embers"), field("rift"), field("is_site"));
    let magma = world
        .registry
        .id_of("mossholm_survival:magma_block")
        .unwrap();
    let (mut land, mut rifts, mut sites, mut deep, mut glowing) = (0, 0, 0, 0, 0);
    for (x, z) in map() {
        let (raised, ground) = (relief.at(x, z), base.at(x, z));
        if ground >= -3.0 {
            assert_eq!(raised, 0.0, "({x}, {z})");
            land += 1;
            continue;
        }
        assert!(
            raised <= 0.0 || ground + raised <= -2.9,
            "({x}, {z}) {ground} {raised}"
        );
        // The declared range of the height (`shape.height.range`) cuts nothing.
        assert!(ground + raised > -159.0, "({x}, {z}) {ground} {raised}");
        rifts += u32::from(rift.at(x, z) > 0.5);
        sites += u32::from(site.at(x, z) > 0.5);
        deep += u32::from(ground + raised < -80.0);
        if embers.at(x, z) > 0.05 && raised != 0.0 && glowing < 8 {
            let column = world.generator.column(x, z);
            let (chunk, local) = BlockPos::new(x, column.height, z).split();
            let top = world.generator.generate_chunk(chunk).get(local);
            assert_eq!(top, magma, "({x}, {z}): {}", world.name(top));
            glowing += 1;
        }
    }
    assert!(
        land > 5_000 && rifts > 40 && sites > 1_000,
        "{land} {rifts} {sites}"
    );
    assert!(deep > 500 && glowing > 2, "{deep} {glowing}");
}

/// From afar, a sea is its water and the ice that closes it, as near: no plant that reaches the
/// surface shows, and the leads are where they are.
#[test]
fn a_sea_looks_the_same_from_afar() {
    let world = world();
    let places = world.places();
    let id = |name: &str| world.registry.id_of(&format!("mossholm_survival:{name}"));
    let (ice, water) = (
        id("ice"),
        world.registry.resolve_name("mossholm_survival:water"),
    );
    let water = water.and_then(|name| world.registry.id_of(&name)).unwrap();
    for (sea, frozen) in [
        ("sea", false),
        ("cold_sea", false),
        ("frozen_sea", true),
        ("deep_frozen_sea", true),
    ] {
        let (mut seen, mut closed, mut stands) = (0, 0, 0);
        for &(x, z) in places[&format!("mossholm_survival:{sea}")].iter().take(3) {
            let key = TileKey::containing(1, x, z).unwrap();
            let exact = world.generator.surface_tile(key, TilePath::Exact);
            let estimated = world.generator.surface_tile(key, TilePath::Estimated);
            for (sx, sz) in (0..TILE_SAMPLES).flat_map(|z| (0..TILE_SAMPLES).map(move |x| (x, z))) {
                let (near, far) = (exact.get(sx, sz), estimated.get(sx, sz));
                // The land and what stands over the sea (icebergs) aside.
                let at = key.sample_column(sx, sz);
                let land = world.generator.column(at.0, at.1).height >= 0
                    || world.generator.estimate(at.0, at.1).surface >= 0;
                if land || near.height != 0 {
                    continue;
                }
                // Nor what the far view alone sees standing there: an edge the world pruned.
                if far.height > 0 {
                    stands += 1;
                    continue;
                }
                if near.block == water || Some(near.block) == ice {
                    assert_eq!(near, far, "{sea} {at:?}");
                    // Over what grows up to the surface too.
                    for tile in [&exact, &estimated] {
                        let told = tile.under(sx, sz) != Under::NOTHING;
                        assert_eq!(told, near.block == water, "{sea} {at:?}: its bottom");
                    }
                    seen += 1;
                    closed += u32::from(Some(near.block) == ice);
                } else {
                    let name = world.name(near.block);
                    assert!(
                        name.ends_with("_ice") || name.starts_with("mangrove"),
                        "{sea} {at:?}: {name}"
                    );
                }
            }
        }
        assert!(seen > 1_500, "{sea}: {seen}");
        assert!(stands * 20 < seen, "{sea}: {stands} of {seen}");
        assert_eq!(closed > seen / 2, frozen, "{sea}: {closed} of {seen}");
    }
}
