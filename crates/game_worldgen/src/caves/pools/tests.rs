//! The pools with the shipped pack, its decorations included: nothing flows, the fluids stay
//! apart, entrances keep clear, and they are not so rare that the sweeps prove nothing.

use std::collections::BTreeMap;

use game_content::worldgen::{FieldNode, WorldgenSettings};
use game_voxel::{BlockId, BlockPos, BlockRegistry, CHUNK_SIZE, Cell, ChunkPos, Face, LocalPos};

use crate::caves::places::held_in_chunk;
use crate::fields::Mask;
use crate::{Generated, WorldGenerator};

const SHIPPED: &str = include_str!("../../../../../content/mossholm_survival/world/worldgen.ron");

/// The shipped world of `seed`, without its pools when `dry`. Pools everywhere: a threshold low
/// enough for the sweeps to meet many, and many rims.
fn generator(seed: u64, dry: bool) -> (WorldGenerator, BlockRegistry) {
    let (settings, registry) = settings(dry);
    let generator = WorldGenerator::new(seed, &settings, &registry).unwrap();
    (generator, registry)
}

fn settings(dry: bool) -> (WorldgenSettings, BlockRegistry) {
    let registry = game_content::test_support::shipped_registry();
    let mut settings = game_content::worldgen::load_worldgen(SHIPPED, &registry).unwrap();
    // The pools alone: what the courses hold has its own tests.
    settings.courses = None;
    let caves = settings.caves.as_mut().unwrap();
    caves.region = None;
    if dry {
        caves.pools.clear();
    }
    for pool in &mut caves.pools {
        pool.threshold = 0.0;
        pool.noise.period = 64.0;
    }
    (settings, registry)
}

/// Every cell of fluid has only its own fluid or a cell that takes none on its sides and under
/// it, across chunk borders, from the world's floor to the surface.
#[test]
fn no_pool_can_flow() {
    let (generator, registry) = generator(42, false);
    let seen = still(&generator, &registry, |_| {});
    assert!(seen.values().all(|&cells| cells > 1_000), "{seen:?}");
}

/// The same where a field cuts the pools into patches: at its edge the rock holds them. None is past it.
#[test]
fn a_pool_told_where_stays_still() {
    let (mut settings, registry) = settings(false);
    let patches = FieldNode::Noise {
        salt: None,
        period: 80.0,
        octaves: 1,
        gain: 0.5,
        lacunarity: 2.0,
        fractal: Default::default(),
        basis: Default::default(),
        warp: None,
    };
    settings.fields.insert("t:patches".into(), patches);
    for pool in &mut settings.caves.as_mut().unwrap().pools {
        pool.mask = Some("t:patches".into());
    }
    let mask = Mask::new(42, &settings.field_graph().unwrap(), Some("t:patches"));
    let generator = WorldGenerator::new(42, &settings, &registry).unwrap();
    settings.caves.as_mut().unwrap().pools.clear();
    let dry = WorldGenerator::new(42, &settings, &registry).unwrap();
    let mut without: BTreeMap<ChunkPos, Generated> = BTreeMap::new();
    let mut pooled = 0;
    let seen = still(&generator, &registry, |pos| {
        let (chunk, local) = pos.split();
        let without = without.entry(chunk).or_insert_with(|| dry.generate(chunk));
        // The sea's own.
        if (without.fluids.as_ref()).is_some_and(|fluids| fluids.get(local) != BlockId::AIR) {
            return;
        }
        pooled += 1;
        let corner = chunk.block(LocalPos::default());
        let there = held_in_chunk(&mask, (corner.x, corner.z)).unwrap();
        let (x, z) = (pos.x - corner.x, pos.z - corner.z);
        assert!(there[(x + CHUNK_SIZE * z) as usize], "{pos:?}");
    });
    assert_eq!(seen.len(), 2, "both fluids: {seen:?}");
    assert!(pooled > 1_000, "{pooled}");
}

/// How many cells of each fluid there are in some chunk columns, none of which flows; `check` is given each.
fn still(
    generator: &WorldGenerator,
    registry: &BlockRegistry,
    mut check: impl FnMut(BlockPos),
) -> BTreeMap<BlockId, u32> {
    let mut chunks: BTreeMap<ChunkPos, Generated> = BTreeMap::new();
    let mut cell = |pos: BlockPos| {
        let (chunk, local) = pos.split();
        let generated = chunks
            .entry(chunk)
            .or_insert_with(|| generator.generate(chunk));
        let fluid = generated.fluids.as_ref();
        (
            generated.blocks.get(local),
            fluid.map_or(BlockId::AIR, |layer| layer.get(local)),
        )
    };
    let mut seen: BTreeMap<BlockId, u32> = BTreeMap::new();
    for (cx, cz) in [(0, 0), (-7, 3), (12, -9), (40, 41)] {
        for cy in -8..=0 {
            for local in LocalPos::all() {
                let pos = ChunkPos::new(cx, cy, cz).block(local);
                let (block, fluid) = cell(pos);
                if fluid == BlockId::AIR {
                    continue;
                }
                *seen.entry(fluid).or_default() += 1;
                check(pos);
                assert!(registry.fits_fluid(Cell::single(block), fluid), "{pos:?}");
                for face in Face::ALL.into_iter().filter(|&face| face != Face::PosY) {
                    let next = face.neighbor(pos);
                    let (block, beside) = cell(next);
                    assert!(
                        beside == fluid
                            || (beside == BlockId::AIR
                                && !registry.fits_fluid(Cell::single(block), fluid)),
                        "the fluid at {pos:?} flows into {next:?}"
                    );
                }
            }
        }
    }
    assert_eq!(seen.len(), 2, "both fluids: {seen:?}");
    seen
}

/// Pools only add fluid and keep rock: no cell is opened that was closed without them, but for
/// what grew on a floor or a ceiling they moved.
#[test]
fn pools_open_no_cave() {
    let ((wet, _), (dry, _)) = (generator(7, false), generator(7, true));
    let mut kept = 0;
    for cy in -7..=-1 {
        let pos = ChunkPos::new(3, cy, -5);
        // The raw field: before any decoration.
        let columns = wet.column_data(pos);
        let caves = wet.caves.as_ref().unwrap();
        let Some(chunk) = caves.chunk(pos, &columns, true, None, None) else {
            continue;
        };
        let origin = pos.block(LocalPos::default());
        let before = chunk.field(origin, true);
        let mut after = before.clone();
        let base = origin.y - chunk.reach;
        let pools = caves.pools.as_ref().unwrap();
        pools.fill(&mut after, (origin.x, origin.z), base, chunk.reach, None);
        for (before, after) in before.iter().zip(&after) {
            assert_eq!(after & !before, 0);
            kept += (before & !after).count_ones();
        }
        assert_eq!(dry.generate(pos).fluids, None);
    }
    assert!(kept > 0, "no rock kept: the test proves nothing");
}

/// An entrance crosses no pool, and some would have: the rule is not vacuous.
#[test]
fn entrances_keep_clear_of_pools() {
    let ((wet, _), (dry, _)) = (generator(42, false), generator(42, true));
    let pools = wet.caves.as_ref().unwrap().pools.as_ref().unwrap();
    let (mut kept, mut dropped) = (0, 0);
    for cz in -16..16 {
        for cx in -16..16 {
            let pos = ChunkPos::new(cx, 0, cz);
            let corner = pos.block(LocalPos::default());
            let Some(tube) = dry.entrance(pos) else {
                assert!(wet.entrance(pos).is_none());
                continue;
            };
            let meets = pools.meet(&tube, corner.x, corner.z);
            assert_eq!(wet.entrance(pos).is_none(), meets, "{pos:?}");
            if meets { dropped += 1 } else { kept += 1 }
        }
    }
    assert!(kept > 0 && dropped > 0, "{kept} kept, {dropped} dropped");
}
