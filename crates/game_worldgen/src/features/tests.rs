mod chunks;
mod drawing;
mod placement;

use std::collections::BTreeMap;

use game_content::worldgen::{GrowthKit, WorldgenSettings, encode_program, grow_program};
use game_voxel::{
    BlockFlags, BlockPos, ChunkPos, ChunkStorage, Face,
    registry::{BlockDef, BlockTypeDef, Branching, PropertyDef},
    shape::{Shape as VoxelShape, StateShapes, branch_boxes},
};

use super::*;
use crate::WorldGenerator;
use crate::column::{Column, ColumnData};

const SEED: u64 = 42;

/// The anchors' columns read the way they were once: from the whole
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
    fn land_biome(&self, x: i32, z: i32) -> Biome {
        self.generator.sampler.land_biome(x, z)
    }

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
        game_content::worldgen::parse_worldgen(&format!("{}{section}{}", &src[..end], &src[end..]))
            .unwrap();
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
