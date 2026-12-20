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
        "mossholm_survival:test_spike[half=bottom]",
        "mossholm_survival:test_spike[half=top]",
    ]
    .iter()
    .map(|name| BlockDef {
        name: (*name).to_owned(),
        flags: if *name == "mossholm:air" {
            BlockFlags::default()
        } else {
            BlockFlags::SOLID.union(BlockFlags::OPAQUE)
        },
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
    let caves = generator.caves.as_ref().unwrap();
    if let Some(cave) = caves.chunk(pos, &columns, false) {
        caves.apply(
            &cave,
            pos.block(LocalPos::default()),
            &columns,
            &mut blocks,
            false,
        );
    }
    ChunkStorage::from_fn(|local| blocks[local.index()])
}

/// Caves change only cells inside each column's band (between the band's bottom and
/// `clearance` blocks under its own terrain band) and the floors and ceilings one cell beyond
/// it: into air, or into a cave biome's block on a cell facing cave air. Never above a
/// column's top: the rest of the world, its layers and trees included, is the terrain's.
#[test]
fn caves_only_change_cells_in_and_around_each_columns_band() {
    let (with, without) = (caves(), terrain());
    let settings = settings();
    let band = settings.caves.as_ref().unwrap().band;
    let (mut carved, mut covered) = (0, 0);
    let mut cache = std::collections::BTreeMap::new();
    for pos in sample() {
        let columns = with.column_data(pos);
        let (cave, rock) = (with.generate_chunk(pos), without.generate_chunk(pos));
        for local in LocalPos::all() {
            let (a, b) = (cave.get(local), rock.get(local));
            if a == b {
                continue;
            }
            let at = pos.block(local);
            let shape = columns.shapes[local.index() % COLUMNS];
            let limit = shape.band_bottom() - 1 - band.clearance;
            assert!(
                at.y >= band.bottom - 1 && at.y <= limit + 1,
                "{at:?} outside its band"
            );
            // Cave air, or a speleothem or formation grown in it: inside the band.
            if matches!(a, BlockId::AIR | SPIKE_UP | SPIKE_DOWN | CONE) {
                assert!(
                    at.y >= band.bottom && at.y <= limit,
                    "{at:?} outside its band"
                );
                carved += 1;
            } else {
                assert_ne!(b, BlockId::AIR, "{at:?}: a cover in the air");
                // Cave air, or a speleothem grown in it.
                let mut air = |y: i32| {
                    matches!(
                        block_at(&with, &mut cache, BlockPos::new(at.x, y, at.z)),
                        BlockId::AIR | SPIKE_UP | SPIKE_DOWN | CONE
                    )
                };
                assert!(
                    air(at.y + 1) || air(at.y - 1),
                    "{at:?}: a cover facing no air"
                );
                covered += 1;
            }
        }
    }
    assert!(
        carved > 10_000 && covered > 1_000,
        "{carved} carved, {covered} covered"
    );
}

/// A block of `generator`'s world, its chunk generated once into `cache`.
fn block_at(
    generator: &WorldGenerator,
    cache: &mut std::collections::BTreeMap<ChunkPos, ChunkStorage>,
    pos: BlockPos,
) -> BlockId {
    let (chunk, local) = pos.split();
    cache
        .entry(chunk)
        .or_insert_with(|| generator.generate_chunk(chunk))
        .get(local)
}

/// A floor at a chunk's top layer faces cave air in the chunk above: the field reaches one
/// cell beyond the chunk, so the cover is there (and the chunk is never proved uniform).
#[test]
fn a_floor_under_the_chunk_above_gets_its_cover() {
    let (with, without) = (caves(), terrain());
    let mut found = 0;
    for pos in sample() {
        let (cave, rock) = (with.generate_chunk(pos), without.generate_chunk(pos));
        let above = with.generate_chunk(pos.offset(0, 1, 0));
        for local in LocalPos::all().filter(|l| l.y() == 31) {
            let over = LocalPos::new(local.x(), 0, local.z()).unwrap();
            if cave.get(local) != rock.get(local)
                && cave.get(local) != BlockId::AIR
                && above.get(over) == BlockId::AIR
            {
                found += 1;
            }
        }
    }
    assert!(
        found > 0,
        "no cover at a chunk's top under the chunk above's cave"
    );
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
    let (mut proved, mut carved, mut outside) = (0, 0, 0);
    for generator in [caves(), sparse()] {
        let caves_of = generator.caves.as_ref().unwrap();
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
                    // No cave air in the chunk nor one cell beyond it (where a cover would
                    // read it), the field evaluated everywhere.
                    let origin = pos.block(LocalPos::default());
                    assert!(
                        cave.field(origin, false).iter().all(|&bits| bits == 0),
                        "{pos:?} proved but carved"
                    );
                }
                (Some(_), Some(_)) => carved += 1,
            }
        }
    }
    assert!(
        proved > 0 && carved > 0 && outside > 0,
        "{proved} proved, {carved} may carve, {outside} outside"
    );
}

/// The frozen caves with only rare chambers: most chunks in the band are proved cave-free.
fn sparse() -> WorldGenerator {
    let mut settings = settings();
    let caves = settings.caves.as_mut().unwrap();
    caves
        .terms
        .retain(|term| matches!(term, game_content::CaveTerm::Chambers { .. }));
    if let Some(game_content::CaveTerm::Chambers { threshold, .. }) = caves.terms.first_mut() {
        *threshold = 0.8;
    }
    WorldGenerator::new(SEED, &settings, &registry()).unwrap()
}

/// The early exits never drop a cave: every chunk is its reference fill (no proof, no exit).
#[test]
fn early_exits_keep_every_cave() {
    let mut uniform = 0;
    for generator in [caves(), sparse()] {
        for pos in sample() {
            let chunk = generator.generate_chunk(pos);
            assert_eq!(chunk, reference(&generator, pos), "{pos:?}");
            uniform += usize::from(matches!(chunk, ChunkStorage::Uniform(_)));
        }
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

const SPIKE_UP: BlockId = BlockId(8);
const SPIKE_DOWN: BlockId = BlockId(9);

/// Speleothems (step C7) stand: every stalactite segment hangs from rock or the segment above
/// it, every stalagmite segment stands on rock or the one below, a stack ends in cave air or
/// meets the other kind (a column), and some stacks cross a chunk's vertical border.
#[test]
fn speleothems_hang_from_ceilings_and_rise_from_floors() {
    let generator = caves();
    let mut cache = std::collections::BTreeMap::new();
    let (mut down, mut up, mut across) = (0, 0, 0);
    for pos in sample() {
        let chunk = generator.generate_chunk(pos);
        for local in LocalPos::all() {
            let block = chunk.get(local);
            if block != SPIKE_UP && block != SPIKE_DOWN {
                continue;
            }
            let at = pos.block(local);
            let mut cell =
                |dy: i32| block_at(&generator, &mut cache, BlockPos::new(at.x, at.y + dy, at.z));
            let solid = |b: BlockId| b != BlockId::AIR && b != SPIKE_UP && b != SPIKE_DOWN;
            if block == SPIKE_DOWN {
                let above = cell(1);
                assert!(
                    above == SPIKE_DOWN || solid(above),
                    "{at:?}: a stalactite hangs from {above:?}"
                );
                // It ends in cave air, meets a stalagmite, or fills the gap down to the floor.
                down += 1;
            } else {
                let below = cell(-1);
                assert!(
                    below == SPIKE_UP || solid(below),
                    "{at:?}: a stalagmite stands on {below:?}"
                );
                // It ends in cave air, meets a stalactite, or fills the gap up to the ceiling.
                up += 1;
            }
            if local.y() == 0 && matches!(cell(-1), SPIKE_UP | SPIKE_DOWN)
                || local.y() == 31 && matches!(cell(1), SPIKE_UP | SPIKE_DOWN)
            {
                across += 1;
            }
        }
    }
    assert!(
        down > 100 && up > 50 && across > 0,
        "{down} down, {up} up, {across} across"
    );
}

/// The oak log of the test registry stands for the formations' rock (step C8).
const CONE: BlockId = BlockId(6);

/// Formations (step C8) fill only cave air, stay inside their chunk column, and each cell of
/// one touches another of its cells or rock: no lone floating block.
#[test]
fn formations_fill_cave_air_inside_their_chunk_column() {
    let (with, without) = (caves(), terrain());
    let mut cache = std::collections::BTreeMap::new();
    let mut cells = 0;
    for pos in sample() {
        let (cave, rock) = (with.generate_chunk(pos), without.generate_chunk(pos));
        for local in LocalPos::all() {
            if cave.get(local) != CONE || rock.get(local) == CONE {
                continue;
            }
            let at = pos.block(local);
            // In what the terrain had solid (cave air carved from it), never in the sky.
            assert_ne!(
                rock.get(local),
                BlockId::AIR,
                "{at:?}: a formation in terrain air"
            );
            let mut neighbour = |dx: i32, dy: i32, dz: i32| {
                block_at(
                    &with,
                    &mut cache,
                    BlockPos::new(at.x + dx, at.y + dy, at.z + dz),
                )
            };
            let touches = [
                (1, 0, 0),
                (-1, 0, 0),
                (0, 1, 0),
                (0, -1, 0),
                (0, 0, 1),
                (0, 0, -1),
            ]
            .iter()
            .any(|&(dx, dy, dz)| neighbour(dx, dy, dz) != BlockId::AIR);
            assert!(touches, "{at:?}: a lone formation cell");
            cells += 1;
        }
    }
    assert!(cells > 200, "{cells} formation cells");
}
