use std::collections::BTreeMap;

use game_content::WorldgenSettings;
use game_voxel::{BlockDef, BlockFlags, BlockPos, ChunkPos, ChunkStorage, LocalPos};

use super::*;
use crate::WorldGenerator;

const SEED: u64 = 42;

/// The anchors' columns read the way they were before forests step F1b: from the whole
/// `ColumnData` of their chunk column (`None` outside it panics: the anchors never read
/// there). The oracle draws trees through it, so the generator's lazy columns
/// (`Surface::column`, one block column alone) are checked against the chunk column's own.
struct WholeColumns<'a> {
    generator: &'a WorldGenerator,
    columns: std::sync::Arc<ColumnData>,
    origin: (i32, i32),
}

impl<'a> WholeColumns<'a> {
    fn new(generator: &'a WorldGenerator, cx: i32, cz: i32) -> Self {
        Self {
            generator,
            columns: generator.column_data(ChunkPos::new(cx, 0, cz)),
            origin: (cx * CHUNK_SIZE, cz * CHUNK_SIZE),
        }
    }
}

impl Surface for WholeColumns<'_> {
    fn biome(&self, x: i32, z: i32) -> Biome {
        self.column(x, z).biome
    }

    fn column(&self, x: i32, z: i32) -> Column {
        let (lx, lz) = (x - self.origin.0, z - self.origin.1);
        self.columns.columns[(lx + CHUNK_SIZE * lz) as usize]
    }

    fn surface_block(&self, column: &Column, x: i32, z: i32) -> BlockId {
        self.generator.surface_block(column, x, z)
    }

    fn breached(&self, x: i32, z: i32) -> bool {
        Surface::breached(self.generator, x, z)
    }
}

/// Dense oaks on the plains (a tree in every 8-block cell the slope allows), so crowns cross
/// chunk borders and overlap.
const DENSE_OAKS: &str = r#"
    features: (
        species: [
            (
                name: "test:oak",
                log: "mossholm_survival:oak_log",
                leaves: "mossholm_survival:oak_leaves",
                trunk: straight(height: (min: 4, max: 6)),
                crown: blob(radius: (min: 2, max: 3), height: (min: 3, max: 4), top: 1, skip: 0.4),
            ),
            (
                name: "test:tall",
                log: "mossholm_survival:oak_log",
                leaves: "mossholm_survival:oak_leaves",
                trunk: straight(height: (min: 8, max: 9)),
                crown: blob(radius: (min: 3, max: 4), height: (min: 4, max: 5), top: 0, skip: 0.0),
            ),
            (
                // Low and wide, on steep mountains: its leaves meet the slopes beside it.
                name: "test:bush",
                log: "mossholm_survival:oak_log",
                leaves: "mossholm_survival:oak_leaves",
                trunk: straight(height: (min: 2, max: 2)),
                crown: blob(radius: (min: 3, max: 4), height: (min: 1, max: 1), top: 0, skip: 0.0),
            ),
            (
                // A flat crown 20 to 24 blocks wide: from a mountain's edge it reaches far over
                // the lower chunk columns beside it.
                name: "test:wide",
                log: "mossholm_survival:oak_log",
                leaves: "mossholm_survival:oak_leaves",
                trunk: straight(height: (min: 2, max: 2)),
                crown: blob(radius: (min: 20, max: 24), height: (min: 1, max: 1), top: 0, skip: 0.0),
            ),
        ],
        placements: [
            (
                biome: "core:plains",
                salt: "test:plains_oaks",
                cell: 8,
                spread: 3,
                chance: 1.0,
                groves: None,
                max_slope: 2,
                soil: ["mossholm_survival:grass_block"],
                species: [(species: "test:oak", weight: 3), (species: "test:tall", weight: 1)],
            ),
            (
                biome: "core:mountains",
                salt: "test:mountain_bushes",
                cell: 4,
                spread: 1,
                chance: 1.0,
                groves: None,
                max_slope: 16,
                soil: ["mossholm_survival:stone"],
                species: [(species: "test:bush", weight: 3), (species: "test:tall", weight: 1)],
            ),
            (
                biome: "core:mountains",
                salt: "test:mountain_wide",
                cell: 16,
                spread: 7,
                chance: 1.0,
                groves: None,
                max_slope: 16,
                soil: ["mossholm_survival:stone"],
                species: [(species: "test:wide", weight: 1)],
            ),
        ],
    ),
"#;

/// The frozen settings with `section` added, the terrain lifted by `lift` blocks.
fn settings_with(section: &str, lift: f32) -> WorldgenSettings {
    let src = include_str!("../../tests/data/worldgen.ron");
    let end = src.rfind(')').unwrap();
    let mut settings =
        game_content::parse_worldgen(&format!("{}{section}{}", &src[..end], &src[end..])).unwrap();
    for point in &mut settings.splines.base_height.points {
        point.y += lift;
    }
    settings
}

const LOG: BlockId = BlockId(6);
const LEAVES: BlockId = BlockId(7);

/// The unit tests' blocks, then a log that hides its faces (a sky blocker) and leaves that do
/// not.
fn registry() -> BlockRegistry {
    let def = |name: &str, flags| BlockDef {
        name: name.to_owned(),
        flags,
        color: [0; 3],
    };
    let mut defs: Vec<_> = [
        "mossholm:air",
        "mossholm_survival:stone",
        "mossholm_survival:dirt",
        "mossholm_survival:grass_block",
        "mossholm_survival:sand",
        "mossholm_survival:bedrock",
    ]
    .iter()
    .map(|name| def(name, BlockFlags::SOLID))
    .collect();
    defs.push(def(
        "mossholm_survival:oak_log",
        BlockFlags::SOLID.union(BlockFlags::OPAQUE),
    ));
    defs.push(def("mossholm_survival:oak_leaves", BlockFlags::SOLID));
    BlockRegistry::new(defs).unwrap()
}

fn trees(capacity: usize) -> WorldGenerator {
    lifted_trees(0.0).with_column_cache(capacity)
}

fn lifted_trees(lift: f32) -> WorldGenerator {
    WorldGenerator::new(SEED, &settings_with(DENSE_OAKS, lift), &registry()).unwrap()
}

fn terrain() -> WorldGenerator {
    lifted_terrain(0.0)
}

fn lifted_terrain(lift: f32) -> WorldGenerator {
    WorldGenerator::new(SEED, &settings_with("", lift), &registry()).unwrap()
}

/// What a chunk must hold, computed the slow way: the terrain alone, then in each of its air
/// cells the largest key among the cells of every tree anchored in the 5×5 chunk columns
/// around it (wider than the 3×3 the generator reads: a tree reaching farther would show).
fn oracle(generator: &WorldGenerator, terrain: &WorldGenerator, pos: ChunkPos) -> ChunkStorage {
    let terrain = terrain.generate_chunk(pos);
    let features = generator.features.as_ref().unwrap();
    let mut best: BTreeMap<(i32, i32, i32), (u64, BlockId)> = BTreeMap::new();
    for cz in pos.z - 2..=pos.z + 2 {
        for cx in pos.x - 2..=pos.x + 2 {
            let whole = WholeColumns::new(generator, cx, cz);
            for tree in features.anchors(SEED, cx, cz, &whole).iter() {
                features.cells(tree, |x, y, z, key, _, block| {
                    if BlockPos::new(x, y, z).chunk() != pos {
                        return;
                    }
                    let entry = best.entry((x, y, z)).or_insert((0, BlockId::AIR));
                    if key > entry.0 {
                        *entry = (key, block);
                    }
                });
            }
        }
    }
    ChunkStorage::from_fn(|local| {
        let at = pos.block(local);
        match terrain.get(local) {
            BlockId::AIR => best
                .get(&(at.x, at.y, at.z))
                .map_or(BlockId::AIR, |&(_, b)| b),
            solid => solid,
        }
    })
}

/// Chunk columns around the origin (plains, a desert border), mountains (3, -9) and (3, -8),
/// and the layers trees grow in.
fn sample_chunks() -> Vec<ChunkPos> {
    let mut chunks = Vec::new();
    for (cx, cz) in [
        (0, 0),
        (-1, 0),
        (0, -1),
        (-1, -1),
        (1, 1),
        (2, -2),
        (3, -9),
        (3, -8),
    ] {
        for cy in -2..=3 {
            chunks.push(ChunkPos::new(cx, cy, cz));
        }
    }
    chunks
}

#[test]
fn an_oak_is_a_trunk_under_a_round_crown() {
    let generator = trees(16);
    let features = generator.features.as_ref().unwrap();
    let oak = Tree {
        x: 0,
        y: 10,
        z: 0,
        species: 1, // `test:tall`: no skipped leaf.
        trunk: 8,
        radius: 2,
        layers: 4,
        hash: 7,
    };
    let mut cells = BTreeMap::new();
    features.cells(&oak, |x, y, z, key, blocks_sky, block| {
        let previous = cells.insert((x, y, z), (key, block));
        // A cell drawn twice by one tree: the trunk inside its own crown, the log winning.
        if let Some((old, _)) = previous {
            cells.insert(
                (x, y, z),
                (old.max(key), if old > key { LOG } else { block }),
            );
        }
        assert_eq!(blocks_sky, block == LOG);
    });
    // The trunk: 8 logs from the anchor up.
    for y in 10..18 {
        assert_eq!(cells[&(0, y, 0)].1, LOG, "y {y}");
    }
    // The crown's top layer at the last log (top 0), one narrower: a 3×3 square.
    let layer = |y: i32| {
        let mut cells: Vec<_> = cells
            .iter()
            .filter(|&(&(_, cy, _), _)| cy == y)
            .map(|(&(x, _, z), _)| (x, z))
            .collect();
        cells.sort_unstable();
        cells
    };
    assert_eq!(layer(17).len(), 9);
    // The middle layers: a disk of radius 2, a 5×5 without its corners.
    for y in [16, 15] {
        let cells = layer(y);
        assert_eq!(cells.len(), 21, "y {y}");
        assert!(!cells.contains(&(2, 2)) && cells.contains(&(2, 1)), "y {y}");
    }
    // The bottom layer (a crown of 4): narrower again; nothing below it but the trunk.
    assert_eq!(layer(14).len(), 9);
    assert_eq!(layer(13), [(0, 0)]);
    assert!(cells.keys().all(|&(_, y, _)| (10..=17).contains(&y)));
}

/// The heart of the design: every chunk equals the slow oracle, on canopies crossing borders,
/// leaves meeting mountain slopes, and (the terrain lifted so the plains' tops sit just under
/// a chunk border) crowns rising into chunks above every terrain top: the 3×3 draw, the merge,
/// the paste into air only and the early exits, exact together.
#[test]
fn every_chunk_holds_exactly_the_trees_that_reach_it() {
    // The plains' surface is near y 2 to 8: lifted by 22, their trees rise past y 32.
    for lift in [0.0, 22.0] {
        let (generator, terrain) = (lifted_trees(lift), lifted_terrain(lift));
        let (mut logs, mut leaves, mut against_terrain) = (0, 0, 0);
        for pos in sample_chunks() {
            let chunk = generator.generate_chunk(pos);
            assert_eq!(
                chunk,
                oracle(&generator, &terrain, pos),
                "{pos:?} lifted {lift}"
            );
            let bare = terrain.generate_chunk(pos);
            for local in LocalPos::all() {
                match chunk.get(local) {
                    LOG => logs += 1,
                    LEAVES => leaves += 1,
                    _ => {}
                }
            }
            // Cells a tree reaches where the terrain is solid: kept as terrain.
            let features = generator.features.as_ref().unwrap();
            let view = generator.feature_view(pos).unwrap();
            for tree in view.trees.iter() {
                features.cells(tree, |x, y, z, _, _, _| {
                    let (chunk_of, local) = BlockPos::new(x, y, z).split();
                    if chunk_of == pos && bare.get(local) != BlockId::AIR {
                        against_terrain += 1;
                    }
                });
            }
        }
        assert!(logs > 100 && leaves > 1000, "{logs} logs, {leaves} leaves");
        assert!(
            against_terrain > 20,
            "{against_terrain} tree cells meet the terrain"
        );
    }
}

/// Some sampled tree rises into a chunk above every terrain top of its chunk column, which
/// only the view's own top lets the early exit see.
#[test]
fn a_crown_rises_into_a_chunk_above_the_terrain() {
    let generator = lifted_trees(22.0);
    let crowns_above = sample_chunks().into_iter().any(|pos| {
        let columns = generator.column_data(pos);
        let y_min = pos.block(LocalPos::default()).y;
        y_min > columns.highest
            && !matches!(
                generator.generate_chunk(pos),
                ChunkStorage::Uniform(BlockId::AIR)
            )
    });
    assert!(crowns_above);
}

/// The bytes never depend on the order chunks are generated in, nor on the caches: one
/// generator walks the chunks in order with large caches, another backwards with caches of a
/// single chunk column (every anchor and view recomputed).
#[test]
fn generation_order_and_caches_never_change_a_chunk() {
    let chunks = sample_chunks();
    let forward = trees(1024);
    let expected: Vec<_> = chunks
        .iter()
        .map(|&pos| forward.generate_chunk(pos))
        .collect();
    let backward = trees(1);
    for (pos, expected) in chunks.iter().zip(&expected).rev() {
        assert_eq!(&backward.generate_chunk(*pos), expected, "{pos:?}");
    }
}

/// The merge is a maximum: pasting the trees in reverse order gives the same chunk.
#[test]
fn the_order_trees_are_pasted_in_never_matters() {
    let generator = trees(1024);
    let features = generator.features.as_ref().unwrap();
    let mut crowded = 0;
    for pos in sample_chunks() {
        let view = generator.feature_view(pos).unwrap();
        let origin = pos.block(LocalPos::default());
        let paste = |trees: Box<[Tree]>| {
            let view = FeatureView {
                trees,
                tops: view.tops.clone(),
                sky_tops: view.sky_tops.clone(),
                lowest: view.lowest,
                highest: view.highest,
            };
            let mut blocks = vec![BlockId::AIR; game_voxel::CHUNK_VOLUME];
            features.paste(&view, origin.x, origin.y, origin.z, &mut blocks);
            blocks
        };
        let reversed: Box<[Tree]> = view.trees.iter().rev().copied().collect();
        assert_eq!(paste(view.trees.clone()), paste(reversed), "{pos:?}");
        crowded += usize::from(view.trees.len() > 4);
    }
    assert!(crowded > 0, "no chunk column with overlapping trees");
}

/// A tree stands on the placement's soil, at its column's top, on gentle ground, and never on
/// the shore band.
#[test]
fn trees_stand_on_their_soil_on_gentle_ground() {
    let generator = trees(1024);
    let features = generator.features.as_ref().unwrap();
    let mut seen = 0;
    for (cx, cz) in [
        (0, 0),
        (-1, 0),
        (0, -1),
        (-1, -1),
        (1, 1),
        (2, -2),
        (5, 3),
        (3, -9),
    ] {
        for tree in features.anchors(SEED, cx, cz, &generator).iter() {
            let column = generator.column(tree.x, tree.z);
            assert_eq!(tree.y, column.height + 1);
            assert!(column.height > generator.sea_level + 1, "{tree:?}");
            let block = |y: i32| {
                let (chunk, local) = BlockPos::new(tree.x, y, tree.z).split();
                generator.generate_chunk(chunk).get(local)
            };
            // On the mountains' stone, any slope; on the plains' grass, gentle.
            let (soil, slope) = if column.biome == Biome(2) {
                (BlockId(1), 16)
            } else {
                (BlockId(3), 2)
            };
            assert_eq!(block(tree.y - 1), soil, "{tree:?} stands on its soil");
            assert_eq!(block(tree.y), LOG, "{tree:?}");
            for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                let n = generator.column(tree.x + dx, tree.z + dz).height;
                assert!((n - column.height).abs() <= slope, "{tree:?}");
            }
            seen += 1;
        }
    }
    assert!(seen > 20, "{seen} trees");
}

/// The tops the server's sky reads: in each column, the highest generated sky blocker (the
/// terrain or a log; leaves let the sky through), and the highest block of any kind.
#[test]
fn tops_are_the_highest_generated_blocker_and_block() {
    let generator = trees(1024);
    let mut raised = 0;
    for (cx, cz) in [(0, 0), (-1, -1), (2, -2)] {
        let sky = generator.column_tops(cx, cz);
        let all = generator.feature_tops(cx, cz);
        for lz in 0..32 {
            for lx in 0..32 {
                let (x, z) = (cx * 32 + lx, cz * 32 + lz);
                let block = |y: i32| {
                    let (chunk, local) = BlockPos::new(x, y, z).split();
                    generator.generate_chunk(chunk).get(local)
                };
                let i = (lx + 32 * lz) as usize;
                let terrain = generator.column(x, z).height;
                assert!(sky[i] >= terrain && all[i] >= sky[i], "({x}, {z})");
                // Every block above `all` is air; `all` itself is not.
                assert_ne!(block(all[i]), BlockId::AIR, "({x}, {z})");
                assert!((all[i] + 1..all[i] + 20).all(|y| block(y) == BlockId::AIR));
                // Between the sky top and the top, only leaves and air.
                assert!(
                    (sky[i] + 1..=all[i]).all(|y| matches!(block(y), BlockId::AIR | LEAVES)),
                    "({x}, {z})"
                );
                if sky[i] > terrain {
                    assert_eq!(block(sky[i]), LOG, "({x}, {z})");
                    raised += 1;
                }
            }
        }
    }
    assert!(raised > 10, "{raised} columns raised by trunks");
}

/// The early exits never drop a tree: every uniform chunk they return is the full fill.
#[test]
fn early_exits_keep_every_tree() {
    let generator = trees(1024);
    for (cx, cz) in [(0, 0), (-1, -1), (2, -2)] {
        let columns = generator.column_data(ChunkPos::new(cx, 0, cz));
        let view = generator.feature_view(ChunkPos::new(cx, 0, cz));
        for cy in -6..6 {
            let pos = ChunkPos::new(cx, cy, cz);
            assert_eq!(
                generator.generate_chunk(pos),
                generator.fill_chunk(pos, &columns, view.as_deref(), None),
                "{pos:?}"
            );
        }
    }
}

/// Settings without placements resolve to no features: the generator is the terrain alone.
#[test]
fn species_without_a_placement_place_nothing() {
    let mut settings = settings_with(DENSE_OAKS, 0.0);
    settings.features.placements.clear();
    let generator = WorldGenerator::new(SEED, &settings, &registry()).unwrap();
    assert!(generator.features.is_none());
    for pos in sample_chunks() {
        assert_eq!(generator.generate_chunk(pos), terrain().generate_chunk(pos));
    }
}

/// A tree that would reach past the world's ceiling is refused when the generator is built,
/// where the same terrain without trees is accepted.
#[test]
fn trees_past_the_ceiling_are_refused() {
    let mut settings = settings_with(DENSE_OAKS, 0.0);
    // The frozen terrain reaches y 146 at most; lift it to 5 below the ceiling, where the
    // tallest tree (anchor + 8) would pass it.
    for point in &mut settings.splines.base_height.points {
        point.y += (game_voxel::WORLD_MAX_Y - 5 - 146) as f32;
    }
    assert!(matches!(
        WorldGenerator::new(SEED, &settings, &registry()),
        Err(WorldGenError::OutOfWorld { .. })
    ));
    settings.features = game_content::FeatureSettings::default();
    assert!(WorldGenerator::new(SEED, &settings, &registry()).is_ok());
}

#[test]
fn a_unit_is_below_one_and_a_pick_within_its_span() {
    assert_eq!(unit(0), 0.0);
    assert!(unit(u64::MAX) < 1.0);
    let span = Span { min: 4, max: 6 };
    let picks: Vec<_> = (0..64).map(|v| pick(span, v)).collect();
    assert!(picks.iter().all(|p| (4..=6).contains(p)));
    assert!((4..=6).all(|v| picks.contains(&v)));
    assert_eq!(pick(Span { min: 3, max: 3 }, u64::MAX), 3);
}

/// Review of T5: a tree anchored on a high neighbouring chunk column reaches over this one far
/// above this one's own terrain. The per-column air exit must see it (the 3×3 tops, not this
/// column's alone): on mountain cliffs, every chunk equals its full fill, and some of them hold
/// leaves above every terrain top of their own chunk column.
#[test]
fn a_crown_from_a_higher_neighbour_column_is_never_cut() {
    let generator = trees(1024);
    let above = 1 + generator.features.as_ref().unwrap().up;
    let mut over_a_lower_column = 0;
    // Found by a scan of the 81 × 81 chunk columns around the origin (seed 42): a lower chunk
    // column beside a higher one whose trees' crowns pass a chunk border above its own tops.
    for (cx, cz) in [(-15, -40), (-27, -39), (-26, -38), (17, -40)] {
        let columns = generator.column_data(ChunkPos::new(cx, 0, cz));
        let view = generator.feature_view(ChunkPos::new(cx, 0, cz));
        for cy in -1..=5 {
            let pos = ChunkPos::new(cx, cy, cz);
            let chunk = generator.generate_chunk(pos);
            assert_eq!(
                chunk,
                generator.fill_chunk(pos, &columns, view.as_deref(), None),
                "{pos:?}"
            );
            let y_min = pos.block(LocalPos::default()).y;
            if y_min > columns.highest + above && chunk != ChunkStorage::Uniform(BlockId::AIR) {
                over_a_lower_column += 1;
            }
        }
    }
    assert!(
        over_a_lower_column > 0,
        "no crown over a lower chunk column"
    );
}
