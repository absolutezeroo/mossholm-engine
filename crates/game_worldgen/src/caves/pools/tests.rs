//! The pools with the shipped pack, its decorations included: nothing flows, the fluids stay
//! apart, entrances keep clear, and they are not so rare that the sweeps prove nothing.

use std::collections::BTreeMap;

use game_content::worldgen::{
    CaveCover, FieldNode, Span, VeinFloor, VeinHeights, VeinHollow, VeinRadius, VeinSettings,
    VeinShare, WorldgenSettings,
};
use game_voxel::shape::ALL_FACES;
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

/// Tells every pool to be in patches of some eighty blocks (`t:patches`).
fn in_patches(settings: &mut WorldgenSettings) {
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
}

/// The same where a field cuts the pools into patches: at its edge the rock holds them. None is past it.
#[test]
fn a_pool_told_where_stays_still() {
    let (mut settings, registry) = settings(false);
    in_patches(&mut settings);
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

/// A hollow in every cube of 16 blocks, in every rock: small ones, or they pass what a pack may cost.
fn hollows() -> VeinSettings {
    let rocks = ["stone", "granite", "diorite", "andesite", "calcite", "tuff"];
    VeinSettings {
        salt: "t:hollows".into(),
        block: "mossholm_survival:amethyst_block".into(),
        into: rocks
            .map(|rock| format!("mossholm_survival:{rock}"))
            .to_vec(),
        cell: 16,
        chance: 1.0,
        heights: VeinHeights::Level(vec![VeinShare { at: 0, share: 1.0 }]),
        length: Span { min: 0, max: 4 },
        radius: VeinRadius { min: 3.0, max: 5.0 },
        taper: 0.6,
        rise: 1.0,
        y_scale: 1.0,
        fill: 1.0,
        shells: Vec::new(),
        hollow: Some(VeinHollow {
            lining: 1.0,
            floor: None,
        }),
        region: None,
        mask: None,
        biomes: Vec::new(),
    }
}

/// Hollows by the hundred in the rock around the pools and under the sea: nothing runs into one, and what hangs or stands
/// in the caves keeps what it holds to.
#[test]
fn no_hollow_lets_anything_run_nor_fall() {
    let (mut settings, registry) = settings(false);
    let plain = WorldGenerator::new(42, &settings, &registry).unwrap();
    settings.veins = vec![hollows()];
    let generator = WorldGenerator::new(42, &settings, &registry).unwrap();
    let seen = still(&generator, &registry, |_| {});
    assert_eq!(seen.len(), 2, "both fluids: {seen:?}");
    let (mut opened, mut beside_a_cave) = (0, 0);
    for (cx, cz) in [(0, 0), (-7, 3), (12, -9), (40, 41)] {
        let (old, new) = (stack(&plain, cx, cz), stack(&generator, cx, cz));
        let layer = (CHUNK_SIZE * CHUNK_SIZE) as usize;
        for i in layer..old.len() - layer {
            if old[i] == BlockId::AIR || new[i] != BlockId::AIR {
                continue;
            }
            opened += 1;
            for near in [i - layer, i + layer] {
                // Was there nothing, or a cave's plant or spike, there would be a wall here.
                assert!(
                    registry.occluded_faces(old[near]) == ALL_FACES,
                    "{:?}",
                    registry.name(old[near])
                );
            }
            let x = i % CHUNK_SIZE as usize;
            beside_a_cave += usize::from(x > 0 && old[i - 1] == BlockId::AIR);
        }
    }
    assert!(
        opened > 1_000 && beside_a_cave > 0,
        "{opened} opened, {beside_a_cave} beside a cave"
    );
}

/// Across the chunks' borders too: what stands in a hollow is never over a cave, whether the caves have biomes or not,
/// and no hollow is right under what lies on a cave's floor, which may fall.
#[test]
fn what_stands_by_a_hollow_has_its_ground() {
    let (mut settings, registry) = settings(false);
    let caves = settings.caves.as_mut().unwrap();
    caves.pools.clear();
    let mut covered = settings.clone();
    for biome in &mut covered.caves.as_mut().unwrap().biomes {
        biome.floor = Some(CaveCover {
            block: "mossholm_survival:gravel".into(),
            patches: None,
        });
    }
    settings.caves.as_mut().unwrap().biomes.clear();
    let id = |name: &str| registry.id_of(name).unwrap();
    let (bud, gravel) = (
        id("mossholm_survival:crystal_bud[stage=3]"),
        id("mossholm_survival:gravel"),
    );
    let (mut stood, mut lay) = (0, 0);
    for mut settings in [settings, covered] {
        let plain = WorldGenerator::new(42, &settings, &registry).unwrap();
        let mut hollow = hollows();
        hollow.hollow.as_mut().unwrap().floor = Some(VeinFloor {
            block: "mossholm_survival:crystal_bud[stage=3]".into(),
            chance: 1.0,
        });
        settings.veins = vec![hollow];
        let generator = WorldGenerator::new(42, &settings, &registry).unwrap();
        for (cx, cz) in [(0, 0), (-7, 3), (12, -9), (40, 41)] {
            let (old, new) = (stack(&plain, cx, cz), stack(&generator, cx, cz));
            let layer = (CHUNK_SIZE * CHUNK_SIZE) as usize;
            for i in layer..new.len() {
                let under = new[i - layer];
                if new[i] == bud {
                    stood += 1;
                    let holds = registry.stands_on(bud, under);
                    assert!(holds, "a crystal on {:?}", registry.name(under));
                }
                if new[i] == gravel && old[i - layer] != BlockId::AIR {
                    lay += 1;
                    assert!(
                        under != BlockId::AIR && under != bud,
                        "gravel over a hollow"
                    );
                }
            }
        }
    }
    assert!(stood > 1_000 && lay > 1_000, "{stood} stood, {lay} lay");
}

/// The blocks of ten chunks one over the other, by layer, from the lowest up.
fn stack(generator: &WorldGenerator, cx: i32, cz: i32) -> Vec<BlockId> {
    let chunks = (-8..=1).map(|cy| generator.generate_chunk(ChunkPos::new(cx, cy, cz)));
    chunks
        .flat_map(|chunk| LocalPos::all().map(move |at| chunk.get(at)))
        .collect()
}

/// A pool takes away the hollows it would meet, and only where it is told to be: none of a land where it is not. Where
/// patches of them are, nothing runs into what is left.
#[test]
fn a_pool_told_elsewhere_leaves_the_hollows() {
    let (mut settings, registry) = settings(false);
    settings.veins = vec![hollows()];
    let mut nowhere = settings.clone();
    nowhere
        .fields
        .insert("t:nowhere".into(), FieldNode::Const(-1.0));
    for pool in &mut nowhere.caves.as_mut().unwrap().pools {
        pool.mask = Some("t:nowhere".into());
    }
    let mut dry = nowhere.clone();
    dry.caves.as_mut().unwrap().pools.clear();
    let of = |settings: &WorldgenSettings| WorldGenerator::new(42, settings, &registry).unwrap();
    let (nowhere, dry) = (of(&nowhere), of(&dry));
    for (cx, cy, cz) in [(0, -3, 0), (-7, -1, 3), (12, -5, -9), (40, 0, 41)] {
        let pos = ChunkPos::new(cx, cy, cz);
        let same = nowhere.generate_chunk(pos) == dry.generate_chunk(pos);
        assert!(same, "{pos:?}");
    }
    in_patches(&mut settings);
    let seen = still(&of(&settings), &registry, |_| {});
    assert_eq!(seen.len(), 2, "both fluids: {seen:?}");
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
