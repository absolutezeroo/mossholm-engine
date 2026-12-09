//! `cargo bench -p game_voxel --bench mesher`: what one chunk costs the client's mesh task
//! (`game_client::terrain::meshing`): sampling the 34³ padded chunk out of a
//! `Neighbourhood`, then `mesh_naive`, on fixed chunks from easy to worst case.
//!
//! Before the timings, `main` prints the quads, vertices and indices of each chunk, and
//! asserts the counts that follow from the chunk's shape: a change in the surface the mesher
//! produces fails here before it shows up in a timing. Compare builds by running the bench on
//! both, alternately (divan keeps no baseline); numbers go in the PR (`crates/game_voxel`
//! AGENTS.md).
//!
//! Appearances are the empty table (every face the missing texture, no random rotation): the
//! texture lookup is a table read whatever the block, and the rotation is a per-face hash.

use std::sync::LazyLock;

use divan::counter::ItemsCount;
use divan::{Bencher, black_box};
use game_voxel::{
    BlockAppearances, BlockDef, BlockFlags, BlockId, BlockPos, BlockRegistry, ChunkMesh, ChunkPos,
    ChunkStorage, LocalPos, Neighbourhood, PaddedChunk, mesh_naive,
};

const AIR: BlockId = BlockId::AIR;
const STONE: BlockId = BlockId(1);
const DIRT: BlockId = BlockId(2);
const GRASS: BlockId = BlockId(3);

/// The chunk meshed in every bench; its 26 neighbours come from the same terrain function.
const CHUNK: ChunkPos = ChunkPos::new(0, 0, 0);

#[expect(clippy::expect_used, reason = "a bench without its fixture cannot run")]
static REGISTRY: LazyLock<BlockRegistry> = LazyLock::new(|| {
    let block = |name: &str, flags: BlockFlags| BlockDef {
        name: name.to_owned(),
        flags,
        color: [128; 3],
    };
    let solid = BlockFlags::SOLID.union(BlockFlags::OPAQUE);
    BlockRegistry::new(vec![
        block("core:air", BlockFlags::default()),
        block("bench:stone", solid),
        block("bench:dirt", solid),
        block("bench:grass", solid),
    ])
    .expect("the bench registry is valid")
});

static APPEARANCES: LazyLock<BlockAppearances> = LazyLock::new(BlockAppearances::default);

/// The fixed chunks, from the cheapest to the worst case.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Terrain {
    /// Flat ground: grass at y = 15 over 3 dirt and stone, the usual plain. Only the 32 × 32
    /// grass tops are visible.
    Flat,
    /// Bumpy ground (heights 8 to 25 from a fixed column hash): grass tops plus the steps'
    /// side faces, closer to real terrain.
    Noisy,
    /// Stone everywhere: no visible face, the cost of walking a buried chunk.
    Stone,
    /// Stone where `x + y + z` is even: every block shows its 6 faces, the most a chunk can
    /// produce.
    Checkerboard,
}

const TERRAINS: &[Terrain] = &[
    Terrain::Flat,
    Terrain::Noisy,
    Terrain::Stone,
    Terrain::Checkerboard,
];

impl Terrain {
    fn name(self) -> &'static str {
        match self {
            Self::Flat => "flat",
            Self::Noisy => "noisy",
            Self::Stone => "stone",
            Self::Checkerboard => "checkerboard",
        }
    }

    fn block(self, p: BlockPos) -> BlockId {
        match self {
            Self::Flat => layered(p.y, 15),
            Self::Noisy => layered(p.y, noisy_height(p.x, p.z)),
            Self::Stone => STONE,
            Self::Checkerboard => {
                if (p.x + p.y + p.z).rem_euclid(2) == 0 {
                    STONE
                } else {
                    AIR
                }
            }
        }
    }

    /// The chunk and its 26 neighbours as the client holds them: compacted storages.
    fn neighbourhood(self) -> Neighbourhood {
        Neighbourhood::collect(CHUNK, |pos| {
            let mut chunk = ChunkStorage::default();
            for local in LocalPos::all() {
                chunk.set(local, self.block(pos.block(local)));
            }
            chunk.compact();
            Some(chunk)
        })
    }

    fn padded(self) -> PaddedChunk {
        PaddedChunk::sample(CHUNK, |p| self.block(p))
    }
}

/// Grass at `surface`, three dirt blocks under it, stone below, air above.
fn layered(y: i32, surface: i32) -> BlockId {
    if y > surface {
        AIR
    } else if y == surface {
        GRASS
    } else if y > surface - 4 {
        DIRT
    } else {
        STONE
    }
}

/// 8..=25: coarse 4 × 4 plateaus (steps of 2) plus single-block bumps. A fixed integer hash,
/// so the chunk is the same on every run and machine.
fn noisy_height(x: i32, z: i32) -> i32 {
    let hash = |x: i32, z: i32| {
        let h = (x.wrapping_mul(73_856_093) ^ z.wrapping_mul(19_349_663)) as u32;
        (h.wrapping_mul(2_654_435_761) >> 29) as i32 // 0..8
    };
    8 + 2 * hash(x.div_euclid(4), z.div_euclid(4)) + hash(x, z) / 3
}

fn quads(mesh: &ChunkMesh) -> usize {
    mesh.indices.len() / 6
}

#[expect(
    clippy::print_stdout,
    reason = "a bench's report: the work counts printed once next to divan's timings"
)]
fn main() {
    println!("chunk          quads  vertices   indices");
    for &terrain in TERRAINS {
        let mesh = mesh_naive(&terrain.padded(), &REGISTRY, &APPEARANCES);
        let from_hood = {
            let hood = terrain.neighbourhood();
            mesh_naive(
                &PaddedChunk::sample(CHUNK, |p| hood.block(p)),
                &REGISTRY,
                &APPEARANCES,
            )
        };
        assert_eq!(mesh, from_hood, "{terrain:?}: sampling paths disagree");
        assert_eq!(mesh.positions.len(), 4 * quads(&mesh), "{terrain:?}");
        let expected = match terrain {
            Terrain::Flat => Some(32 * 32),
            Terrain::Stone => Some(0),
            // Half of the 32³ blocks are stone, each with 6 open faces.
            Terrain::Checkerboard => Some(32 * 32 * 32 / 2 * 6),
            Terrain::Noisy => None,
        };
        if let Some(expected) = expected {
            assert_eq!(quads(&mesh), expected, "{terrain:?}: quads");
        }
        println!(
            "{:<12} {:>7} {:>9} {:>9}",
            terrain.name(),
            quads(&mesh),
            mesh.positions.len(),
            mesh.indices.len()
        );
    }
    println!();
    divan::main();
}

/// The task's first half: 34³ block reads through `Neighbourhood::block`.
#[divan::bench(args = TERRAINS)]
fn sample(bencher: Bencher<'_, '_>, terrain: Terrain) {
    let hood = terrain.neighbourhood();
    bencher.bench(|| PaddedChunk::sample(black_box(CHUNK), |p| hood.block(p)));
}

/// The second half: culling, AO and vertex arrays. Throughput in quads.
#[divan::bench(args = TERRAINS)]
fn mesh(bencher: Bencher<'_, '_>, terrain: Terrain) {
    let padded = terrain.padded();
    let count = quads(&mesh_naive(&padded, &REGISTRY, &APPEARANCES));
    bencher
        .counter(ItemsCount::new(count))
        .bench(|| mesh_naive(black_box(&padded), &REGISTRY, &APPEARANCES));
}

/// Both, as one mesh task runs them.
#[divan::bench(args = TERRAINS)]
fn sample_and_mesh(bencher: Bencher<'_, '_>, terrain: Terrain) {
    let hood = terrain.neighbourhood();
    bencher.bench(|| {
        let padded = PaddedChunk::sample(black_box(CHUNK), |p| hood.block(p));
        mesh_naive(&padded, &REGISTRY, &APPEARANCES)
    });
}
