use game_content::WorldgenSettings;
use game_voxel::{BlockDef, BlockFlags, BlockPos, BlockRegistry, ChunkStorage};

use super::*;
use crate::WorldGenerator;

const SEED: u64 = 42;

/// The third frozen file: terrain, trees and every cave kind.
fn settings() -> WorldgenSettings {
    game_content::parse_worldgen(include_str!("../../tests/data/worldgen_caves.ron")).unwrap()
}

fn registry() -> BlockRegistry {
    let defs = [
        "mossholm:air",
        "mossholm_survival:stone",
        "mossholm_survival:dirt",
        "mossholm_survival:grass_block",
        "mossholm_survival:sand",
        "mossholm_survival:bedrock",
        "mossholm_survival:oak_log",
        "mossholm_survival:oak_leaves",
    ]
    .iter()
    .map(|name| BlockDef {
        name: (*name).to_owned(),
        flags: BlockFlags::SOLID,
        color: [0; 3],
    })
    .collect();
    BlockRegistry::new(defs).unwrap()
}

fn caves() -> WorldGenerator {
    WorldGenerator::new(SEED, &settings(), &registry()).unwrap()
}

/// The same world without its caves.
fn terrain() -> WorldGenerator {
    let mut settings = settings();
    settings.caves = None;
    WorldGenerator::new(SEED, &settings, &registry()).unwrap()
}

/// Chunk columns over plains, desert and mountains, and the layers from deep stone to the sky.
fn sample() -> Vec<ChunkPos> {
    let mut chunks = Vec::new();
    for (cx, cz) in [(0, 0), (-1, -1), (3, -9), (2, -2), (-31, 7), (5, 5)] {
        for cy in -7..=3 {
            chunks.push(ChunkPos::new(cx, cy, cz));
        }
    }
    chunks
}

/// The chunk with the caves carved without any proof: the terrain and trees, then the field
/// evaluated in every cell (the reference every proof and exit is tested against).
fn reference(generator: &WorldGenerator, pos: ChunkPos) -> ChunkStorage {
    let columns = generator.column_data(pos);
    let view = generator.feature_view(pos);
    let terrain = generator.fill_chunk(pos, &columns, view.as_deref(), None);
    let mut blocks: Vec<BlockId> = LocalPos::all().map(|local| terrain.get(local)).collect();
    if let Some(cave) = generator
        .caves
        .as_ref()
        .and_then(|caves| caves.chunk(pos, &columns, false))
    {
        cave.carve_everywhere(pos.block(LocalPos::default()), &mut blocks);
    }
    ChunkStorage::from_fn(|local| blocks[local.index()])
}

/// Carving only turns cells into air, only inside each column's band (between the band's
/// bottom and `clearance` blocks under its own terrain band), never above a column's top: the
/// rest of the world, its layers and trees included, is the terrain's.
#[test]
fn caves_only_carve_air_inside_each_columns_band() {
    let (with, without) = (caves(), terrain());
    let settings = settings();
    let band = settings.caves.as_ref().unwrap().band;
    let mut carved = 0;
    for pos in sample() {
        let columns = with.column_data(pos);
        let (cave, rock) = (with.generate_chunk(pos), without.generate_chunk(pos));
        for local in LocalPos::all() {
            let (a, b) = (cave.get(local), rock.get(local));
            if a == b {
                continue;
            }
            let at = pos.block(local);
            assert_eq!(a, BlockId::AIR, "{at:?}: {b:?} became {a:?}");
            let shape = columns.shapes[local.index() % COLUMNS];
            assert!(
                at.y >= band.bottom && at.y <= shape.band_bottom() - 1 - band.clearance,
                "{at:?} outside its band"
            );
            carved += 1;
        }
    }
    assert!(carved > 10_000, "{carved} cells carved");
}

/// Sealed from above: every column's top, the sky blockers the server predicts from and the
/// features' tops are the terrain's.
#[test]
fn caves_leave_every_top_unchanged() {
    let (with, without) = (caves(), terrain());
    for (cx, cz) in [(0, 0), (3, -9), (-31, 7)] {
        assert_eq!(with.column_tops(cx, cz), without.column_tops(cx, cz));
        assert_eq!(with.feature_tops(cx, cz), without.feature_tops(cx, cz));
    }
}

/// The proofs are sound: a chunk proved cave-free holds no cave air in the reference, and the
/// sample holds chunks of every kind (band-rejected, proved, carved).
#[test]
fn a_chunk_proved_cave_free_holds_no_cave_air() {
    let generator = caves();
    let caves_of = generator.caves.as_ref().unwrap();
    let (mut proved, mut carved, mut outside) = (0, 0, 0);
    for pos in sample().into_iter().chain((-4..=4).flat_map(|cz| {
        (-4..=4).flat_map(move |cx| (-6..=-1).map(move |cy| ChunkPos::new(cx, cy, cz)))
    })) {
        let columns = generator.column_data(pos);
        match (
            caves_of.chunk(pos, &columns, false),
            caves_of.chunk(pos, &columns, true),
        ) {
            (None, _) => outside += 1,
            (Some(cave), None) => {
                proved += 1;
                let origin = pos.block(LocalPos::default());
                let mut blocks = vec![BlockId(1); game_voxel::CHUNK_VOLUME];
                cave.carve_everywhere(origin, &mut blocks);
                assert!(
                    blocks.iter().all(|&b| b == BlockId(1)),
                    "{pos:?} proved but carved"
                );
            }
            (Some(_), Some(_)) => carved += 1,
        }
    }
    assert!(
        proved > 0 && carved > 0 && outside > 0,
        "{proved} proved, {carved} may carve, {outside} outside"
    );
}

/// The early exits never drop a cave: every chunk is its reference fill (no proof, no exit).
#[test]
fn early_exits_keep_every_cave() {
    let generator = caves();
    let mut uniform = 0;
    for pos in sample() {
        let chunk = generator.generate_chunk(pos);
        assert_eq!(chunk, reference(&generator, pos), "{pos:?}");
        uniform += usize::from(matches!(chunk, ChunkStorage::Uniform(_)));
    }
    assert!(uniform > 0);
}

/// The bytes never depend on the order chunks are generated in nor on the caches.
#[test]
fn caves_do_not_depend_on_order_or_caches() {
    let chunks = sample();
    let forward = caves();
    let expected: Vec<_> = chunks
        .iter()
        .map(|&pos| forward.generate_chunk(pos))
        .collect();
    let backward = caves().with_column_cache(1);
    for (pos, expected) in chunks.iter().zip(&expected).rev() {
        assert_eq!(&backward.generate_chunk(*pos), expected, "{pos:?}");
    }
}

/// Pillars keep rock: a pillars term that holds everywhere leaves no cave at all.
#[test]
fn pillars_everywhere_keep_every_cell() {
    let mut settings = settings();
    let caves = settings.caves.as_mut().unwrap();
    for term in &mut caves.terms {
        if let game_content::CaveTerm::Pillars { threshold, .. } = term {
            *threshold = -1.0;
        }
    }
    let generator = WorldGenerator::new(SEED, &settings, &registry()).unwrap();
    let without = terrain();
    for pos in sample() {
        assert_eq!(
            generator.generate_chunk(pos),
            without.generate_chunk(pos),
            "{pos:?}"
        );
    }
}

/// A region threshold of 1 lets no cave anywhere: every chunk is the terrain's and the deep ones
/// stay uniform (the mask's proof).
#[test]
fn a_closed_region_mask_carves_nothing() {
    let mut settings = settings();
    settings
        .caves
        .as_mut()
        .unwrap()
        .region
        .as_mut()
        .unwrap()
        .threshold = 1.0;
    let generator = WorldGenerator::new(SEED, &settings, &registry()).unwrap();
    let without = terrain();
    for pos in sample() {
        assert_eq!(
            generator.generate_chunk(pos),
            without.generate_chunk(pos),
            "{pos:?}"
        );
    }
    let deep = generator.generate_chunk(ChunkPos::new(0, -4, 0));
    assert!(matches!(deep, ChunkStorage::Uniform(_)));
}

/// Cave cells read the block above them: a carved cell under the band's top never sits under a
/// cell of the terrain's layers (carving after stratification keeps floors rock, not grass).
#[test]
fn cave_floors_keep_their_rock() {
    let (with, without) = (caves(), terrain());
    let grass = BlockId(3);
    let mut floors = 0;
    for pos in sample() {
        let (cave, rock) = (with.generate_chunk(pos), without.generate_chunk(pos));
        for local in LocalPos::all() {
            let at = pos.block(local);
            let above = BlockPos::new(at.x, at.y + 1, at.z);
            let (chunk, up) = above.split();
            if chunk != pos {
                continue;
            }
            if cave.get(local) != BlockId::AIR
                && cave.get(up) == BlockId::AIR
                && rock.get(up) != BlockId::AIR
            {
                // A cave floor: the terrain's block, never a grass top made for it.
                assert_eq!(cave.get(local), rock.get(local));
                assert_ne!(cave.get(local), grass, "{at:?}");
                floors += 1;
            }
        }
    }
    assert!(floors > 100, "{floors} cave floors");
}

/// The proof cell by cell: where a column of lattice cells is proved closed, the reference
/// carves none of its 16 block columns (a finer check than whole chunks: a proof that claims a
/// cell closed too early fails here even in a chunk that has caves elsewhere).
#[test]
fn a_cell_proved_closed_holds_no_cave_air() {
    let generator = caves();
    let caves_of = generator.caves.as_ref().unwrap();
    let (mut closed, mut open) = (0, 0);
    for pos in sample() {
        let columns = generator.column_data(pos);
        let Some(cave) = caves_of.chunk(pos, &columns, false) else {
            continue;
        };
        let origin = pos.block(LocalPos::default());
        let mut blocks = vec![BlockId(1); game_voxel::CHUNK_VOLUME];
        cave.carve_everywhere(origin, &mut blocks);
        for cz in 0..8 {
            for cx in 0..8 {
                if cave.cell_column_may_open(cx, cz) {
                    open += 1;
                    continue;
                }
                closed += 1;
                for local in LocalPos::all() {
                    let (x, z) = (usize::from(local.x()), usize::from(local.z()));
                    if x / 4 == cx && z / 4 == cz {
                        assert_eq!(
                            blocks[local.index()],
                            BlockId(1),
                            "{pos:?} cell ({cx}, {cz})"
                        );
                    }
                }
            }
        }
    }
    assert!(closed > 100 && open > 100, "{closed} closed, {open} open");
}
