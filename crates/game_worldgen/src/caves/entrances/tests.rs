use std::collections::{BTreeMap, BTreeSet, VecDeque};

use game_content::worldgen::{CaveEntrances, CaveLength};
use game_voxel::{BlockId, BlockPos, CHUNK_SIZE, ChunkPos, ChunkStorage, LocalPos};

use crate::WorldGenerator;
use crate::caves::tests::{SEED, block_at, caves, reference, registry, settings};
use crate::column::COLUMNS;

const LOG: BlockId = BlockId(6);

/// The frozen caves file with dense entrances: a site in every chunk column, all kept that
/// find a cave.
fn entrances() -> WorldGenerator {
    with_entrances(settings())
}

/// The same entrances over tunnels only: the descents cross chunks the caves alone
/// would leave uniform stone.
fn sparse_entrances() -> WorldGenerator {
    let mut settings = settings();
    let caves = settings.caves.as_mut().unwrap();
    caves
        .terms
        .retain(|term| matches!(term, game_content::worldgen::CaveTerm::Tunnels { .. }));
    // Without biomes a chunk reads no cell beyond itself: rock between the surface and the
    // band is proved cave-free chunk by chunk.
    caves.biomes.clear();
    with_entrances(settings)
}

fn with_entrances(mut settings: game_content::worldgen::WorldgenSettings) -> WorldGenerator {
    settings.caves.as_mut().unwrap().entrances = Some(CaveEntrances {
        cell: 32,
        chance: 1.0,
        mouth: CaveLength { min: 2, max: 4 },
        throat: CaveLength { min: 2, max: 3 },
        slope: 0.8,
        min_run: 6,
        depth: CaveLength { min: 4, max: 16 },
        search: 48,
        above_sea: -256,
        max_slope: 16,
        salt: "test:entrances".to_owned(),
    });
    WorldGenerator::new(SEED, &settings, &registry()).unwrap()
}

/// The chunk columns of the test area holding an entrance.
fn sited(generator: &WorldGenerator) -> Vec<(i32, i32)> {
    let sites: Vec<(i32, i32)> = (-5..=5)
        .flat_map(|cz| (-5..=5).map(move |cx| (cx, cz)))
        .filter(|&(cx, cz)| generator.entrance(ChunkPos::new(cx, 0, cz)).is_some())
        .collect();
    assert!(sites.len() >= 8, "{} entrances", sites.len());
    sites
}

/// Every entrance opens at the surface and leads, through air, to the caves' own air (air in
/// the world without entrances, under its column's terrain top).
#[test]
fn every_entrance_leads_from_the_sky_into_a_cave() {
    let (with, sealed) = (entrances(), caves());
    let (mut cache, mut sealed_cache) = (BTreeMap::new(), BTreeMap::new());
    for (cx, cz) in sited(&with) {
        let chunk = ChunkPos::new(cx, 0, cz);
        let tube = with.entrance(chunk).unwrap();
        let columns = with.column_data(chunk);
        let origin = chunk.block(LocalPos::default());
        let mouths: Vec<usize> = (0..COLUMNS).filter(|&i| tube.breaches(i)).collect();
        assert!(!mouths.is_empty(), "({cx}, {cz}): no mouth");
        // A flood through air inside the chunk column, from a breached column's top cell.
        let start = mouths[0];
        let at = |i: usize, y: i32| {
            BlockPos::new(origin.x + (i % 32) as i32, y, origin.z + (i / 32) as i32)
        };
        let first = at(start, columns.columns[start].height);
        let mut seen = BTreeSet::from([(first.x, first.y, first.z)]);
        let mut queue = VecDeque::from([first]);
        let mut reached = false;
        while let Some(p) = queue.pop_front() {
            let (lx, lz) = (p.x - origin.x, p.z - origin.z);
            let height = columns.columns[(lx + 32 * lz) as usize].height;
            if p.y < height && block_at(&sealed, &mut sealed_cache, p) == BlockId::AIR {
                reached = true;
                break;
            }
            for (dx, dy, dz) in [
                (1, 0, 0),
                (-1, 0, 0),
                (0, 1, 0),
                (0, -1, 0),
                (0, 0, 1),
                (0, 0, -1),
            ] {
                let n = BlockPos::new(p.x + dx, p.y + dy, p.z + dz);
                let (nx, nz) = (n.x - origin.x, n.z - origin.z);
                let inside = (0..CHUNK_SIZE).contains(&nx) && (0..CHUNK_SIZE).contains(&nz);
                // Through the descent's legs only (open air where a leg crosses a valley).
                if !inside
                    || !tube.in_legs((nx + 32 * nz) as usize, n.y)
                    || !seen.insert((n.x, n.y, n.z))
                {
                    continue;
                }
                if block_at(&with, &mut cache, n) == BlockId::AIR {
                    queue.push_back(n);
                }
            }
        }
        assert!(reached, "({cx}, {cz}): the entrance leads to no cave");
    }
}

/// The tops the server's sky predicts from and the spawn reads are the generated ones, every
/// breached column included (found by scanning the generated chunks from the sky down).
#[test]
fn breached_tops_are_the_generated_ones() {
    let with = entrances();
    let mut cache = BTreeMap::new();
    let mut breached = 0;
    for (cx, cz) in sited(&with) {
        let chunk = ChunkPos::new(cx, 0, cz);
        let tube = with.entrance(chunk).unwrap();
        let (sky, any) = (with.column_tops(cx, cz), with.feature_tops(cx, cz));
        let origin = chunk.block(LocalPos::default());
        let columns = with.column_data(chunk);
        for i in 0..COLUMNS {
            let (x, z) = (origin.x + (i % 32) as i32, origin.z + (i / 32) as i32);
            // Every block of the test registry stops the sky.
            let mut y = any[i].max(columns.columns[i].height) + 40;
            while block_at(&with, &mut cache, BlockPos::new(x, y, z)) == BlockId::AIR {
                y -= 1;
            }
            assert_eq!((sky[i], any[i]), (y, y), "({x}, {z})");
            // A breached top may hold a decoration again (a formation's cell on a ledge).
            if tube.breaches(i) && y < columns.columns[i].height {
                breached += 1;
            }
        }
    }
    assert!(breached > 20, "{breached} breached columns");
}

/// No tree stands on a breached column (its anchor's ground is carved away), and the tops of
/// every column a tree grows on are its own.
#[test]
fn no_tree_stands_in_an_entrance() {
    let with = entrances();
    let mut cache = BTreeMap::new();
    for (cx, cz) in sited(&with) {
        let chunk = ChunkPos::new(cx, 0, cz);
        let tube = with.entrance(chunk).unwrap();
        let origin = chunk.block(LocalPos::default());
        let columns = with.column_data(chunk);
        for i in (0..COLUMNS).filter(|&i| tube.breaches(i)) {
            let (x, z) = (origin.x + (i % 32) as i32, origin.z + (i / 32) as i32);
            let above = BlockPos::new(x, columns.columns[i].height + 1, z);
            assert_ne!(
                block_at(&with, &mut cache, above),
                LOG,
                "{above:?}: a trunk in a hole"
            );
        }
    }
}

/// Entrance chunks with every exit equal the reference fill, chunks the caves alone would
/// leave uniform stone included, and their bytes do not depend on the order chunks are
/// generated in nor on the caches.
#[test]
fn entrances_keep_the_exits_and_the_order() {
    let mut tube_only = 0;
    for (with, again) in [
        (entrances(), entrances().with_column_cache(1)),
        (sparse_entrances(), sparse_entrances().with_column_cache(1)),
    ] {
        tube_only += check_exits_and_order(&with, &again);
    }
    assert!(tube_only > 0, "no chunk holds an entrance alone");
}

/// Checks `with`'s entrance chunks against the reference and against `again` generating them
/// backwards; returns how many hold an entrance in rock the caves alone prove cave-free.
fn check_exits_and_order(with: &WorldGenerator, again: &WorldGenerator) -> usize {
    let caves_of = with.caves.as_ref().unwrap();
    let mut chunks = Vec::new();
    let mut tube_only = 0;
    let sites: Vec<(i32, i32)> = (-8..=8)
        .flat_map(|cz| (-8..=8).map(move |cx| (cx, cz)))
        .filter(|&(cx, cz)| with.entrance(ChunkPos::new(cx, 0, cz)).is_some())
        .collect();
    assert!(!sites.is_empty());
    for (cx, cz) in sites {
        let tube = with.entrance(ChunkPos::new(cx, 0, cz)).unwrap();
        let (lo, hi) = (
            tube.y_lo.div_euclid(CHUNK_SIZE),
            tube.y_hi.div_euclid(CHUNK_SIZE),
        );
        for cy in lo..=hi {
            let pos = ChunkPos::new(cx, cy, cz);
            let columns = with.column_data(pos);
            // A chunk the caves alone prove cave-free: only the entrance carves it.
            tube_only += usize::from(caves_of.chunk(pos, &columns, true, None, None).is_none());
            chunks.push(pos);
        }
    }
    let expected: Vec<ChunkStorage> = chunks.iter().map(|&p| with.generate_chunk(p)).collect();
    for (pos, chunk) in chunks.iter().zip(&expected) {
        assert_eq!(chunk, &reference(with, *pos), "{pos:?}");
    }
    for (pos, chunk) in chunks.iter().zip(&expected).rev() {
        assert_eq!(&again.generate_chunk(*pos), chunk, "{pos:?}");
    }
    tube_only
}
