//! `cargo bench -p game_voxel --bench greedy`: `mesh_greedy` against `mesh_naive` on the same
//! padded chunks (step P5 of `reports/Rendering performance.md`). Before the timings, prints
//! the quads and vertices of both meshers per fixture (deterministic: the size gain does not
//! depend on the machine).

use std::sync::LazyLock;

use divan::{Bencher, black_box};
use game_voxel::{
    AIR_NAME, BlockAppearance, BlockAppearances, BlockDef, BlockFlags, BlockId, BlockPos,
    BlockRegistry, BlockTypeDef, Branching, ChunkMesh, ChunkPos, ChunkStorage, FLUID_FALLING,
    FLUID_LEVEL, Face, FaceFlags, FaceTexture, FluidMotion, MAX_BRANCH_RADIUS, MAX_FLUID_LEVEL,
    Neighbourhood, PaddedChunk, PropertyDef, Shape, StateShapes, branch_boxes, mesh_greedy,
    mesh_naive,
};

const STONE: BlockId = BlockId(1);
const GRASS: BlockId = BlockId(2);

/// A branching block of `radius` (forests stage B3): ids 3 to 10.
const fn branch(radius: u16) -> BlockId {
    BlockId(2 + radius)
}

/// A fluid's source, after the branching states.
const FLUID: BlockId = BlockId(3 + MAX_BRANCH_RADIUS as u16);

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
    /// Forests stage B3: grass at y = 8, a branching stem every 6 blocks tapering from 7 to 4
    /// over 16 cells, with a limb along x and one along z thinning to 1: every branch drawn
    /// as boxes.
    Branches,
    /// Bumpy stone under a still fluid up to y = 20 (ADR 0047): the surface is one quad, the
    /// bed is meshed as any ground, every other face of the fluid is hidden.
    Sea,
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
            Self::Sea => {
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

    fn sample(self) -> PaddedChunk {
        let center = ChunkPos::new(0, 0, 0);
        let padded = PaddedChunk::sample(center, |p| self.block(p));
        if !matches!(self, Self::Sea) {
            return padded;
        }
        let fluids = Neighbourhood::collect(center, |chunk| {
            Some(ChunkStorage::from_fn(|local| {
                let p = chunk.block(local);
                if p.y <= 20 && self.block(p) == BlockId::AIR {
                    FLUID
                } else {
                    BlockId::AIR
                }
            }))
        });
        padded.with_fluids(&fluids.borrowed())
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
