//! `cargo bench -p game_voxel --bench greedy`: `mesh_greedy` against `mesh_naive` on the same
//! padded chunks (step P5 of `reports/Rendering performance.md`). Before the timings, prints
//! the quads and vertices of both meshers per fixture (deterministic: the size gain does not
//! depend on the machine). `client_job` is what the client does for a chunk, light and fluids
//! sampled.

use std::sync::LazyLock;

use divan::{Bencher, black_box};
use game_voxel::{
    AIR_NAME, BlockFlags, BlockId, BlockPos, BlockRegistry, ChunkPos, ChunkStorage, Face,
    appearance::{BlockAppearance, BlockAppearances, FaceFlags, FaceTexture},
    chunk::ColumnMask,
    fluid::{FLUID_FALLING, FLUID_LEVEL, FluidMotion, MAX_FLUID_LEVEL},
    light::{ChunkCells, ChunkSource, Emission, LightHood, LightWorld},
    mesher::{ChunkBuckets, ChunkMesh, Neighbourhood, PaddedChunk, mesh_greedy, mesh_naive},
    registry::{BlockDef, BlockTypeDef, Branching, PropertyDef},
    shape::{MAX_BRANCH_RADIUS, Shape, StateShapes, branch_boxes},
};

const STONE: BlockId = BlockId(1);
const GRASS: BlockId = BlockId(2);

/// A branching block of `radius`: ids 3 to 10.
const fn branch(radius: u16) -> BlockId {
    BlockId(2 + radius)
}

/// A fluid's source, after the branching states.
const FLUID: BlockId = BlockId(3 + MAX_BRANCH_RADIUS as u16);

/// A cube giving a warm light, after the fluid's states.
const LAMP: BlockId = BlockId(FLUID.0 + 2 * (MAX_FLUID_LEVEL as u16 + 1));

static REGISTRY: LazyLock<BlockRegistry> = LazyLock::new(registry);

/// Stone and grass, solid and opaque (the other benches' `fixtures::opaque_registry`), then a branching type of radius
/// 1 to 8 as content compiles one (each state's own shapes its core, opaque at 8 only,
/// colliding from 3), typed so its branches join.
#[expect(clippy::expect_used, reason = "a bench without its fixture cannot run")]
fn registry() -> BlockRegistry {
    let def = |name: String, flags| BlockDef {
        name,
        flags,
        color: [128; 3],
    };
    let opaque = BlockFlags::SOLID.union(BlockFlags::OPAQUE);
    let radii = 1..=MAX_BRANCH_RADIUS;
    let mut defs = vec![
        def(AIR_NAME.to_owned(), BlockFlags::default()),
        def("bench:stone".to_owned(), opaque),
        def("bench:grass".to_owned(), opaque),
    ];
    defs.extend(radii.clone().map(|r| {
        let flags = match r {
            MAX_BRANCH_RADIUS => opaque,
            3.. => BlockFlags::SOLID,
            _ => BlockFlags::default(),
        };
        def(format!("bench:branch[radius={r}]"), flags)
    }));
    for falling in [false, true] {
        for level in 0..=MAX_FLUID_LEVEL {
            defs.push(def(
                format!("bench:fluid[{FLUID_FALLING}={falling},{FLUID_LEVEL}={level}]"),
                BlockFlags::LIQUID,
            ));
        }
    }
    defs.push(def("bench:lamp".to_owned(), opaque));
    let core = |r: u8| {
        let selection = Shape::selection(branch_boxes(r, [0; 6], 1)).expect("a core is a box");
        let collision = Shape::collision(branch_boxes(r, [0; 6], 3)).unwrap_or_default();
        StateShapes {
            support: Face::ALL.map(|face| collision.face_support(face)),
            occludes: if r == MAX_BRANCH_RADIUS { 0b11_1111 } else { 0 },
            collision,
            selection,
            needs: None,
        }
    };
    let plain = |name: &str| BlockTypeDef {
        name: name.to_owned(),
        ..BlockTypeDef::default()
    };
    let types = vec![
        plain(AIR_NAME),
        plain("bench:stone"),
        plain("bench:grass"),
        BlockTypeDef {
            name: "bench:branch".to_owned(),
            properties: vec![PropertyDef {
                name: "radius".to_owned(),
                values: radii.clone().map(|r| r.to_string()).collect(),
            }],
            default: vec![7],
            shapes: radii.clone().map(core).collect(),
            branching: Some(Branching {
                radii: radii.collect(),
                solid_from: 3,
            }),
            ..BlockTypeDef::default()
        },
        BlockTypeDef {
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
            ..plain("bench:fluid")
        },
        BlockTypeDef {
            light: vec![Emission::of_level(14, [255, 170, 90]).expect("a valid level")],
            ..plain("bench:lamp")
        },
    ];
    BlockRegistry::with_types(defs, types).expect("the bench registry is valid")
}

/// Like the shipped packs: stone and grass rotate on their top and bottom, the grass top is
/// tinted.
static APPEARANCES: LazyLock<BlockAppearances> = LazyLock::new(|| {
    let plain = |layer: u16| FaceTexture {
        layer,
        flags: FaceFlags::default(),
    };
    // `Face as usize` order: NegX, PosX, NegY, PosY, NegZ, PosZ.
    let rotating = [false, false, true, true, false, false];
    let stone = BlockAppearance {
        faces: [plain(1); 6],
        tint: [255; 3],
        random_rotation: rotating,
    };
    let mut grass = BlockAppearance {
        faces: [plain(2); 6],
        tint: [90, 180, 60],
        random_rotation: rotating,
    };
    grass.faces[3] = FaceTexture {
        layer: 3,
        flags: FaceFlags::TINTED,
    };
    grass.faces[2] = plain(4);
    // Branches: bark (5) on the sides and rings (6) on the ends, upright; lying along x and z
    // their own layers, as content turns them.
    let mut bark = [plain(5); 6];
    bark[2] = plain(6);
    bark[3] = plain(6);
    let look = |faces| BlockAppearance {
        faces,
        tint: [255; 3],
        random_rotation: [false; 6],
    };
    let mut blocks = vec![BlockAppearance::MISSING, stone, grass];
    let mut lying = vec![None, None, None];
    for _ in 1..=MAX_BRANCH_RADIUS {
        blocks.push(look(bark));
        lying.push(Some(Box::new([look([plain(7); 6]), look([plain(8); 6])])));
    }
    BlockAppearances::new(blocks).with_lying(lying)
});

/// Chunk (0, 0, 0) of a few synthetic worlds, sampled with its border.
#[derive(Clone, Copy, Debug)]
enum Fixture {
    /// Stone filling the chunk, air around: six large faces.
    Cube,
    /// Stone up to y = 15, grass at y = 16, across the chunk and its neighbours.
    Flat,
    /// Terraces of grass on stone, one or two blocks high: steps and AO strips.
    Terraces,
    /// A block-scale bumpy surface (heights jump every block): little to merge.
    Rough,
    /// Stone with a lattice of tunnels: many small faces in every direction.
    Caves,
    /// 3D checkerboard: nothing merges (worst case for both).
    Checkerboard,
    /// Grass at y = 8, a branching stem every 6 blocks tapering from 7 to 4
    /// over 16 cells, with a limb along x and one along z thinning to 1: every branch drawn
    /// as boxes.
    Branches,
    /// Bumpy stone under a still fluid up to y = 20 (ADR 0047): the surface is one quad, the
    /// bed is meshed as any ground, every other face of the fluid is hidden.
    Sea,
    /// The tunnels of [`Self::Caves`] lit by warm lamps, under ground the sun does not reach: the
    /// light differs from one corner to the next (ADR 0042).
    LitCaves,
    /// The bed of [`Self::Sea`] under a fluid that flows: its level, so its height, changes at
    /// every cell of the surface.
    Current,
}

const FIXTURES: [Fixture; 8] = [
    Fixture::Cube,
    Fixture::Flat,
    Fixture::Terraces,
    Fixture::Rough,
    Fixture::Caves,
    Fixture::Checkerboard,
    Fixture::Branches,
    Fixture::Sea,
];

/// What [`client_job`] meshes: a plain ground, then what light and a current add.
const JOBS: [Fixture; 3] = [Fixture::Rough, Fixture::LitCaves, Fixture::Current];

impl Fixture {
    fn block(self, p: BlockPos) -> BlockId {
        let ground = |height: i32| {
            if p.y < height {
                STONE
            } else if p.y == height {
                GRASS
            } else {
                BlockId::AIR
            }
        };
        let in_chunk = [p.x, p.y, p.z].iter().all(|c| (0..32).contains(c));
        match self {
            Self::Cube => {
                if in_chunk {
                    STONE
                } else {
                    BlockId::AIR
                }
            }
            Self::Flat => ground(16),
            Self::Terraces => ground(12 + (p.x.div_euclid(6) + p.z.div_euclid(9)).rem_euclid(5)),
            Self::Rough => ground(16 + (p.x * 7 + p.z * 13).rem_euclid(9) - 4),
            Self::Caves => {
                let tunnel = (p.x.rem_euclid(8) < 3 && p.y.rem_euclid(6) < 2)
                    || (p.z.rem_euclid(7) < 2 && p.y.rem_euclid(5) == 3);
                if p.y > 28 || tunnel {
                    BlockId::AIR
                } else {
                    STONE
                }
            }
            Self::Branches => {
                let (cx, cz) = (p.x.rem_euclid(6), p.z.rem_euclid(6));
                let radius = |r: i32| branch(u16::try_from(r).unwrap_or(1));
                if p.y <= 8 {
                    ground(8)
                } else if cx == 2 && cz == 2 && p.y < 25 {
                    radius(7 - (p.y - 9) / 4)
                } else if p.y == 18 && cz == 2 && (3..6).contains(&cx) {
                    radius(6 - cx)
                } else if p.y == 21 && cx == 2 && (0..2).contains(&cz) {
                    radius(cz + 1)
                } else {
                    BlockId::AIR
                }
            }
            Self::LitCaves => match Self::Caves.block(p) {
                // In the walls of the tunnels, a few in each chunk.
                STONE if (p.x * 5 + p.y * 11 + p.z * 3).rem_euclid(97) == 0 => LAMP,
                BlockId::AIR if p.y > 28 => STONE,
                block => block,
            },
            Self::Sea | Self::Current => {
                if p.y <= 12 + (p.x * 7 + p.z * 13).rem_euclid(5) {
                    STONE
                } else {
                    BlockId::AIR
                }
            }
            Self::Checkerboard => {
                if in_chunk && (p.x + p.y + p.z).rem_euclid(2) == 0 {
                    STONE
                } else {
                    BlockId::AIR
                }
            }
        }
    }

    /// The fluid at `p`, where there is no block.
    fn fluid(self, p: BlockPos) -> BlockId {
        let level = match self {
            Self::Current if p.y == 20 => (p.x + p.z).rem_euclid(8) as u16,
            Self::Sea | Self::Current if p.y <= 20 => 0,
            _ => return BlockId::AIR,
        };
        if self.block(p) == BlockId::AIR {
            BlockId(FLUID.0 + level)
        } else {
            BlockId::AIR
        }
    }

    /// The fluid layers around [`CENTER`], a dry chunk's missing.
    fn fluids(self) -> Neighbourhood {
        Neighbourhood::collect(CENTER, |chunk| {
            let layer = ChunkStorage::from_fn(|local| self.fluid(chunk.block(local)));
            (layer != ChunkStorage::default()).then_some(layer)
        })
    }

    fn sample(self) -> PaddedChunk {
        PaddedChunk::sample(CENTER, |p| self.block(p)).with_fluids(&self.fluids().borrowed())
    }
}

/// The chunk every fixture meshes.
const CENTER: ChunkPos = ChunkPos::new(0, 0, 0);

/// What the client's meshing task holds: the chunk and its neighbours, their blocks, their
/// fluids and their light.
struct Job {
    blocks: Neighbourhood,
    fluids: Neighbourhood,
    light: LightHood,
}

/// The blocks and the fluids, as the light engine reads them.
struct Cells<'a>(&'a Neighbourhood, &'a Neighbourhood);

impl ChunkSource for Cells<'_> {
    fn chunk(&self, pos: ChunkPos) -> Option<ChunkCells<'_>> {
        Some(ChunkCells {
            blocks: self.0.chunk(pos)?,
            seconds: None,
            fluids: self.1.chunk(pos),
        })
    }
}

impl Job {
    fn new(fixture: Fixture) -> Self {
        let blocks = Neighbourhood::collect(CENTER, |chunk| {
            Some(ChunkStorage::from_fn(|local| {
                fixture.block(chunk.block(local))
            }))
        });
        let fluids = fixture.fluids();
        let mut light = LightWorld::default();
        for pos in CENTER.neighbourhood() {
            // The ground's top is within the middle chunks: the sky is open over them.
            let sky = if pos.y < CENTER.y {
                ColumnMask::EMPTY
            } else {
                ColumnMask::FULL
            };
            light.arrive(pos, sky, &Cells(&blocks, &fluids), &REGISTRY);
        }
        let light = LightHood::collect(CENTER, |pos| light.shared_chunk(pos).cloned());
        Self {
            blocks,
            fluids,
            light,
        }
    }

    /// As `game_client`'s `build_mesh`, but for the copy into Bevy's mesh.
    fn run(&self) -> ChunkBuckets {
        let padded = PaddedChunk::from_neighbourhood(&self.blocks.borrowed())
            .with_fluids(&self.fluids.borrowed())
            .with_light_hood(&self.light);
        greedy_mesh(&padded).split_buckets(&REGISTRY, &APPEARANCES)
    }
}

fn naive_mesh(padded: &PaddedChunk) -> ChunkMesh {
    mesh_naive(padded, &REGISTRY, &APPEARANCES)
}

fn greedy_mesh(padded: &PaddedChunk) -> ChunkMesh {
    mesh_greedy(padded, &REGISTRY, &APPEARANCES)
}

fn main() {
    // On stderr, so divan's table on stdout stays parsable.
    eprintln!("fixture       naive quads  greedy quads  ratio  greedy vertices");
    for fixture in FIXTURES {
        let padded = fixture.sample();
        let (naive, greedy) = (naive_mesh(&padded), greedy_mesh(&padded));
        let (n, g) = (naive.positions.len() / 4, greedy.positions.len() / 4);
        let ratio = n as f64 / g.max(1) as f64;
        eprintln!(
            "{:<13} {n:>11}  {g:>12}  {ratio:>5.1}  {:>15}",
            format!("{fixture:?}"),
            greedy.positions.len()
        );
    }
    for fixture in JOBS {
        let mesh = Job::new(fixture).run();
        let lights: std::collections::BTreeSet<_> = mesh.opaque.light.iter().collect();
        eprintln!(
            "job {:<9} {:>5} quads and {:>4} of fluid, {:>3} lights",
            format!("{fixture:?}"),
            mesh.opaque.positions.len() / 4,
            (mesh.cutout.positions.len() + mesh.translucent.positions.len()) / 4,
            lights.len(),
        );
    }
    divan::main();
}

/// The reference mesher, one quad per visible face.
#[divan::bench(args = FIXTURES)]
fn naive(bencher: Bencher<'_, '_>, fixture: Fixture) {
    let padded = fixture.sample();
    bencher.bench(|| naive_mesh(black_box(&padded)));
}

/// The greedy mesher on the same chunk.
#[divan::bench(args = FIXTURES)]
fn greedy(bencher: Bencher<'_, '_>, fixture: Fixture) {
    let padded = fixture.sample();
    bencher.bench(|| greedy_mesh(black_box(&padded)));
}

/// The whole job of a chunk in the client: its blocks, fluids and light sampled from the 27 chunks,
/// meshed, the mesh split by how it is drawn.
#[divan::bench(args = JOBS)]
fn client_job(bencher: Bencher<'_, '_>, fixture: Fixture) {
    let job = Job::new(fixture);
    bencher.bench(|| black_box(&job).run());
}
