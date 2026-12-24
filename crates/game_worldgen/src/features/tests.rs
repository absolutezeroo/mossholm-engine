use std::collections::{BTreeMap, BTreeSet};

use game_content::{GrowthKit, RootKit, WorldgenSettings, encode_program, grow_program};
use game_voxel::{
    BlockDef, BlockFlags, BlockPos, BlockTypeDef, Branching, ChunkPos, ChunkStorage, Face,
    LocalPos, PropertyDef, Shape as VoxelShape, StateShapes, branch_boxes,
};

use super::shapes::{NEIGHBOURS, Within, ceil_sqrt, turned};
use super::*;
use crate::WorldGenerator;
use crate::column::{Column, ColumnData};

const SEED: u64 = 42;

/// The anchors' columns read the way they were before forests step F1b: from the whole
/// `ColumnData` of their chunk column (`None` outside it panics: the anchors never read
/// there). The oracle draws features through it, so the generator's lazy columns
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
        // Any column (a dithered lookup may leave the chunk column): its climate's biome, as
        // its whole column's.
        self.generator.estimate(x, z).biome
    }

    fn climate(&self, x: i32, z: i32) -> crate::climate::Climate {
        self.generator.estimate(x, z).climate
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

/// A library of `count` programs grown by `kit`, as `worldgen.ron` writes it.
fn library(kit: GrowthKit, seed: u64, count: u64) -> String {
    let programs: Vec<String> = (0..count)
        .map(|i| {
            format!(
                "{:?}",
                encode_program(&grow_program(&kit, seed * 100 + i)).unwrap()
            )
        })
        .collect();
    format!("[[{}]]", programs.join(", "))
}

const KIT: GrowthKit = GrowthKit {
    signals: 50,
    energy: 16,
    up: 50,
    side: 40,
    follow: 160,
    fork: 4,
    lowest_side: 3,
    reach: 3,
    height: 9,
    narrow: false,
    roots: None,
};

/// Dense features (one in every 8-block cell the slope allows) so stems and covers cross chunk
/// borders, touch and yield: grown oaks on the plains; on steep mountains a low bush and a
/// cross whose arms reach 10 blocks, the farthest a stem may, its cover 1 more, the most it may
/// then.
fn dense_section() -> String {
    let tall = GrowthKit {
        signals: 80,
        energy: 20,
        reach: 5,
        height: 12,
        ..KIT
    };
    format!(
        r#"
    features: (
        programs: {{
            "test:oak": {oak},
            "test:tall": {tall},
            "test:bush": [["u[e][w][n][s]"]],
            "test:wide": [["uu[eeeeeeeeee][wwwwwwwwww][nnnnnnnnnn][ssssssssss]"]],
            "test:thick": {tall},
        }},
        kinds: [
            (name: "test:oak", programs: "test:oak", stem: "test:branch", taper: 3, limb_radius: 7,
             cover: Some((block: "test:leaves", around: 2, radius: 2, height: 1, skip: 0.4))),
            (name: "test:tall", programs: "test:tall", stem: "test:branch", taper: 3, limb_radius: 6,
             cover: Some((block: "test:leaves", around: 3, radius: 3, height: 1, skip: 0.3))),
            (name: "test:bush", programs: "test:bush", stem: "test:branch", taper: 1, limb_radius: 7,
             cover: Some((block: "test:leaves", around: 8, radius: 3, height: 0, skip: 0.0))),
            (name: "test:wide", programs: "test:wide", stem: "test:branch", taper: 1, limb_radius: 7,
             cover: Some((block: "test:leaves", around: 8, radius: 1, height: 0, skip: 0.35))),
            // A thick stem: its cells of area 120 or more take their 2×2 column.
            (name: "test:thick", programs: "test:thick", stem: "test:branch", taper: 3, limb_radius: 7,
             cover: Some((block: "test:leaves", around: 2, radius: 2, height: 1, skip: 0.3)), widen: Some(120)),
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
                ground: ["mossholm_survival:grass_block"],
                kinds: [(kind: "test:oak", weight: 3), (kind: "test:tall", weight: 1), (kind: "test:thick", weight: 2)],
            ),
            (
                biome: "core:mountains",
                salt: "test:mountain_bushes",
                cell: 4,
                spread: 1,
                chance: 1.0,
                groves: None,
                max_slope: 16,
                ground: ["mossholm_survival:stone"],
                kinds: [(kind: "test:bush", weight: 1)],
            ),
            (
                biome: "core:mountains",
                salt: "test:mountain_wide",
                cell: 16,
                spread: 7,
                chance: 1.0,
                groves: None,
                max_slope: 16,
                ground: ["mossholm_survival:stone"],
                kinds: [(kind: "test:wide", weight: 1)],
            ),
        ],
    ),
"#,
        oak = library(KIT, 1, 6),
        tall = library(tall, 2, 4),
    )
}

/// The frozen settings with `section` added, the terrain lifted by `lift` blocks.
fn settings_with(section: &str, lift: f32) -> WorldgenSettings {
    let src = include_str!("../../tests/data/worldgen.ron");
    let end = src.rfind(')').unwrap();
    let mut settings =
        game_content::parse_worldgen(&format!("{}{section}{}", &src[..end], &src[end..])).unwrap();
    for point in crate::tests::base_points(&mut settings) {
        point.y += lift;
    }
    settings
}

/// The stem of radius `r` (1 to 8).
const fn branch(r: u16) -> BlockId {
    BlockId(5 + r)
}
const LEAVES: BlockId = BlockId(14);

/// The unit tests' blocks, then `test:branch`, a branching type of radius 1 to 8 (only radius
/// 8 hides its faces: a sky blocker), and leaves, which do not.
fn registry() -> BlockRegistry {
    let def = |name: &str, flags| BlockDef {
        name: name.to_owned(),
        flags,
        color: [0; 3],
    };
    let plain = [
        "mossholm:air",
        "mossholm_survival:stone",
        "mossholm_survival:dirt",
        "mossholm_survival:grass_block",
        "mossholm_survival:sand",
        "mossholm_survival:bedrock",
    ];
    let mut defs: Vec<_> = plain
        .iter()
        .map(|name| def(name, BlockFlags::SOLID.union(BlockFlags::OPAQUE)))
        .collect();
    defs[0] = def("mossholm:air", BlockFlags::default());
    for r in 1..=8u8 {
        let flags = if r == 8 {
            BlockFlags::SOLID.union(BlockFlags::OPAQUE)
        } else {
            BlockFlags::SOLID
        };
        defs.push(def(&format!("test:branch[radius={r}]"), flags));
    }
    defs.push(def("test:leaves", BlockFlags::SOLID));
    let typed = |name: &str| BlockTypeDef {
        name: name.to_owned(),
        ..BlockTypeDef::default()
    };
    let core = |r: u8| {
        let selection = VoxelShape::selection(branch_boxes(r, [0; 6], 1)).unwrap();
        let collision = VoxelShape::collision(branch_boxes(r, [0; 6], 3)).unwrap_or_default();
        StateShapes {
            support: Face::ALL.map(|face| collision.face_support(face)),
            occludes: if r == 8 { 0b11_1111 } else { 0 },
            collision,
            selection,
            needs: None,
        }
    };
    let mut types: Vec<_> = plain.iter().map(|name| typed(name)).collect();
    types.push(BlockTypeDef {
        name: "test:branch".to_owned(),
        properties: vec![PropertyDef {
            name: "radius".to_owned(),
            values: (1..=8).map(|r: u8| r.to_string()).collect(),
        }],
        default: vec![7],
        shapes: (1..=8).map(core).collect(),
        branching: Some(Branching {
            radii: (1..=8).collect(),
            solid_from: 3,
        }),
        ..BlockTypeDef::default()
    });
    types.push(typed("test:leaves"));
    BlockRegistry::with_types(defs, types).unwrap()
}

fn trees(capacity: usize) -> WorldGenerator {
    lifted_trees(0.0).with_column_cache(capacity)
}

fn lifted_trees(lift: f32) -> WorldGenerator {
    WorldGenerator::new(SEED, &settings_with(&dense_section(), lift), &registry()).unwrap()
}

fn terrain() -> WorldGenerator {
    lifted_terrain(0.0)
}

fn lifted_terrain(lift: f32) -> WorldGenerator {
    WorldGenerator::new(SEED, &settings_with("", lift), &registry()).unwrap()
}

/// Whether `block` is a stem cell.
fn is_stem(block: BlockId) -> bool {
    (branch(1).0..=branch(8).0).contains(&block.0)
}

/// Every feature anchored in the `(2r + 1)²` chunk columns around `(cx, cz)`, drawn the slow
/// way: each one pruned against the raw stems of every feature anchored in the `(2r + 3)²`
/// chunk columns around (wider than the generator's 3×3: a feature it could not see would
/// show), by a plain scan.
fn oracle_shapes(generator: &WorldGenerator, cx: i32, cz: i32, r: i32) -> Vec<Shape> {
    let features = generator.features.as_ref().unwrap();
    let anchors = |reach: i32| {
        let mut all = Vec::new();
        for z in cz - reach..=cz + reach {
            for x in cx - reach..=cx + reach {
                let whole = WholeColumns::new(generator, x, z);
                all.extend(features.anchors(SEED, x, z, &whole).iter().copied());
            }
        }
        all
    };
    // Every raw stem cell of the wider area, with the features taking it.
    let mut taken: BTreeMap<[i32; 3], Vec<Anchor>> = BTreeMap::new();
    for tree in anchors(r + 1) {
        for at in features.raw_stem(&tree) {
            taken.entry(at).or_default().push(tree);
        }
    }
    anchors(r)
        .iter()
        .filter_map(|tree| {
            let raw = features.program_cells(tree);
            let higher = |at: [i32; 3]| {
                taken
                    .get(&at)?
                    .iter()
                    .filter(|other| *other != tree)
                    .map(Anchor::priority)
                    .max()
            };
            features.shape(tree, &raw, higher)
        })
        .collect()
}

/// What a chunk must hold, computed the slow way: the terrain alone, then in each of its air
/// cells the largest key among the cells of every feature of [`oracle_shapes`] around it.
fn oracle(
    generator: &WorldGenerator,
    terrain: &WorldGenerator,
    pos: ChunkPos,
    shapes: &[Shape],
) -> ChunkStorage {
    let terrain = terrain.generate_chunk(pos);
    let features = generator.features.as_ref().unwrap();
    let mut best: BTreeMap<(i32, i32, i32), (u64, BlockId)> = BTreeMap::new();
    for shape in shapes {
        features.cells_reference(shape, |x, y, z, key, block| {
            if BlockPos::new(x, y, z).chunk() != pos {
                return;
            }
            if shape.rooted && y <= generator.column(x, z).height {
                return;
            }
            let entry = best.entry((x, y, z)).or_insert((0, BlockId::AIR));
            if key > entry.0 {
                *entry = (key, block);
            }
        });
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
/// and the layers features grow in.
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
/// A feature drawn alone: its program's cells turned, each radius from the pipe model (its
/// taper plus its children's areas, rounded-up square root), a sideways cell at most its
/// limb radius and never thicker than its parent; its cover only around thin cells.
#[test]
fn a_feature_is_its_program_thickened_and_covered() {
    let generator = trees(16);
    let features = generator.features.as_ref().unwrap();
    // `test:wide` (kind 3): two up, then four arms of ten. Taper 1: an arm's tip is 1, its
    // base sqrt(10) rounded up, 4; the cell they leave holds 41 (sqrt: 7), the origin 42 (7).
    let wide = Anchor {
        x: 0,
        y: 10,
        z: 0,
        kind: 3,
        class: 0,
        program: 0,
        turns: 1,
        reach: 11,
        hash: 7,
    };
    let raw = features.program_cells(&wide);
    let shape = features.shape(&wide, &raw, |_| None).unwrap();
    let radius: BTreeMap<[i32; 3], u8> = shape.stem.iter().copied().collect();
    assert_eq!(radius.len(), 43);
    assert_eq!(radius[&[0, 10, 0]], 7);
    assert_eq!(radius[&[0, 12, 0]], 7);
    for arm in [[1, 0], [-1, 0], [0, 1], [0, -1]] {
        let at = |n: i32| [arm[0] * n, 12, arm[1] * n];
        assert_eq!(radius[&at(1)], 4, "{arm:?}");
        assert_eq!(radius[&at(10)], 1, "{arm:?}");
        // Thinner toward the tip, never thicker than the cell before.
        assert!((1..10).all(|n| radius[&at(n)] >= radius[&at(n + 1)]));
    }
    // Turned a quarter: the first arm (east) now points north.
    assert_eq!(raw[3], [0, 12, -1]);
    // Its cover (around 8: every cell, radius 1, one layer) never above its top stem layer.
    let mut covered = BTreeSet::new();
    features.cells(&shape, Within::ALL, |x, y, z, _, blocks_sky, block| {
        if block == LEAVES {
            assert!(!blocks_sky);
            covered.insert((x, y, z));
        } else {
            assert_eq!(blocks_sky, block == branch(8), "{block:?}");
        }
    });
    assert!(covered.iter().all(|&(_, y, _)| (10..=12).contains(&y)));
    assert!(covered.contains(&(11, 12, 0)) && !covered.contains(&(12, 12, 0)));
    // A higher feature's raw stem beside an arm's fourth cell drops it and what lies beyond.
    let blocked = [0, 12, -4];
    let shape = features
        .shape(&wide, &raw, |at| {
            (at == [1, 12, -4]).then_some((u64::MAX, 0, 0))
        })
        .unwrap();
    let kept: BTreeSet<[i32; 3]> = shape.stem.iter().map(|&(at, _)| at).collect();
    assert!(!kept.contains(&blocked) && !kept.contains(&[0, 12, -10]));
    assert!(kept.contains(&[0, 12, -3]) && kept.contains(&[0, 12, 10]));
    // A lower one changes nothing.
    let shape = features
        .shape(&wide, &raw, |at| (at == [1, 12, -4]).then_some((0, 0, 0)))
        .unwrap();
    assert_eq!(shape.stem.len(), 43);
}

/// The heart of the design: every chunk equals the slow oracle (features drawn from the 5×5
/// chunk columns around, each yielding against the raw stems of the 7×7), on stems crossing
/// borders, features yielding to each other, covers meeting mountain slopes, and (the terrain
/// lifted so the plains' tops sit just under a chunk border) features rising into chunks above
/// every terrain top: the 3×3 draw, the pruning, the merge, the paste into air only and the
/// early exits, exact together.
#[test]
fn every_chunk_holds_exactly_the_features_that_reach_it() {
    // The plains' surface is near y 2 to 8: lifted by 22, their features rise past y 32.
    for lift in [0.0, 22.0] {
        let (generator, terrain) = (lifted_trees(lift), lifted_terrain(lift));
        let (mut stems, mut leaves) = (0, 0);
        // The oracle's features, drawn once per chunk column.
        let mut shapes: BTreeMap<(i32, i32), Vec<Shape>> = BTreeMap::new();
        for pos in sample_chunks() {
            let chunk = generator.generate_chunk(pos);
            let around = shapes
                .entry((pos.x, pos.z))
                .or_insert_with(|| oracle_shapes(&generator, pos.x, pos.z, 2));
            assert_eq!(
                chunk,
                oracle(&generator, &terrain, pos, around),
                "{pos:?} lifted {lift}"
            );
            for local in LocalPos::all() {
                match chunk.get(local) {
                    block if is_stem(block) => stems += 1,
                    LEAVES => leaves += 1,
                    _ => {}
                }
            }
        }
        assert!(
            stems > 100 && leaves > 1000,
            "{stems} stem cells, {leaves} leaves"
        );
    }
}

/// A cover stamped by differences along the stem (`Cover::steps`) and clipped to a box writes
/// exactly the cells the whole discs write, each with its key, for every feature of a region,
/// whole and inside each chunk it reaches.
#[test]
fn a_cover_stamped_by_differences_writes_what_the_whole_discs_write() {
    let generator = trees(64);
    let features = generator.features.as_ref().unwrap();
    let shapes = oracle_shapes(&generator, 0, 0, 2);
    assert!(shapes.len() > 20, "{} features", shapes.len());
    for shape in &shapes {
        let mut reference: BTreeMap<(i32, i32, i32), (u64, BlockId)> = BTreeMap::new();
        features.cells_reference(shape, |x, y, z, key, block| {
            let entry = reference.entry((x, y, z)).or_insert((0, BlockId::AIR));
            if key > entry.0 {
                *entry = (key, block);
            }
        });
        let drawn = |within: Within| {
            let mut cells: BTreeMap<(i32, i32, i32), (u64, BlockId)> = BTreeMap::new();
            features.cells(shape, within, |x, y, z, key, _, block| {
                let entry = cells.entry((x, y, z)).or_insert((0, BlockId::AIR));
                if key > entry.0 {
                    *entry = (key, block);
                }
            });
            cells
        };
        assert_eq!(drawn(Within::ALL), reference, "{:?}", shape.anchor);
        let chunks: BTreeSet<ChunkPos> = reference
            .keys()
            .map(|&(x, y, z)| BlockPos::new(x, y, z).chunk())
            .collect();
        for pos in chunks {
            let origin = BlockPos::new(pos.x * 32, pos.y * 32, pos.z * 32);
            let inside: BTreeMap<_, _> = reference
                .iter()
                .filter(|&(&(x, y, z), _)| BlockPos::new(x, y, z).chunk() == pos)
                .map(|(&cell, &value)| (cell, value))
                .collect();
            assert_eq!(
                drawn(Within::chunk(origin.x, origin.y, origin.z)),
                inside,
                "{:?} in {pos:?}",
                shape.anchor
            );
        }
    }
}

/// Features yield to each other: no stem cell of one touches or takes a stem cell of another
/// (the topology invariant between features), across chunk borders, while some did yield.
#[test]
fn no_two_features_touch() {
    let generator = trees(1024);
    let shapes = oracle_shapes(&generator, 0, -4, 3);
    let mut owner: BTreeMap<[i32; 3], (u64, i32, i32)> = BTreeMap::new();
    for shape in &shapes {
        for &(at, _) in shape.stem.iter() {
            // A 2×2 column may fall on a cell of its own stem: one feature, never two.
            let previous = owner.insert(at, shape.anchor.priority());
            assert!(
                previous.is_none_or(|p| p == shape.anchor.priority()),
                "{at:?} taken twice"
            );
        }
    }
    let mut pruned = 0;
    for shape in &shapes {
        let features = generator.features.as_ref().unwrap();
        let kept: BTreeSet<[i32; 3]> = shape.stem.iter().map(|&(at, _)| at).collect();
        pruned += features
            .program_cells(&shape.anchor)
            .iter()
            .filter(|at| !kept.contains(*at))
            .count();
        for &(at, _) in shape.stem.iter() {
            for d in NEIGHBOURS {
                let next = [at[0] + d[0], at[1] + d[1], at[2] + d[2]];
                if let Some(&other) = owner.get(&next) {
                    assert_eq!(
                        other,
                        shape.anchor.priority(),
                        "{at:?} touches another feature"
                    );
                }
            }
        }
    }
    assert!(pruned > 0, "no feature yielded");
}

/// Some sampled feature rises into a chunk above every terrain top of its chunk column, which
/// only the view's own top lets the early exit see.
#[test]
fn a_feature_rises_into_a_chunk_above_the_terrain() {
    let generator = lifted_trees(22.0);
    let above = sample_chunks().into_iter().any(|pos| {
        let columns = generator.column_data(pos);
        let y_min = pos.block(LocalPos::default()).y;
        y_min > columns.highest
            && !matches!(
                generator.generate_chunk(pos),
                ChunkStorage::Uniform(BlockId::AIR)
            )
    });
    assert!(above);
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

/// The merge is a maximum: pasting the features in reverse order gives the same chunk.
#[test]
fn the_order_features_are_pasted_in_never_matters() {
    let generator = trees(1024);
    let features = generator.features.as_ref().unwrap();
    let mut crowded = 0;
    for pos in sample_chunks() {
        let view = generator.feature_view(pos).unwrap();
        let origin = pos.block(LocalPos::default());
        let paste = |shapes: Box<[Shape]>| {
            let view = FeatureView {
                shapes,
                ground: view.ground.clone(),
                filled: view.filled.clone(),
                tops: view.tops.clone(),
                sky_tops: view.sky_tops.clone(),
                lowest: view.lowest,
                highest: view.highest,
            };
            let mut blocks = vec![BlockId::AIR; game_voxel::CHUNK_VOLUME];
            features.paste(&view, origin.x, origin.y, origin.z, &mut blocks);
            blocks
        };
        let reversed: Box<[Shape]> = view.shapes.iter().rev().cloned().collect();
        assert_eq!(paste(view.shapes.clone()), paste(reversed), "{pos:?}");
        crowded += usize::from(view.shapes.len() > 4);
    }
    assert!(crowded > 0, "no chunk column with overlapping features");
}

/// A feature stands on the placement's ground, at its column's top, on gentle ground, and
/// never on the shore band; its stem starts at its anchor unless it yielded there.
#[test]
fn features_stand_on_their_ground_on_gentle_slopes() {
    let generator = trees(1024);
    let features = generator.features.as_ref().unwrap();
    let (mut seen, mut stems) = (0, 0);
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
            let (ground, slope) = if column.biome == Biome(2) {
                (BlockId(1), 16)
            } else {
                (BlockId(3), 2)
            };
            assert_eq!(block(tree.y - 1), ground, "{tree:?} stands on its ground");
            stems += usize::from(is_stem(block(tree.y)));
            for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                let n = generator.column(tree.x + dx, tree.z + dz).height;
                assert!((n - column.height).abs() <= slope, "{tree:?}");
            }
            seen += 1;
        }
    }
    assert!(
        seen > 20 && stems * 2 > seen,
        "{seen} features, {stems} with a stem"
    );
}

/// The tops the server's sky reads: in each column, the highest generated sky blocker (the
/// terrain or a stem cell of radius 8; thinner stems and covers let the sky through), and the
/// highest block of any kind.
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
                // Between the sky top and the top, nothing that blocks the sky.
                assert!(
                    (sky[i] + 1..=all[i])
                        .all(|y| block(y) != branch(8) && !matches!(block(y), BlockId(1..=5))),
                    "({x}, {z})"
                );
                if sky[i] > terrain {
                    assert_eq!(block(sky[i]), branch(8), "({x}, {z})");
                    raised += 1;
                }
            }
        }
    }
    assert!(raised > 10, "{raised} columns raised by full stems");
}

/// The early exits never drop a feature: every uniform chunk they return is the full fill.
#[test]
fn early_exits_keep_every_feature() {
    let generator = trees(1024);
    for (cx, cz) in [(0, 0), (-1, -1), (2, -2)] {
        let columns = generator.column_data(ChunkPos::new(cx, 0, cz));
        let view = generator.feature_view(ChunkPos::new(cx, 0, cz));
        for cy in -6..6 {
            let pos = ChunkPos::new(cx, cy, cz);
            assert_eq!(
                generator.generate_chunk(pos),
                generator
                    .fill_chunk(pos, &columns, view.as_deref(), None)
                    .blocks,
                "{pos:?}"
            );
        }
    }
}

/// Settings without placements resolve to no features: the generator is the terrain alone.
#[test]
fn kinds_without_a_placement_place_nothing() {
    let mut settings = settings_with(&dense_section(), 0.0);
    settings.features.placements.clear();
    let generator = WorldGenerator::new(SEED, &settings, &registry()).unwrap();
    assert!(generator.features.is_none());
    for pos in sample_chunks() {
        assert_eq!(generator.generate_chunk(pos), terrain().generate_chunk(pos));
    }
}

/// A feature that would reach past the world's ceiling is refused when the generator is
/// built, where the same terrain without features is accepted.
#[test]
fn features_past_the_ceiling_are_refused() {
    let mut settings = settings_with(&dense_section(), 0.0);
    // The frozen terrain reaches y 146 at most; lift it to 5 below the ceiling, where the
    // tallest feature (anchor + 12) would pass it.
    for point in crate::tests::base_points(&mut settings) {
        point.y += (game_voxel::WORLD_MAX_Y - 5 - 146) as f32;
    }
    let Err(WorldGenError::Invalid(errors)) = WorldGenerator::new(SEED, &settings, &registry())
    else {
        panic!("features past the ceiling were taken");
    };
    assert!(
        matches!(errors[..], [ContentError::LandOutOfWorld { .. }]),
        "{errors:?}"
    );
    settings.features = game_content::FeatureSettings::default();
    assert!(WorldGenerator::new(SEED, &settings, &registry()).is_ok());
}

#[test]
fn a_unit_is_below_one_and_a_root_rounds_up() {
    assert_eq!(unit(0), 0.0);
    assert!(unit(u64::MAX) < 1.0);
    assert_eq!(
        (0..=10).map(ceil_sqrt).collect::<Vec<_>>(),
        [0, 1, 2, 2, 2, 3, 3, 3, 3, 3, 4]
    );
    assert_eq!(
        ceil_sqrt(u64::from(u32::MAX) * u64::from(u32::MAX)),
        u64::from(u32::MAX)
    );
    // A quarter turn counter-clockwise from above: north to west, west to south.
    assert_eq!(turned([0, 3, -1], 1), [-1, 3, 0]);
    assert_eq!(turned([-1, 3, 0], 1), [0, 3, 1]);
    assert_eq!(turned([2, 1, 5], 4), [2, 1, 5]);
}

/// Review of T5: a feature anchored on a high neighbouring chunk column reaches over this one
/// far above this one's own terrain. The per-column air exit must see it (the 3×3 tops, not
/// this column's alone): on mountain cliffs, every chunk equals its full fill.
#[test]
fn a_feature_from_a_higher_neighbour_column_is_never_cut() {
    let generator = trees(1024);
    for (cx, cz) in [
        (-15, -40),
        (-27, -39),
        (-26, -38),
        (17, -40),
        (3, -9),
        (3, -8),
    ] {
        let columns = generator.column_data(ChunkPos::new(cx, 0, cz));
        let view = generator.feature_view(ChunkPos::new(cx, 0, cz));
        for cy in -1..=5 {
            let pos = ChunkPos::new(cx, cy, cz);
            assert_eq!(
                generator.generate_chunk(pos),
                generator
                    .fill_chunk(pos, &columns, view.as_deref(), None)
                    .blocks,
                "{pos:?}"
            );
        }
    }
}

/// A thick stem (forests stage F3): its cells of area `widen` or more take the 2×2 column they
/// start, at radius 8, unless a higher feature's raw stem would touch it; a lower one changes
/// nothing.
#[test]
fn a_thick_stem_takes_its_two_by_two_column() {
    let generator = trees(16);
    let features = generator.features.as_ref().unwrap();
    let thick = Anchor {
        x: 0,
        y: 10,
        z: 0,
        kind: 4,
        class: 0,
        program: 0,
        turns: 0,
        reach: 14,
        hash: 7,
    };
    let cells = features.program_cells(&thick);
    let drawn = |higher: &dyn Fn([i32; 3]) -> Option<(u64, i32, i32)>| {
        let shape = features.shape(&thick, &cells, higher).unwrap();
        shape
            .stem
            .iter()
            .copied()
            .collect::<BTreeMap<[i32; 3], u8>>()
    };
    let free = drawn(&|_| None);
    for at in [[0, 10, 0], [1, 10, 0], [0, 10, 1], [1, 10, 1]] {
        assert_eq!(free.get(&at), Some(&8), "{at:?}");
    }
    // A higher stem beside the column's south-east cell: the base stays one wide.
    let blocked = drawn(&|at| (at == [2, 10, 1]).then_some((u64::MAX, 0, 0)));
    assert!(!blocked.contains_key(&[1, 10, 1]) && blocked.contains_key(&[0, 10, 0]));
    // The raw stem holds the column wherever the unpruned stem could widen.
    let raw: BTreeSet<[i32; 3]> = features.raw_stem(&thick).into_iter().collect();
    assert!(raw.contains(&[1, 10, 1]));
}

/// Every 2×2 column of a region is whole in the generated world, each of its four cells a full
/// stem whatever chunk holds it, unless the terrain holds it (a feature writes only into air). (The grid keeps every anchor a block from its cell's sides,
/// so a stem's base never sits at x or z 31 of a chunk: its column stays in its chunk column.)
#[test]
fn every_thick_stem_is_whole_in_the_world() {
    let (generator, bare) = (trees(1024), terrain());
    let shapes = oracle_shapes(&generator, 0, 0, 2);
    let mut columns = 0;
    for shape in &shapes {
        let full: BTreeSet<[i32; 3]> = shape
            .stem
            .iter()
            .filter(|&&(_, r)| r == 8)
            .map(|&(at, _)| at)
            .collect();
        for at in &full {
            let column = [
                *at,
                [at[0] + 1, at[1], at[2]],
                [at[0], at[1], at[2] + 1],
                [at[0] + 1, at[1], at[2] + 1],
            ];
            if !column.iter().all(|cell| full.contains(cell)) {
                continue;
            }
            columns += 1;
            for cell in column {
                let (chunk, local) = BlockPos::new(cell[0], cell[1], cell[2]).split();
                // A feature writes only into air: on a slope a column's cell may stay ground.
                if bare.generate_chunk(chunk).get(local) != BlockId::AIR {
                    continue;
                }
                assert_eq!(
                    generator.generate_chunk(chunk).get(local),
                    branch(8),
                    "{cell:?}"
                );
            }
        }
    }
    assert!(columns > 0, "no 2×2 column in the region");
}

/// A flat world for stage F6's rules, read through `Surface`: the frozen file's biome 0 west
/// of x = 0 and biome 1 east of it, the temperature `x / 100`, every column at height 10 on
/// grass, nothing breached.
struct Stripes;

impl Surface for Stripes {
    fn biome(&self, x: i32, _: i32) -> Biome {
        Biome(u8::from(x >= 0))
    }

    fn climate(&self, x: i32, _: i32) -> crate::climate::Climate {
        crate::climate::Climate {
            erosion: 0.0,
            temperature: x as f32 / 100.0,
            humidity: 0.0,
        }
    }

    fn column(&self, x: i32, z: i32) -> Column {
        Column {
            height: 10,
            biome: self.biome(x, z),
            climate: self.climate(x, z),
            rule: None,
            level: 0,
            course: false,
        }
    }

    fn surface_block(&self, _: &Column, _: i32, _: i32) -> BlockId {
        BlockId(3)
    }

    fn breached(&self, _: i32, _: i32) -> bool {
        false
    }
}

/// Features from a one-placement section on the frozen file's second biome (east of x = 0 in
/// [`Stripes`]): two kinds of one small program, with `extra` written into the placement and
/// `kinds` as its kinds.
fn striped(kinds: &str, extra: &str) -> Features {
    let settings = settings_with(
        &format!(
            r#"
    features: (
        programs: {{ "test:stub": [["u"]] }},
        kinds: [
            (name: "test:east", programs: "test:stub", stem: "test:branch", taper: 1, limb_radius: 7),
            (name: "test:west", programs: "test:stub", stem: "test:branch", taper: 1, limb_radius: 7),
        ],
        placements: [
            (
                biome: "core:desert",
                salt: "test:striped",
                cell: 4,
                spread: 1,
                chance: 1.0,
                groves: None,
                max_slope: 16,
                ground: ["mossholm_survival:grass_block"],
                kinds: [{kinds}],
                {extra}
            ),
        ],
    ),
"#
        ),
        0.0,
    );
    assert_eq!(settings.biomes[1].name, "core:desert");
    Features::new(SEED, &settings.features, &settings.biomes, &registry())
        .unwrap()
        .unwrap()
}

/// Every anchor `features` draws in chunk columns x -3 to 2, z -2 to 2, with its kind's name.
fn striped_anchors(features: &Features) -> Vec<(i32, &'static str)> {
    let names: [&'static str; 2] = ["test:east", "test:west"];
    (-3..=2)
        .flat_map(|cx| {
            (-2..=2).flat_map(move |cz| features.anchors(SEED, cx, cz, &Stripes).into_vec())
        })
        .map(|anchor| (anchor.x, names[usize::from(anchor.kind)]))
        .collect()
}

/// Stage F6, dithering: without it, features stop at the border (x = 0); with it they cross
/// it by at most the dither, both ways, and no farther.
#[test]
fn dithered_features_interleave_along_a_border_and_no_farther() {
    let plain = striped_anchors(&striped("(kind: \"test:east\", weight: 1)", ""));
    assert!(plain.iter().all(|&(x, _)| x >= 0));
    assert!(plain.len() > 50, "{} anchors", plain.len());
    let dithered = striped_anchors(&striped("(kind: \"test:east\", weight: 1)", "dither: 8,"));
    assert!(dithered.iter().all(|&(x, _)| x >= -8), "{dithered:?}");
    assert!(dithered.iter().any(|&(x, _)| x < 0), "some cross west");
    assert!(
        (0..8).any(|x| !dithered.iter().any(|&(at, _)| at == x))
            || dithered
                .iter()
                .filter(|&&(x, _)| (0..8).contains(&x))
                .count()
                < plain.iter().filter(|&&(x, _)| (0..8).contains(&x)).count(),
        "some near the border read the west and stay away"
    );
    // Deep inside, dithering changes nothing.
    let deep = |anchors: &[(i32, &str)]| -> Vec<(i32, String)> {
        anchors
            .iter()
            .filter(|&&(x, _)| x >= 16)
            .map(|&(x, kind)| (x, kind.to_owned()))
            .collect()
    };
    assert_eq!(deep(&plain), deep(&dithered));
}

/// Stage F6, climate weights: a kind whose fit is 0 is never drawn there, and each kind takes
/// the side of the climate it suits; density by climate thins features to nothing where its
/// fit is 0.
#[test]
fn climate_fits_choose_kinds_and_thin_features() {
    // `test:east` suits warm (temperature from 0.6), `test:west` cool (to 0.3); in between both.
    let anchors = striped_anchors(&striped(
        "(kind: \"test:east\", weight: 1, climate: Some((temperature: Some((center: 0.64, half_width: 0.2))))), \
         (kind: \"test:west\", weight: 1, climate: Some((temperature: Some((center: 0.0, half_width: 0.3)))))",
        "",
    ));
    for &(x, kind) in &anchors {
        let t = x as f32 / 100.0;
        match kind {
            "test:east" => assert!(t > 0.44, "{kind} at {x}"),
            _ => assert!(t < 0.3, "{kind} at {x}"),
        }
    }
    // Between 0.3 and 0.44 neither suits: nothing grows there.
    assert!(
        !anchors.iter().any(|&(x, _)| (30..=44).contains(&x)),
        "{anchors:?}"
    );
    assert!(anchors.iter().any(|&(_, kind)| kind == "test:east"));
    assert!(anchors.iter().any(|&(_, kind)| kind == "test:west"));
    // Density: a fit that is 0 from x = 30 on leaves only the near part.
    let thinned = striped_anchors(&striped(
        "(kind: \"test:east\", weight: 1)",
        "density: Some((temperature: Some((center: 0.0, half_width: 0.3)))),",
    ));
    assert!(thinned.iter().all(|&(x, _)| x < 30), "{thinned:?}");
    assert!(!thinned.is_empty());
}

/// A lifted kind on roots along the shore, ground 4 under the sea level to 2 above it.
fn rooted_section() -> String {
    let kit = GrowthKit {
        roots: Some(RootKit {
            count: (3, 4),
            spread: (1, 3),
            depth: 12,
        }),
        ..KIT
    };
    format!(
        r#"
    features: (
        programs: {{ "test:rooted": {} }},
        kinds: [
            (name: "test:rooted", programs: "test:rooted", stem: "test:branch", taper: 1, limb_radius: 5,
             cover: Some((block: "test:leaves", around: 2, radius: 2, height: 1, skip: 0.3)), lift: 3),
        ],
        placements: [
            (
                biome: "core:plains",
                salt: "test:shore",
                cell: 8,
                spread: 3,
                chance: 1.0,
                groves: None,
                max_slope: 2,
                ground: ["mossholm_survival:sand"],
                above_sea: Some((min: -4, max: 2)),
                kinds: [(kind: "test:rooted", weight: 1)],
            ),
        ],
    ),
"#,
        library(kit, 3, 6)
    )
}

/// ADR 0015, step W10d: a lifted kind stands in its band over the sea level, its roots end on the
/// ground of the column they meet, never under it, and every chunk is what the slow oracle gives.
#[test]
fn a_lifted_feature_stands_on_its_roots_along_the_shore() {
    let generator =
        WorldGenerator::new(SEED, &settings_with(&rooted_section(), 0.0), &registry()).unwrap();
    let terrain = terrain();
    let features = generator.features.as_ref().unwrap();
    let sea = generator.sea_level;
    let (mut anchored, mut compared, mut wet) = (0, 0, 0);
    for (cx, cz) in (-14..14).flat_map(|cz| (-14..14).map(move |cx| (cx, cz))) {
        let anchors = features.anchors(SEED, cx, cz, &generator);
        for anchor in anchors.iter() {
            let ground = generator.column(anchor.x, anchor.z).height;
            assert!((sea - 4..=sea + 2).contains(&ground), "{anchor:?}");
            assert_eq!(anchor.y, ground.max(sea) + 4, "{anchor:?}");
            wet += usize::from(ground < sea);
        }
        anchored += anchors.len();
        if anchors.len() < 4 || compared >= 6 {
            continue;
        }
        compared += 1;
        let shapes = oracle_shapes(&generator, cx, cz, 1);
        for shape in shapes.iter().filter(|shape| {
            shape.anchor.x.div_euclid(CHUNK_SIZE) == cx
                && shape.anchor.z.div_euclid(CHUNK_SIZE) == cz
        }) {
            // Not a feature another one pruned: some root meets its column's ground.
            let stands = shape
                .stem
                .iter()
                .any(|(at, _)| at[1] == generator.column(at[0], at[2]).height + 1);
            assert!(
                stands || shape.stem.len() < features.program_cells(&shape.anchor).len(),
                "{:?} hangs in the air",
                shape.anchor
            );
            // Its roots are bare: no cover under the lowest its stem's own could reach.
            features.cells(shape, Within::ALL, |_, y, _, _, _, block| {
                assert!(is_stem(block) || y >= shape.anchor.y - 1, "a covered root");
            });
        }
        for cy in -1..=1 {
            let pos = ChunkPos::new(cx, cy, cz);
            assert_eq!(
                generator.generate_chunk(pos),
                oracle(&generator, &terrain, pos, &shapes),
                "{pos:?}"
            );
        }
    }
    assert!(
        anchored > 100 && wet > 20,
        "{anchored} anchors, {wet} in the sea"
    );
    assert_eq!(compared, 6);
}

/// A biome's own shore covers its band near the sea level only, and no other biome's.
#[test]
fn a_biomes_own_shore_replaces_the_shore_block_in_its_band() {
    let mut settings = settings_with("", 0.0);
    assert_eq!(settings.biomes[0].name, "core:plains");
    settings.biomes[0].shore = Some(game_content::BiomeShore {
        block: "mossholm_survival:dirt".into(),
        depth: 3,
    });
    let registry = registry();
    let generator = WorldGenerator::new(SEED, &settings, &registry).unwrap();
    let id = |name: &str| {
        registry
            .id_of(&format!("mossholm_survival:{name}"))
            .unwrap()
    };
    let sea = generator.sea_level;
    let at = |biome: u8, height: i32| {
        generator.layers(&Column {
            height,
            biome: Biome(biome),
            climate: generator.estimate(0, 0).climate,
            rule: None,
            level: sea,
            course: false,
        })
    };
    let (own, shore) = ((id("dirt"), id("dirt")), (id("sand"), id("sand")));
    assert_eq!(at(0, sea + 2).0, id("grass_block"));
    assert_eq!([at(0, sea + 1), at(0, sea - 3)], [own; 2]);
    assert_eq!([at(0, sea - 4), at(2, sea)], [shore; 2]);
}
