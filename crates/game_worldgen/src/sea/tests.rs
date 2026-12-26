//! The sea (ADR 0047): where it lies, that nothing generated can flow, that a
//! world without one is untouched, and that its early exits and tiles agree with its cells.

use std::collections::BTreeMap;

use game_content::worldgen::{SeaSettings, WorldgenSettings};
use game_voxel::{
    BlockFlags, BlockPos, Face, TILE_SAMPLES, Top,
    far::{TileKey, Under},
    fluid::{FLUID_FALLING, FLUID_LEVEL, FluidMotion, MAX_FLUID_LEVEL},
    registry::{BlockDef, BlockTypeDef, PropertyDef},
};

use super::*;
use crate::{TilePath, WorldGenerator};

mod biomes;
mod scatters;

const FLUID: &str = "t:fluid";
/// Its source, as the pack's loader resolves the name for the generator.
const SOURCE: &str = "t:fluid[fluid_falling=false,fluid_level=0]";
/// The block the features of the frozen settings write that shares its cell with a fluid here.
const SHARING: &str = "mossholm_survival:oak_leaves";

fn settings(level: i32) -> WorldgenSettings {
    let mut settings =
        game_content::worldgen::parse_worldgen(include_str!("../../tests/data/worldgen_caves.ron"))
            .unwrap();
    settings.sea_level = level;
    settings.sea = Some(SeaSettings {
        fluid: SOURCE.to_owned(),
    });
    settings
}

/// The caves' test blocks, typed, and a fluid.
fn registry() -> BlockRegistry {
    let plain = crate::caves::tests::registry();
    let mut defs: Vec<BlockDef> = Vec::new();
    let mut types: Vec<BlockTypeDef> = Vec::new();
    for (_, name, flags, color) in plain.iter() {
        // Untyped states (`block[half=top]`) as blocks of their own: only their id matters.
        let name = name.replace(['[', ']', '='], "_");
        defs.push(BlockDef {
            name: name.clone(),
            flags: if name == SHARING {
                BlockFlags::default()
            } else {
                flags
            },
            color,
        });
        types.push(BlockTypeDef {
            holds_fluid: name == SHARING,
            name,
            ..BlockTypeDef::default()
        });
    }
    for falling in [false, true] {
        for level in 0..=MAX_FLUID_LEVEL {
            defs.push(BlockDef {
                name: format!("{FLUID}[{FLUID_FALLING}={falling},{FLUID_LEVEL}={level}]"),
                flags: BlockFlags::LIQUID,
                color: [0; 3],
            });
        }
    }
    types.push(BlockTypeDef {
        name: FLUID.to_owned(),
        properties: vec![
            PropertyDef {
                name: FLUID_FALLING.to_owned(),
                values: vec!["false".to_owned(), "true".to_owned()],
            },
            PropertyDef {
                name: FLUID_LEVEL.to_owned(),
                values: (0..=MAX_FLUID_LEVEL).map(|l| l.to_string()).collect(),
            },
        ],
        default: vec![0, 0],
        fluid: Some(FluidMotion {
            half_life_ms: 100,
            sprint_half_life_ms: 100,
            ..FluidMotion::default()
        }),
        ..BlockTypeDef::default()
    });
    BlockRegistry::with_types(defs, types).unwrap()
}

/// The frozen settings' names as `registry` has them.
fn renamed(mut settings: WorldgenSettings) -> WorldgenSettings {
    let names = |settings: &WorldgenSettings| format!("{settings:?}");
    // Only the settings that name a state: the branching and tapered blocks of the features and
    // cave biomes. Dropped where they do: the sea does not depend on them.
    if names(&settings).contains("oak_branch") {
        settings.features = game_content::worldgen::FeatureSettings::default();
    }
    if let Some(caves) = &mut settings.caves {
        caves.biomes.clear();
        // Caves close under the ground: the seal alone keeps the sea out of them.
        caves.band.clearance = 1;
    }
    settings
}

fn generator(level: i32) -> WorldGenerator {
    WorldGenerator::new(42, &renamed(settings(level)), &registry()).unwrap()
}

/// Sea floor, shore, plains and mountains with overhangs, some over a cave entrance.
const COLUMNS_SWEPT: [(i32, i32); 8] = [
    (0, 0),
    (-1, -1),
    (3, -9),
    (2, -2),
    (-31, 7),
    (5, 5),
    (-4, 1),
    (12, 40),
];

/// Generated chunks, read cell by cell.
struct Cells<'g> {
    generator: &'g WorldGenerator,
    chunks: BTreeMap<ChunkPos, Generated>,
}

impl Cells<'_> {
    fn at(&mut self, pos: BlockPos) -> (BlockId, BlockId) {
        let (chunk, local) = pos.split();
        let generated = self
            .chunks
            .entry(chunk)
            .or_insert_with(|| self.generator.generate(chunk));
        let fluid = generated.fluids.as_ref();
        (
            generated.blocks.get(local),
            fluid.map_or(BlockId::AIR, |layer| layer.get(local)),
        )
    }
}

/// The gate of W4: no source has beside or under it a cell without fluid that would take one,
/// over whole columns and their borders, at several levels of the sea (a high one drowns the
/// mountains' overhangs and the caves' mouths).
#[test]
fn no_generated_fluid_can_flow() {
    let registry = registry();
    let (mut sources, mut caves_seen) = (0_u64, 0_u64);
    for level in [0, 14] {
        let generator = generator(level);
        let source = registry.id_of(SOURCE).unwrap();
        let mut cells = Cells {
            generator: &generator,
            chunks: BTreeMap::new(),
        };
        for (cx, cz) in COLUMNS_SWEPT {
            for i in 0..COLUMNS as i32 {
                let (x, z) = (cx * 32 + i % 32, cz * 32 + i / 32);
                for y in -64..=level + 1 {
                    let pos = BlockPos::new(x, y, z);
                    let (block, fluid) = cells.at(pos);
                    caves_seen +=
                        u64::from(y < level && (block, fluid) == (BlockId::AIR, BlockId::AIR));
                    if fluid == BlockId::AIR {
                        continue;
                    }
                    sources += 1;
                    assert_eq!(fluid, source, "{pos:?}: only sources");
                    assert!(y <= level, "{pos:?} over the level");
                    assert!(registry.fits_fluid(Cell::single(block), fluid), "{pos:?}");
                    for face in Face::ALL {
                        if face == Face::PosY {
                            continue;
                        }
                        let next = face.neighbor(pos);
                        let (block, fluid) = cells.at(next);
                        assert!(
                            fluid != BlockId::AIR
                                || !registry.fits_fluid(Cell::single(block), source),
                            "level {level}: the fluid at {pos:?} flows into {next:?}"
                        );
                    }
                }
            }
        }
    }
    assert!(
        sources > 10_000 && caves_seen > 1_000,
        "{sources} {caves_seen}"
    );
}

/// Without the seal the sweep would fail: some cave of the frozen world opens beside the sea
/// (the rule is not vacuous).
#[test]
fn a_cave_beside_the_sea_is_kept_closed() {
    let wet = generator(14);
    let mut dry = renamed(settings(14));
    dry.sea = None;
    let dry = WorldGenerator::new(42, &dry, &registry()).unwrap();
    let closed = (-8..8)
        .flat_map(|cx| (-8..8).map(move |cz| (cx, cz)))
        .flat_map(|(cx, cz)| (-2..=0).map(move |cy| ChunkPos::new(cx, cy, cz)))
        .any(|pos| {
            let (with, without) = (wet.generate(pos).blocks, dry.generate(pos).blocks);
            LocalPos::all()
                .any(|at| with.get(at) != BlockId::AIR && without.get(at) == BlockId::AIR)
        });
    assert!(closed, "the seal closed nothing: the sweep proves nothing");
}

/// The early exits give what the full fill gives, both layers, under and over the level, where
/// the level cuts a chunk and on a chunk border.
#[test]
fn early_exits_agree_with_the_full_fill() {
    let mut uniform_sea = 0;
    for level in [0, 31, 40] {
        let generator = generator(level);
        for (cx, cz) in COLUMNS_SWEPT {
            for cy in -3..=3 {
                let pos = ChunkPos::new(cx, cy, cz);
                let columns = generator.column_data(pos);
                let seals = generator.seals(pos).unwrap();
                let caves = generator.caves.as_ref().unwrap();
                let entrance = generator.entrance(pos);
                let cave = caves.chunk(pos, &columns, false, entrance.as_ref(), Some(&**seals));
                let view = generator.feature_view(pos);
                let full = generator.fill_chunk(pos, &columns, view.as_deref(), cave.as_ref());
                let fast = generator.generate(pos);
                assert_eq!(fast, full, "level {level}, {pos:?}");
                uniform_sea += u32::from(matches!(fast.fluids, Some(ChunkStorage::Uniform(_))));
            }
        }
    }
    assert!(uniform_sea > 0, "no chunk of open sea");
}

/// A world without a sea has no fluid and the blocks it had: the goldens of `tests/generate.rs`
/// hold the bytes, this holds that the option alone decides.
#[test]
fn without_a_sea_there_is_none() {
    let mut dry = renamed(settings(14));
    dry.sea = None;
    let generator = WorldGenerator::new(42, &dry, &registry()).unwrap();
    for cy in -2..=2 {
        assert_eq!(generator.generate(ChunkPos::new(-4, cy, 1)).fluids, None);
    }
    assert!(generator.seals(ChunkPos::new(0, 0, 0)).is_none());
}

/// A block standing in the sea shares its cell with it, or displaces it.
#[test]
fn a_block_in_the_sea_shares_or_displaces() {
    let registry = registry();
    let sea = Sea::new(
        &SeaSettings {
            fluid: SOURCE.to_owned(),
        },
        4,
        &registry,
    )
    .unwrap();
    let mut wet = Wet::new(0, 4).unwrap();
    for dy in 0..=4 {
        wet.set(0, dy, false);
    }
    let mut blocks = vec![BlockId::AIR; CHUNK_VOLUME];
    blocks[COLUMNS] = registry.id_of(SHARING).unwrap();
    blocks[2 * COLUMNS] = registry.id_of("mossholm_survival:stone").unwrap();
    let layer = super::layer(&[(sea.fluid(), wet.columns())], Some(&wet), &blocks).unwrap();
    let filled: Vec<u16> = (0..32)
        .filter(|&y| layer.get(LocalPos::new(0, y, 0).unwrap()) == sea.fluid().id())
        .collect();
    assert_eq!(filled, [0, 1, 3, 4]);
    assert_eq!(layer.get(LocalPos::new(1, 0, 0).unwrap()), BlockId::AIR);
}

#[test]
fn a_seal_lies_under_every_cell_that_may_be_wet() {
    let at = |open, level| Beside { open, level };
    let top = |own, beside| seal(own, beside).top;
    // Terrain air from 3 up, level 0: far from the sea.
    assert_eq!(top(at(3, 0), at(3, 0)), i32::MAX);
    // Its own air from -2: the cell under it may be sea's floor, the cave stays one lower.
    assert_eq!(top(at(-2, 0), at(5, 0)), -4);
    // A neighbour's air from -9: the cave stays under it.
    assert_eq!(top(at(5, 0), at(-9, 0)), -10);
    // Fluid standing higher beside it than over it, from 21 to 24: the cave stays under both.
    let beside_a_course = seal(at(26, 0), at(21, 24));
    assert_eq!((beside_a_course.top, beside_a_course.level), (20, 24));
    // Its own fluid the higher.
    let under_a_course = seal(at(21, 24), at(26, 0));
    assert_eq!((under_a_course.top, under_a_course.level), (19, 24));
}

#[test]
fn neighbours_count_for_the_lowest_opening_and_the_highest_level() {
    let (low, high) = (Beside { open: -4, level: 0 }, Beside { open: 9, level: 12 });
    assert_eq!(
        low.and(high),
        Beside {
            open: -4,
            level: 12
        }
    );
    assert_eq!(low.and(high), high.and(low));
}

/// A far tile shows the sea's surface where the ground lies under it, and the ground elsewhere,
/// by both paths.
#[test]
fn far_tiles_show_the_surface_of_the_sea() {
    let generator = generator(0);
    let key = TileKey::new(1, -2, 0).unwrap();
    let surface = Top {
        height: 0,
        block: registry().id_of(SOURCE).unwrap(),
    };
    let mut cells = Cells {
        generator: &generator,
        chunks: BTreeMap::new(),
    };
    let tile = generator.surface_tile(key, TilePath::Exact);
    let mut wet = 0;
    for sz in 0..TILE_SAMPLES {
        for sx in 0..TILE_SAMPLES {
            let (x, z) = key.sample_column(sx, sz);
            let under = cells.at(BlockPos::new(x, 0, z)).1 != BlockId::AIR;
            // An overhang over the sea is seen, not the sea.
            let open = generator.column(x, z).height < 0;
            let top = tile.tops()[sx + TILE_SAMPLES * sz];
            assert_eq!(top == surface, under && open, "({x}, {z})");
            if top == surface {
                let floor = BlockPos::new(x, generator.column(x, z).height, z);
                let floor = cells.at(floor).0;
                assert_eq!(tile.under(sx, sz), Under::seen_through(floor), "({x}, {z})");
            }
            wet += u32::from(top == surface);
        }
    }
    assert!(wet > 0, "a tile with some sea");
    let estimated = generator.surface_tile(key, TilePath::Estimated);
    assert!(estimated.tops().iter().all(|top| top.height >= 0));
    assert!(estimated.tops().contains(&surface));
    for (sx, sz) in (0..TILE_SAMPLES).flat_map(|z| (0..TILE_SAMPLES).map(move |x| (x, z))) {
        let told = estimated.under(sx, sz) != Under::NOTHING;
        assert_eq!(told, estimated.get(sx, sz) == surface, "{sx}, {sz}");
    }
}
