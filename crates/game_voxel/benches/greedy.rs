//! `cargo bench -p game_voxel --bench greedy`: `mesh_greedy` against `mesh_naive` on the same
//! padded chunks (step P5 of `reports/Rendering performance.md`). Before the timings, prints
//! the quads and vertices of both meshers per fixture (deterministic: the size gain does not
//! depend on the machine).

use std::sync::LazyLock;

use divan::{Bencher, black_box};
use game_voxel::{
    AIR_NAME, BlockAppearance, BlockAppearances, BlockDef, BlockFlags, BlockId, BlockPos,
    BlockRegistry, ChunkMesh, ChunkPos, FaceFlags, FaceTexture, PaddedChunk, mesh_greedy,
    mesh_naive,
};

const STONE: BlockId = BlockId(1);
const GRASS: BlockId = BlockId(2);

#[expect(clippy::expect_used, reason = "a bench without its fixture cannot run")]
static REGISTRY: LazyLock<BlockRegistry> = LazyLock::new(|| {
    let def = |name: &str| BlockDef {
        name: name.to_owned(),
        flags: if name == AIR_NAME {
            BlockFlags::default()
        } else {
            BlockFlags::SOLID.union(BlockFlags::OPAQUE)
        },
        color: [0, 0, 0],
    };
    BlockRegistry::new(vec![def(AIR_NAME), def("bench:stone"), def("bench:grass")])
        .expect("valid bench registry")
});

/// Like the core pack: stone and grass rotate on their top and bottom, the grass top is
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
    BlockAppearances::new(vec![BlockAppearance::MISSING, stone, grass])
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
}

const FIXTURES: [Fixture; 6] = [
    Fixture::Cube,
    Fixture::Flat,
    Fixture::Terraces,
    Fixture::Rough,
    Fixture::Caves,
    Fixture::Checkerboard,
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
        PaddedChunk::sample(ChunkPos::new(0, 0, 0), |p| self.block(p))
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
