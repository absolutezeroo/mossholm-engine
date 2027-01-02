use game_content::worldgen::WorldgenSettings;
use game_voxel::{
    BlockFlags, BlockPos, BlockRegistry, ChunkPos, ChunkStorage, LocalPos, registry::BlockDef,
};

use super::*;
use crate::WorldGenerator;

pub(super) const SEED: u64 = 42;

/// The third frozen file: terrain, trees and every cave kind.
pub(super) fn settings() -> WorldgenSettings {
    game_content::worldgen::parse_worldgen(include_str!("../../tests/data/worldgen_caves.ron"))
        .unwrap()
}

pub(crate) fn registry() -> BlockRegistry {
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
        "mossholm_survival:oak_branch[radius=1]",
        "mossholm_survival:oak_branch[radius=2]",
        "mossholm_survival:oak_branch[radius=3]",
        "mossholm_survival:oak_branch[radius=4]",
        "mossholm_survival:oak_branch[radius=5]",
        "mossholm_survival:oak_branch[radius=6]",
        "mossholm_survival:oak_branch[radius=7]",
        "mossholm_survival:oak_branch[radius=8]",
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

pub(super) fn caves() -> WorldGenerator {
    WorldGenerator::new(SEED, &settings(), &registry()).unwrap()
}

/// The same world without its caves.
pub(super) fn terrain() -> WorldGenerator {
    let mut settings = settings();
    settings.caves = None;
    WorldGenerator::new(SEED, &settings, &registry()).unwrap()
}

/// Chunk columns over plains, desert and mountains, and the layers from deep stone to the sky.
pub(super) fn sample() -> Vec<ChunkPos> {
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
pub(super) fn reference(generator: &WorldGenerator, pos: ChunkPos) -> ChunkStorage {
    let columns = generator.column_data(pos);
    let view = generator.feature_view(pos);
    let terrain = generator
        .fill_chunk(pos, &columns, view.as_deref(), None)
        .blocks;
    let mut blocks: Vec<BlockId> = LocalPos::all().map(|local| terrain.get(local)).collect();
    let caves = generator.caves.as_ref().unwrap();
    let rocks = generator.rocks_under(pos).map(|(_, column)| column);
    if let Some(cave) = caves.chunk(pos, &columns, false, generator.entrance(pos).as_ref(), None) {
        caves.apply(
            &cave,
            pos.block(LocalPos::default()),
            &columns,
            rocks.as_deref(),
            None,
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
pub(super) fn block_at(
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
                caves_of.chunk(pos, &columns, false, generator.entrance(pos).as_ref(), None),
                caves_of.chunk(pos, &columns, true, generator.entrance(pos).as_ref(), None),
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
        .retain(|term| matches!(term, game_content::worldgen::CaveTerm::Chambers { .. }));
    if let Some(game_content::worldgen::CaveTerm::Chambers { threshold, .. }) =
        caves.terms.first_mut()
    {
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
        if let game_content::worldgen::CaveTerm::Pillars { threshold, .. } = term {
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
    no_cave_air_where_proved(&caves());
}

pub(super) fn no_cave_air_where_proved(generator: &WorldGenerator) {
    let caves_of = generator.caves.as_ref().unwrap();
    let (mut closed, mut open) = (0, 0);
    for pos in sample() {
        let columns = generator.column_data(pos);
        let Some(cave) =
            caves_of.chunk(pos, &columns, false, generator.entrance(pos).as_ref(), None)
        else {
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

/// Speleothems stand: every stalactite segment hangs from rock or the segment above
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

/// The oak log of the test registry stands for the formations' rock.
const CONE: BlockId = BlockId(6);

/// Formations fill only cave air, and each cell of one touches another of its cells
/// or rock: no lone floating block. (That they stay inside their chunk column and match across
/// chunk borders is the windowless oracle's test.)
#[test]
fn formations_fill_only_cave_air_and_never_float() {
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

/// A band whose bottom lies on a chunk border keeps the floor covers of its lowest caves: the
/// chunk under it holds them in its top layer and is never the deep stone exit (review of C6
/// to C8).
#[test]
fn a_band_bottom_on_a_chunk_border_keeps_its_floor_covers() {
    let mut settings = settings();
    settings.caves.as_mut().unwrap().band.bottom = -192;
    let generator = WorldGenerator::new(SEED, &settings, &registry()).unwrap();
    let mut covered = 0;
    for cz in -6..=6 {
        for cx in -6..=6 {
            // Its top layer is y -193, one under the band.
            let pos = ChunkPos::new(cx, -7, cz);
            let chunk = generator.generate_chunk(pos);
            assert_eq!(chunk, reference(&generator, pos), "{pos:?}");
            covered += usize::from(!matches!(chunk, ChunkStorage::Uniform(_)));
        }
    }
    assert!(covered > 0, "no cover under the band");
}

/// Each block column's cave air from `y0` to `y1` (exclusive) of chunk column `(cx, cz)`, from
/// each chunk's own cells of its field (the output's: proofs skip what they close), with its
/// chunk column's entrance.
fn whole_field(generator: &WorldGenerator, cx: i32, cz: i32, y0: i32, y1: i32) -> Vec<Vec<bool>> {
    let caves = generator.caves.as_ref().unwrap();
    let mut field = vec![vec![false; (y1 - y0) as usize]; COLUMNS];
    for cy in y0.div_euclid(CHUNK_SIZE)..y1.div_euclid(CHUNK_SIZE) {
        let pos = ChunkPos::new(cx, cy, cz);
        let columns = generator.column_data(pos);
        let tube = generator.entrance(pos);
        let Some(chunk) = caves.chunk(pos, &columns, true, tube.as_ref(), None) else {
            continue;
        };
        let origin = pos.block(LocalPos::default());
        for (i, bits) in chunk.field(origin, true).iter().enumerate() {
            for dy in 0..CHUNK_SIZE {
                if bits >> (dy + chunk.reach) & 1 != 0 {
                    field[i][(origin.y + dy - y0) as usize] = true;
                }
            }
        }
    }
    field
}

/// The oracle of the decorations, with no window: from each block column's
/// whole gaps between `y0` and `y1`, the formations (cones merged by their largest key) then
/// the stacks cut to their gap and stopped by an entrance, as the generator's rules say; every
/// cell of a gap whose decorations it knows whole, with the block it must hold. Compared with
/// chunks generated one at a time, it catches a window or a reach too short to see what
/// crosses a chunk border (review of C6 to C8).
fn decorations(
    generator: &WorldGenerator,
    cx: i32,
    cz: i32,
    y0: i32,
    y1: i32,
) -> std::collections::BTreeMap<(usize, i32), BlockId> {
    let caves = generator.caves.as_ref().unwrap();
    let field = whole_field(generator, cx, cz, y0, y1);
    let columns = generator.column_data(ChunkPos::new(cx, 0, cz));
    let rocks = generator.rocks_under(ChunkPos::new(cx, 0, cz));
    let rocks = rocks.map(|(_, column)| column);
    let tube = generator.entrance(ChunkPos::new(cx, 0, cz));
    let in_tube = |i: usize, y: i32| tube.as_ref().is_some_and(|t| t.contains(i, y));
    let air = |i: usize, y: i32| (y0..y1).contains(&y) && field[i][(y - y0) as usize];
    // Every gap: (column, floor, ceiling); `None` for an end outside the range or the sky.
    let mut gaps = Vec::new();
    for i in 0..COLUMNS {
        let mut y = y0;
        while y < y1 {
            if !air(i, y) {
                y += 1;
                continue;
            }
            let mut top = y;
            while air(i, top + 1) {
                top += 1;
            }
            let floor = (y > y0).then_some(y - 1);
            let ceiling = (top + 1 < y1 && top < columns.columns[i].height).then_some(top + 1);
            gaps.push((i, floor, ceiling, y, top));
            y = top + 1;
        }
    }
    let origin = ChunkPos::new(cx, 0, cz).block(LocalPos::default());
    let mut cones: std::collections::BTreeMap<(usize, i32), (u64, BlockId)> = Default::default();
    for &(i, floor, ceiling, _, _) in &gaps {
        let above = Above::of(&columns.columns[i], rocks.as_deref(), i);
        let (lx, lz) = ((i % 32) as i32, (i / 32) as i32);
        let gap = match (floor, ceiling) {
            (Some(f), Some(c)) => c - f - 1,
            _ => i32::MAX / 2,
        };
        for (anchor, surface) in [(floor, CaveSurface::Floor), (ceiling, CaveSurface::Ceiling)] {
            let Some(anchor) = anchor else { continue };
            let Some((formation, radius, height, key)) =
                caves.formation_at(&above, anchor, origin.x + lx, origin.z + lz, surface)
            else {
                continue;
            };
            let inside = |v: i32| radius <= v && v < CHUNK_SIZE - radius;
            if !(inside(lx) && inside(lz)) {
                continue;
            }
            let height = height.min(gap);
            let step = if surface == CaveSurface::Floor { 1 } else { -1 };
            for level in -2..=height {
                let width = if level <= height / 5 {
                    radius
                } else if level <= 3 * height / 5 {
                    radius - 1
                } else {
                    0
                };
                let at = anchor + step * level;
                for dz in -width..=width {
                    for dx in -width..=width {
                        if width > 1 && dx.abs() == width && dz.abs() == width {
                            continue;
                        }
                        let j = ((lx + dx) + 32 * (lz + dz)) as usize;
                        if air(j, at) && !in_tube(j, at) {
                            let cell = cones.entry((j, at)).or_insert((0, BlockId::AIR));
                            if key > cell.0 {
                                *cell = (key, formation.block);
                            }
                        }
                    }
                }
            }
        }
    }
    let mut expected = std::collections::BTreeMap::new();
    for &(i, floor, ceiling, bottom, top) in &gaps {
        // Only a gap whose ends and whose neighbours' cones the range holds whole.
        let (Some(floor), Some(ceiling)) = (floor, ceiling) else {
            continue;
        };
        if floor < y0 + 16 || ceiling > y1 - 16 {
            continue;
        }
        let above = Above::of(&columns.columns[i], rocks.as_deref(), i);
        let (x, z) = (origin.x + (i % 32) as i32, origin.z + (i / 32) as i32);
        let gap = top - floor;
        let mut cells: std::collections::BTreeMap<i32, BlockId> = (bottom..=top)
            .map(|y| {
                let cone = cones.get(&(i, y)).map_or(BlockId::AIR, |c| c.1);
                (y, cone)
            })
            .collect();
        let hang = caves
            .column_at(&above, ceiling, x, z, CaveSurface::Ceiling)
            .map(|(deco, length)| (deco.top, length.min(gap)));
        let hung = hang.map_or(0, |(_, length)| length);
        let rise = caves
            .column_at(&above, floor, x, z, CaveSurface::Floor)
            .map(|(deco, length)| (deco.bottom, length.min(gap - hung)));
        let mut write = |y: i32, block: BlockId| {
            if let Some(cell) = cells.get_mut(&y)
                && *cell == BlockId::AIR
            {
                *cell = block;
            }
        };
        if let Some((block, length)) = hang {
            for k in (1..=length).take_while(|&k| !in_tube(i, ceiling - k)) {
                write(ceiling - k, block);
            }
        }
        if let Some((block, length)) = rise {
            for k in (1..=length).take_while(|&k| !in_tube(i, floor + k)) {
                write(floor + k, block);
            }
        }
        expected.extend(cells.into_iter().map(|(y, block)| ((i, y), block)));
    }
    expected
}

/// Stacks and cones crossing chunk borders are what the windowless oracle says, cell for
/// cell, in every chunk they cross (a reach too short, a gap end misjudged, a cone cut at a
/// border all show).
#[test]
fn decorations_across_chunk_borders_match_the_windowless_oracle() {
    // The frozen file, and the same with a stack on every ceiling and floor and many cones:
    // short gaps where a stalactite cuts the stalagmite below it come often.
    let mut dense = settings();
    for biome in &mut dense.caves.as_mut().unwrap().biomes {
        for column in &mut biome.columns {
            column.chance = 1.0;
        }
        for formation in &mut biome.formations {
            formation.chance = 0.05;
        }
    }
    let dense = WorldGenerator::new(SEED, &dense, &registry()).unwrap();
    for generator in [caves(), dense] {
        check_decorations(&generator);
    }
}

fn check_decorations(generator: &WorldGenerator) {
    let (y0, y1) = (-8 * CHUNK_SIZE, 0);
    let (mut stacks, mut cones, mut cells) = (0, 0, 0);
    let mut cache = std::collections::BTreeMap::new();
    for (cx, cz) in [(0, 0), (-1, -1), (2, -2), (5, 5), (-3, 4)] {
        let origin = ChunkPos::new(cx, 0, cz).block(LocalPos::default());
        for ((i, y), block) in decorations(generator, cx, cz, y0, y1) {
            let at = BlockPos::new(origin.x + (i % 32) as i32, y, origin.z + (i / 32) as i32);
            assert_eq!(block_at(generator, &mut cache, at), block, "{at:?}");
            stacks += usize::from(matches!(block, SPIKE_UP | SPIKE_DOWN));
            cones += usize::from(block == CONE);
            cells += 1;
        }
    }
    assert!(
        stacks > 100 && cones > 100 && cells > 10_000,
        "{stacks} stack cells, {cones} cone cells, {cells} cells"
    );
}

/// The biome of a block asked alone (the debug overlay) is the one that covers the caves of its
/// chunk, in a course and beside it too: its depth is counted from the same top. The beds are dry
/// here: what holds a fluid may stand higher.
#[test]
fn a_block_alone_has_the_cave_biome_its_chunk_has() {
    let (land, middles) = crate::courses::tests::wide();
    let settings = WorldgenSettings {
        caves: settings().caves,
        ..land
    };
    let generator = WorldGenerator::new(SEED, &settings, &registry()).unwrap();
    let caves = generator.caves.as_ref().unwrap();
    // Both sides of every depth window's ends, and above the ground.
    let ends = caves.biomes.iter().flat_map(|b| [b.depth.0, b.depth.1]);
    let depths: Vec<i32> = ends.flat_map(|d| [d - 1, d, d + 1]).chain([-1]).collect();
    let mut met = vec![0_usize; caves.biomes.len() + 1];
    let mut in_a_course = 0;
    for &(x, z) in middles.iter().take(20) {
        for x in (x - 60..x + 60).step_by(7) {
            let column = generator.column(x, z);
            in_a_course +=
                usize::from(generator.estimate(x, z).course_level > Some(settings.sea_level));
            let alone = generator.sampler.climate_and_top(x, z);
            assert_eq!(alone, (column.climate, column.height), "({x}, {z})");
            for depth in &depths {
                let y = column.height - depth;
                let expected = caves.biome_index(&Above::of(&column, None, 0), y);
                assert_eq!(
                    generator.cave_biome_at(x, y, z),
                    expected,
                    "({x}, {y}, {z})"
                );
                met[expected.map_or(0, |index| index + 1)] += 1;
            }
        }
    }
    assert!(in_a_course > 10, "{in_a_course}");
    assert!(met.iter().all(|&n| n > 0), "{met:?}");
}

/// What a formation was before its outline became a setting: whole over its first fifth, one
/// block less up to three fifths, then one column.
#[test]
fn a_formation_keeps_its_outline_unless_told() {
    let shape = |tiers: &[(f32, i32)]| Formation {
        block: BlockId::AIR,
        from: CaveSurface::Floor,
        radius: (1, 3),
        height: (1, 8),
        tiers: tiers.into(),
        sunk: 2,
        chance: 1.0,
        salt: 0,
    };
    let cone = shape(&[(0.2, 0), (0.6, 1)]);
    let pillar = shape(&[(1.0, 0)]);
    for (radius, height) in (1..=3).flat_map(|r| (1..=8).map(move |h| (r, h))) {
        for level in -2..=height {
            let before = if level <= height / 5 {
                radius
            } else if level <= 3 * height / 5 {
                radius - 1
            } else {
                0
            };
            assert_eq!(cone.width(level, radius, height), before);
            assert_eq!(pillar.width(level, radius, height), radius);
        }
    }
}
