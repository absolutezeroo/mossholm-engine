//! `cargo bench -p game_voxel --bench light`: `flood_light` over the 64³ region a mesh job
//! lights (ADR 0042: the chunk and 16 cells beyond each face). The decision's
//! measurement: if the light more than doubles the median mesh job (`--bench greedy`), the
//! client keeps per-chunk light instead (ADR 0042, Confirmation). Prints each fixture's lit
//! cells first (deterministic).

#![expect(clippy::expect_used, reason = "a bench without its fixture cannot run")]

use divan::{Bencher, black_box};
use game_voxel::light::{Emission, LightCell, LightRegion, flood_light};

const SIDE: usize = 64;

/// A fixed xorshift: the fixtures are the same on every run and machine.
struct Noise(u64);

impl Noise {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
}

fn torch() -> LightCell {
    LightCell {
        occludes: 0,
        emission: Emission::of_level(14, [255, 170, 90]).expect("a valid level"),
        ..LightCell::CLEAR
    }
}

/// The region from `cell(x, y, z)`, the sky `open` above every column.
fn region(open: bool, mut cell: impl FnMut(usize, usize, usize) -> LightCell) -> LightRegion {
    let mut cells = Vec::with_capacity(SIDE * SIDE * SIDE);
    for y in 0..SIDE {
        for z in 0..SIDE {
            for x in 0..SIDE {
                cells.push(cell(x, y, z));
            }
        }
    }
    LightRegion::new([SIDE; 3], cells, vec![open; SIDE * SIDE])
        .expect("the region's lists fit its size")
}

/// `torches` torches at random cells of `region`'s air, by `seed`.
fn with_torches(
    open: bool,
    torches: usize,
    seed: u64,
    mut base: impl FnMut(usize, usize, usize) -> LightCell,
) -> LightRegion {
    let mut noise = Noise(seed);
    let mut chosen = std::collections::BTreeSet::new();
    while chosen.len() < torches {
        let n = noise.next() as usize;
        chosen.insert((n % SIDE, n / SIDE % SIDE, n / (SIDE * SIDE) % SIDE));
    }
    region(open, |x, y, z| {
        if chosen.contains(&(x, y, z)) {
            torch()
        } else {
            base(x, y, z)
        }
    })
}

fn fixtures() -> Vec<(&'static str, LightRegion)> {
    // Caves: about a fifth of the cells air, the rest stone.
    let caves = |seed: u64| {
        let mut noise = Noise(seed);
        let air: Vec<bool> = (0..SIDE * SIDE * SIDE)
            .map(|_| noise.next().is_multiple_of(5))
            .collect();
        move |x: usize, y: usize, z: usize| {
            if air[x + z * SIDE + y * SIDE * SIDE] {
                LightCell::CLEAR
            } else {
                LightCell::BLOCKING
            }
        }
    };
    let ground = |_: usize, y: usize, _: usize| {
        if y < SIDE / 2 {
            LightCell::BLOCKING
        } else {
            LightCell::CLEAR
        }
    };
    vec![
        ("open_sky", region(true, |_, _, _| LightCell::CLEAR)),
        ("surface_20_torches", with_torches(true, 20, 7, ground)),
        ("caves_10_torches", with_torches(false, 10, 11, caves(3))),
        (
            "open_air_100_torches",
            with_torches(false, 100, 13, |_, _, _| LightCell::CLEAR),
        ),
        ("caves_100_torches", with_torches(false, 100, 17, caves(5))),
    ]
}

fn main() {
    for (name, region) in fixtures() {
        let lit = flood_light(&region)
            .iter()
            .filter(|cell| **cell != [0; 4])
            .count();
        eprintln!("{name}: {lit} lit cells of {}", SIDE * SIDE * SIDE);
    }
    divan::main();
}

#[divan::bench(args = ["open_sky", "surface_20_torches", "caves_10_torches", "open_air_100_torches", "caves_100_torches"])]
fn flood(bencher: Bencher<'_, '_>, name: &str) {
    let region = fixtures()
        .into_iter()
        .find(|(fixture, _)| *fixture == name)
        .map(|(_, region)| region)
        .expect("every argument is a fixture");
    bencher.bench_local(|| flood_light(black_box(&region)));
}

/// Chunks of cells for the engine (ADR 0042 amendment): what a client holds.
#[derive(Clone, Default)]
struct Cells(std::collections::BTreeMap<game_voxel::ChunkPos, Vec<LightCell>>);

impl game_voxel::light::CellSource for Cells {
    fn cell(&mut self, pos: game_voxel::BlockPos) -> Option<LightCell> {
        let (chunk, local) = pos.split();
        self.0.get(&chunk)?.get(local.index()).copied()
    }
}

/// 27 chunks around the origin, each from `cell(world x, y, z)`; the centre chunk not yet
/// arrived in the engine.
fn engine_world(
    cell: impl Fn(i32, i32, i32) -> LightCell,
) -> (Cells, game_voxel::light::LightWorld) {
    let mut cells = Cells::default();
    let centre = game_voxel::ChunkPos::new(0, 0, 0);
    for chunk in centre.neighbourhood() {
        let blocks = game_voxel::LocalPos::all()
            .map(|local| {
                let pos = chunk.block(local);
                cell(pos.x, pos.y, pos.z)
            })
            .collect();
        cells.0.insert(chunk, blocks);
    }
    let mut world = game_voxel::light::LightWorld::default();
    for chunk in centre.neighbourhood() {
        if chunk != centre {
            world.arrive_cells(chunk, game_voxel::chunk::ColumnMask::EMPTY, &mut cells);
        }
    }
    (cells, world)
}

/// A torch every `every` cells of the centre chunk's air, else `base`.
fn engine_fixture(name: &str) -> (Cells, game_voxel::light::LightWorld) {
    let torch_at = |x: i32, y: i32, z: i32, every: i32| {
        (0..32).contains(&x)
            && (0..32).contains(&y)
            && (0..32).contains(&z)
            && (x + 3 * y + 7 * z).rem_euclid(every) == 0
    };
    match name {
        "air_no_torch" => engine_world(|_, _, _| LightCell::CLEAR),
        "air_100_torches" => engine_world(|x, y, z| {
            if torch_at(x, y, z, 328) {
                torch()
            } else {
                LightCell::CLEAR
            }
        }),
        "caves_100_torches" => engine_world(|x, y, z| {
            let air = (x * 31 + y * 17 + z * 7).rem_euclid(5) == 0;
            if torch_at(x, y, z, 328) {
                torch()
            } else if air {
                LightCell::CLEAR
            } else {
                LightCell::BLOCKING
            }
        }),
        _ => engine_world(|_, _, _| LightCell::BLOCKING),
    }
}

#[divan::bench(args = ["air_no_torch", "air_100_torches", "caves_100_torches"])]
fn engine_arrive(bencher: Bencher<'_, '_>, name: &str) {
    let (mut cells, world) = engine_fixture(name);
    let centre = game_voxel::ChunkPos::new(0, 0, 0);
    bencher
        .with_inputs(|| world.clone())
        .bench_local_values(|mut world| {
            world.arrive_cells(
                centre,
                game_voxel::chunk::ColumnMask::EMPTY,
                black_box(&mut cells),
            );
            world
        });
}

/// One torch put out in a lit chunk, then the engine's update (the edit's cost).
#[divan::bench(args = ["air_100_torches", "caves_100_torches"])]
fn engine_change(bencher: Bencher<'_, '_>, name: &str) {
    let (mut cells, mut world) = engine_fixture(name);
    let centre = game_voxel::ChunkPos::new(0, 0, 0);
    world.arrive_cells(centre, game_voxel::chunk::ColumnMask::EMPTY, &mut cells);
    let at = game_voxel::BlockPos::new(0, 0, 0);
    let old = torch();
    if let Some(chunk) = cells.0.get_mut(&centre)
        && let Some(cell) = chunk.first_mut()
    {
        *cell = LightCell::CLEAR;
    }
    bencher
        .with_inputs(|| world.clone())
        .bench_local_values(|mut world| {
            world.change_cells(at, old, black_box(&mut cells));
            world
        });
}

#[path = "support/fixtures.rs"]
mod fixtures;

/// The game's path for flying over terrain: 27 chunks without a lamp (stone below y 0, air
/// above), the centre one arriving, then leaving.
struct Terrain(std::collections::BTreeMap<game_voxel::ChunkPos, game_voxel::ChunkStorage>);

impl game_voxel::light::ChunkSource for Terrain {
    fn chunk(&self, pos: game_voxel::ChunkPos) -> Option<game_voxel::light::ChunkCells<'_>> {
        self.0
            .get(&pos)
            .map(|blocks| game_voxel::light::ChunkCells {
                blocks,
                seconds: None,
                fluids: None,
            })
    }
}

fn terrain() -> (
    Terrain,
    game_voxel::BlockRegistry,
    game_voxel::light::LightWorld,
) {
    let registry = fixtures::opaque_registry(&["bench:stone"]);
    let centre = game_voxel::ChunkPos::new(0, 0, 0);
    let chunks = Terrain(
        centre
            .neighbourhood()
            .into_iter()
            .map(|pos| {
                let fill = if pos.y < 0 {
                    game_voxel::BlockId(1)
                } else {
                    game_voxel::BlockId::AIR
                };
                (pos, game_voxel::ChunkStorage::from_fn(|_| fill))
            })
            .collect(),
    );
    let mut world = game_voxel::light::LightWorld::default();
    for pos in centre.neighbourhood() {
        if pos != centre {
            world.arrive(pos, game_voxel::chunk::ColumnMask::FULL, &chunks, &registry);
        }
    }
    (chunks, registry, world)
}

#[divan::bench]
fn flying_arrive(bencher: Bencher<'_, '_>) {
    let (chunks, registry, world) = terrain();
    let centre = game_voxel::ChunkPos::new(0, 0, 0);
    bencher
        .with_inputs(|| world.clone())
        .bench_local_values(|mut world| {
            world.arrive(
                centre,
                game_voxel::chunk::ColumnMask::FULL,
                black_box(&chunks),
                &registry,
            );
            world
        });
}

#[divan::bench]
fn flying_leave(bencher: Bencher<'_, '_>) {
    let (chunks, registry, mut world) = terrain();
    let centre = game_voxel::ChunkPos::new(0, 0, 0);
    world.arrive(
        centre,
        game_voxel::chunk::ColumnMask::FULL,
        &chunks,
        &registry,
    );
    bencher
        .with_inputs(|| world.clone())
        .bench_local_values(|mut world| {
            world.leave(centre, black_box(&chunks), &registry);
            world
        });
}

/// The worst arrival a server can send (review of L4b-2): a chunk made only of lamps, among
/// chunks of air, the game's path.
#[divan::bench]
fn lamp_chunk_arrive(bencher: Bencher<'_, '_>) {
    let mut defs = vec![game_voxel::registry::BlockDef {
        name: game_voxel::AIR_NAME.to_owned(),
        flags: game_voxel::BlockFlags::default(),
        color: [0; 3],
    }];
    defs.push(game_voxel::registry::BlockDef {
        name: "bench:lamp".to_owned(),
        flags: game_voxel::BlockFlags::SOLID.union(game_voxel::BlockFlags::OPAQUE),
        color: [0; 3],
    });
    let typed = |name: &str, light: Vec<Emission>| game_voxel::registry::BlockTypeDef {
        name: name.to_owned(),
        light,
        ..game_voxel::registry::BlockTypeDef::default()
    };
    let registry = game_voxel::BlockRegistry::with_types(
        defs,
        vec![
            typed(game_voxel::AIR_NAME, Vec::new()),
            typed(
                "bench:lamp",
                vec![Emission::new(15, 12, 9).expect("valid levels")],
            ),
        ],
    )
    .expect("a valid registry");
    let centre = game_voxel::ChunkPos::new(0, 0, 0);
    let chunks = Terrain(
        centre
            .neighbourhood()
            .into_iter()
            .map(|pos| {
                let fill = if pos == centre {
                    game_voxel::BlockId(1)
                } else {
                    game_voxel::BlockId::AIR
                };
                (pos, game_voxel::ChunkStorage::from_fn(|_| fill))
            })
            .collect(),
    );
    let mut world = game_voxel::light::LightWorld::default();
    for pos in centre.neighbourhood() {
        if pos != centre {
            world.arrive(pos, game_voxel::chunk::ColumnMask::FULL, &chunks, &registry);
        }
    }
    bencher
        .with_inputs(|| world.clone())
        .bench_local_values(|mut world| {
            world.arrive(
                centre,
                game_voxel::chunk::ColumnMask::FULL,
                black_box(&chunks),
                &registry,
            );
            world
        });
}

/// A surface chunk arriving under the open sky (the common case when walking or flying low):
/// bumpy stone ground in its lower half, air above, its neighbours the same, the game's path.
#[divan::bench]
fn surface_arrive(bencher: Bencher<'_, '_>) {
    let registry = fixtures::opaque_registry(&["bench:stone"]);
    let centre = game_voxel::ChunkPos::new(0, 0, 0);
    let ground = |pos: game_voxel::BlockPos| {
        let height = 12 + (pos.x * 7 + pos.z * 13).rem_euclid(9);
        if pos.y < height {
            game_voxel::BlockId(1)
        } else {
            game_voxel::BlockId::AIR
        }
    };
    let chunks = Terrain(
        centre
            .neighbourhood()
            .into_iter()
            .map(|pos| {
                (
                    pos,
                    game_voxel::ChunkStorage::from_fn(|local| ground(pos.block(local))),
                )
            })
            .collect(),
    );
    let mut world = game_voxel::light::LightWorld::default();
    // From the top down, as a stack is streamed from the sky (each top open, then covered).
    let mut order: Vec<game_voxel::ChunkPos> = centre.neighbourhood().to_vec();
    order.sort_by_key(|pos| std::cmp::Reverse(pos.y));
    for pos in order.into_iter().filter(|&pos| pos != centre) {
        world.arrive(pos, game_voxel::chunk::ColumnMask::FULL, &chunks, &registry);
    }
    bencher
        .with_inputs(|| world.clone())
        .bench_local_values(|mut world| {
            world.arrive(
                centre,
                game_voxel::chunk::ColumnMask::FULL,
                black_box(&chunks),
                &registry,
            );
            world
        });
}

/// A wood's surface chunk arriving under the open sky (review of W5 T1): the bumpy ground of
/// `surface_arrive` under oaks every 8 blocks (a trunk of 5 logs, a 5 × 5 × 3 crown of leaves
/// capping the sky at 11), so the sky under the crowns floods instead of filling columns.
#[divan::bench]
fn canopy_arrive(bencher: Bencher<'_, '_>) {
    let def = |name: &str, flags: game_voxel::BlockFlags| game_voxel::registry::BlockDef {
        name: name.to_owned(),
        flags,
        color: [0; 3],
    };
    let typed = |name: &str, sky_cap: Option<u8>| game_voxel::registry::BlockTypeDef {
        name: name.to_owned(),
        sky_cap,
        ..game_voxel::registry::BlockTypeDef::default()
    };
    let opaque = game_voxel::BlockFlags::SOLID.union(game_voxel::BlockFlags::OPAQUE);
    let registry = game_voxel::BlockRegistry::with_types(
        vec![
            def(game_voxel::AIR_NAME, game_voxel::BlockFlags::default()),
            def("bench:stone", opaque),
            def("bench:log", opaque),
            def("bench:leaves", game_voxel::BlockFlags::SOLID),
        ],
        vec![
            typed(game_voxel::AIR_NAME, None),
            typed("bench:stone", None),
            typed("bench:log", None),
            typed("bench:leaves", Some(11)),
        ],
    )
    .expect("a valid registry");
    let (stone, log, leaves) = (
        game_voxel::BlockId(1),
        game_voxel::BlockId(2),
        game_voxel::BlockId(3),
    );
    let centre = game_voxel::ChunkPos::new(0, 0, 0);
    // A flat ground at 12 (trees need a known top), trunks on a grid of 8, crowns at 15 to 17.
    let block = |pos: game_voxel::BlockPos| {
        let (gx, gz) = (pos.x.rem_euclid(8), pos.z.rem_euclid(8));
        let (dx, dz) = ((gx - 4).abs(), (gz - 4).abs());
        if pos.y < 12 {
            stone
        } else if (dx, dz) == (0, 0) && pos.y < 17 {
            log
        } else if (15..18).contains(&pos.y) && dx <= 2 && dz <= 2 {
            leaves
        } else {
            game_voxel::BlockId::AIR
        }
    };
    let chunks = Terrain(
        centre
            .neighbourhood()
            .into_iter()
            .map(|pos| {
                (
                    pos,
                    game_voxel::ChunkStorage::from_fn(|local| block(pos.block(local))),
                )
            })
            .collect(),
    );
    let mut world = game_voxel::light::LightWorld::default();
    let mut order: Vec<game_voxel::ChunkPos> = centre.neighbourhood().to_vec();
    order.sort_by_key(|pos| std::cmp::Reverse(pos.y));
    for pos in order.into_iter().filter(|&pos| pos != centre) {
        world.arrive(pos, game_voxel::chunk::ColumnMask::FULL, &chunks, &registry);
    }
    bencher
        .with_inputs(|| world.clone())
        .bench_local_values(|mut world| {
            world.arrive(
                centre,
                game_voxel::chunk::ColumnMask::FULL,
                black_box(&chunks),
                &registry,
            );
            world
        });
}

/// A sea's surface chunk arriving under the open sky (ADR 0047): bumpy ground at
/// 2 to 10, fluid up to 27, air above, its neighbours the same. What light under a fluid costs:
///
/// - `dry`: the same ground without fluid, the sky filling its columns;
/// - `flat`: the fluid's one `sky_cap` whatever the depth, what the game does;
/// - `per_depth`: a level lost per cell of depth, Minecraft's rule, drawn here with a cap per
///   depth (the levels are those of an attenuation; the engine has no such rule).
#[divan::bench(args = ["dry", "flat", "per_depth"])]
fn ocean_arrive(bencher: Bencher<'_, '_>, under: &str) {
    const SURFACE: i32 = 28;
    let def = |name: String, flags: game_voxel::BlockFlags| game_voxel::registry::BlockDef {
        name,
        flags,
        color: [0; 3],
    };
    let typed = |name: String, sky_cap: Option<u8>| game_voxel::registry::BlockTypeDef {
        name,
        sky_cap,
        ..game_voxel::registry::BlockTypeDef::default()
    };
    let opaque = game_voxel::BlockFlags::SOLID.union(game_voxel::BlockFlags::OPAQUE);
    // Air, the ground, then a fluid's stand-in per cap, 1 to 14.
    let fluid = |cap: u8| format!("bench:fluid_{cap}");
    let clear = game_voxel::BlockFlags::default();
    let registry = game_voxel::BlockRegistry::with_types(
        [
            def(game_voxel::AIR_NAME.to_owned(), clear),
            def("bench:stone".to_owned(), opaque),
        ]
        .into_iter()
        .chain((1..15).map(|cap| def(fluid(cap), clear)))
        .collect(),
        [
            typed(game_voxel::AIR_NAME.to_owned(), None),
            typed("bench:stone".to_owned(), None),
        ]
        .into_iter()
        .chain((1..15).map(|cap| typed(fluid(cap), Some(cap))))
        .collect(),
    )
    .expect("a valid registry");
    let block = |pos: game_voxel::BlockPos| {
        let ground = 2 + (pos.x * 7 + pos.z * 13).rem_euclid(9);
        let cap = match under {
            "flat" => 12,
            _ => (15 - (SURFACE - pos.y)).clamp(1, 14),
        };
        if pos.y < ground {
            game_voxel::BlockId(1)
        } else if pos.y < SURFACE && under != "dry" {
            game_voxel::BlockId(1 + cap as u16)
        } else {
            game_voxel::BlockId::AIR
        }
    };
    let centre = game_voxel::ChunkPos::new(0, 0, 0);
    let mut order: Vec<game_voxel::ChunkPos> = centre.neighbourhood().to_vec();
    let chunks = Terrain(
        order
            .iter()
            .map(|&pos| {
                let cells = game_voxel::ChunkStorage::from_fn(|local| block(pos.block(local)));
                (pos, cells)
            })
            .collect(),
    );
    let mut world = game_voxel::light::LightWorld::default();
    order.sort_by_key(|pos| std::cmp::Reverse(pos.y));
    for pos in order.into_iter().filter(|&pos| pos != centre) {
        world.arrive(pos, game_voxel::chunk::ColumnMask::FULL, &chunks, &registry);
    }
    bencher
        .with_inputs(|| world.clone())
        .bench_local_values(|mut world| {
            world.arrive(
                centre,
                game_voxel::chunk::ColumnMask::FULL,
                black_box(&chunks),
                &registry,
            );
            world
        });
}
