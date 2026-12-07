//! Naive chunk mesher: one quad per visible block face, with 0fps per-vertex ambient occlusion.
//!
//! It is the reference implementation: the future greedy mesher must produce the same
//! visible surface. Output is plain vertex arrays; `game_client` turns them into a Bevy `Mesh`.

use crate::chunk::storage::BlockId;
use crate::registry::{BlockFlags, BlockRegistry};
use crate::spatial::coords::{BlockPos, ChunkPos, LocalPos};

/// Edge of the padded sample: the chunk plus one block of each neighbour.
const PADDED: i32 = 34;

/// A chunk plus a one-block border from its 26 neighbours (faces, edges, corners),
/// enough for face culling and AO at the chunk borders.
pub struct PaddedChunk {
    blocks: Vec<BlockId>,
}

impl PaddedChunk {
    /// Samples `chunk` and its border through `block_at`. Only mesh once every neighbour
    /// is loaded, or border faces appear then vanish when the neighbour arrives.
    pub fn sample(chunk: ChunkPos, mut block_at: impl FnMut(BlockPos) -> BlockId) -> Self {
        let origin = chunk.block(LocalPos::default());
        let mut blocks = Vec::with_capacity((PADDED * PADDED * PADDED) as usize);
        // Same order as `index`: x fastest, then z, then y.
        for y in -1..PADDED - 1 {
            for z in -1..PADDED - 1 {
                for x in -1..PADDED - 1 {
                    blocks.push(block_at(BlockPos::new(
                        origin.x + x,
                        origin.y + y,
                        origin.z + z,
                    )));
                }
            }
        }
        Self { blocks }
    }

    /// `p` is chunk-local, each coordinate in `-1..=32`.
    fn get(&self, p: [i32; 3]) -> BlockId {
        let [x, y, z] = p.map(|c| c + 1);
        self.blocks[(x + z * PADDED + y * PADDED * PADDED) as usize]
    }
}

/// Vertex arrays of a chunk mesh, positions relative to the chunk origin.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ChunkMesh {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    /// Per-vertex ambient occlusion: 0 = fully occluded .. 3 = open.
    pub ao: Vec<u8>,
    pub blocks: Vec<BlockId>,
    pub indices: Vec<u32>,
}

impl ChunkMesh {
    pub fn is_empty(&self) -> bool {
        self.indices.is_empty()
    }
}

/// `(normal, u, v)` per face, with `u × v = normal` so quads wind counter-clockwise
/// seen from outside (Bevy's front face; right-handed, Y up).
const FACES: [([i32; 3], [i32; 3], [i32; 3]); 6] = [
    ([1, 0, 0], [0, 1, 0], [0, 0, 1]),
    ([-1, 0, 0], [0, 0, 1], [0, 1, 0]),
    ([0, 1, 0], [0, 0, 1], [1, 0, 0]),
    ([0, -1, 0], [1, 0, 0], [0, 0, 1]),
    ([0, 0, 1], [1, 0, 0], [0, 1, 0]),
    ([0, 0, -1], [0, 1, 0], [1, 0, 0]),
];

fn add(a: [i32; 3], b: [i32; 3]) -> [i32; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn scale(a: [i32; 3], s: i32) -> [i32; 3] {
    a.map(|c| c * s)
}

/// 0fps vertex AO from the three blocks touching the vertex in the layer in front of the face.
fn vertex_ao(side1: bool, side2: bool, corner: bool) -> u8 {
    if side1 && side2 {
        0
    } else {
        3 - u8::from(side1) - u8::from(side2) - u8::from(corner)
    }
}

/// Meshes every non-air block of `padded` as a cube. A face is hidden only by an
/// [`BlockFlags::OPAQUE`] neighbour, and only opaque blocks darken the AO, so a non-opaque
/// block (glass) shows the faces behind it. Ids missing from `registry` are opaque.
// ponytail: two touching non-opaque blocks keep their shared faces (glass walls show inner
// faces); add a "same block culls itself" rule when glass or water arrive.
pub fn mesh_naive(padded: &PaddedChunk, registry: &BlockRegistry) -> ChunkMesh {
    let opaque = |p: [i32; 3]| registry.is(padded.get(p), BlockFlags::OPAQUE);
    let mut mesh = ChunkMesh::default();
    for local in LocalPos::all() {
        let p = [local.x(), local.y(), local.z()].map(i32::from);
        let block = padded.get(p);
        if block == BlockId::AIR {
            continue;
        }
        for (normal, u, v) in FACES {
            let front = add(p, normal);
            if opaque(front) {
                continue;
            }
            let solid = |offset: [i32; 3]| opaque(add(front, offset));
            let ao = |su: i32, sv: i32| {
                let (du, dv) = (scale(u, su), scale(v, sv));
                vertex_ao(solid(du), solid(dv), solid(add(du, dv)))
            };
            // Corners c0..c3 = base, base+u, base+u+v, base+v.
            let aos = [ao(-1, -1), ao(1, -1), ao(1, 1), ao(-1, 1)];
            let base = add(p, normal.map(|c| c.max(0)));
            let corners = [base, add(base, u), add(add(base, u), v), add(base, v)];

            // Fewer than 2^32 vertices per chunk (at most 6 faces × 4 × 32768).
            let first = mesh.positions.len() as u32;
            for (corner, ao) in corners.into_iter().zip(aos) {
                mesh.positions.push(corner.map(|c| c as f32));
                mesh.normals.push(normal.map(|c| c as f32));
                mesh.ao.push(ao);
                mesh.blocks.push(block);
            }
            // Split along the diagonal whose corners are brighter, so the darkening stays
            // on one triangle instead of streaking across the quad (0fps anisotropy fix).
            let quad = if aos[0] + aos[2] > aos[1] + aos[3] {
                [0, 1, 2, 0, 2, 3]
            } else {
                [0, 1, 3, 1, 2, 3]
            };
            mesh.indices.extend(quad.map(|i| first + i));
        }
    }
    mesh
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::{AIR_NAME, BlockDef};
    use std::collections::BTreeMap;

    const STONE: BlockId = BlockId(1);
    /// Not opaque: hides nothing behind it.
    const GLASS: BlockId = BlockId(2);
    /// Past the end of the test registry.
    const UNKNOWN: BlockId = BlockId(99);

    fn registry() -> BlockRegistry {
        let def = |name: &str, flags: BlockFlags| BlockDef {
            name: name.to_owned(),
            flags,
            color: [0, 0, 0],
        };
        BlockRegistry::new(vec![
            def(AIR_NAME, BlockFlags::default()),
            def("test:stone", BlockFlags::SOLID.union(BlockFlags::OPAQUE)),
            def("test:glass", BlockFlags::SOLID),
        ])
        .unwrap()
    }

    /// Meshes chunk (0,0,0) of a world made of the given blocks, air elsewhere.
    fn mesh_blocks(blocks: &[([i32; 3], BlockId)]) -> ChunkMesh {
        let blocks: BTreeMap<[i32; 3], BlockId> = blocks.iter().copied().collect();
        let padded = PaddedChunk::sample(ChunkPos::new(0, 0, 0), |p| {
            blocks
                .get(&[p.x, p.y, p.z])
                .copied()
                .unwrap_or(BlockId::AIR)
        });
        mesh_naive(&padded, &registry())
    }

    /// Meshes chunk (0,0,0) of a world made of stone at the given positions.
    fn mesh_of(stone: &[[i32; 3]]) -> ChunkMesh {
        let blocks: Vec<_> = stone.iter().map(|&p| (p, STONE)).collect();
        mesh_blocks(&blocks)
    }

    fn quads(mesh: &ChunkMesh) -> usize {
        mesh.positions.len() / 4
    }

    /// Every triangle's geometric normal points along its vertices' normal: CCW from outside.
    fn assert_counter_clockwise(mesh: &ChunkMesh) {
        for tri in mesh.indices.chunks(3) {
            let [a, b, c] = [tri[0], tri[1], tri[2]].map(|i| mesh.positions[i as usize]);
            let (e1, e2) = (
                [b[0] - a[0], b[1] - a[1], b[2] - a[2]],
                [c[0] - a[0], c[1] - a[1], c[2] - a[2]],
            );
            let cross = [
                e1[1] * e2[2] - e1[2] * e2[1],
                e1[2] * e2[0] - e1[0] * e2[2],
                e1[0] * e2[1] - e1[1] * e2[0],
            ];
            assert_eq!(cross, mesh.normals[tri[0] as usize], "triangle {tri:?}");
        }
    }

    #[test]
    fn lone_block_has_six_open_faces() {
        let mesh = mesh_of(&[[5, 5, 5]]);
        assert_eq!(quads(&mesh), 6);
        assert_eq!(mesh.indices.len(), 36);
        assert!(mesh.ao.iter().all(|&ao| ao == 3));
        assert_counter_clockwise(&mesh);
    }

    #[test]
    fn touching_blocks_hide_shared_faces() {
        let mesh = mesh_of(&[[5, 5, 5], [6, 5, 5]]);
        assert_eq!(quads(&mesh), 10);
        assert_counter_clockwise(&mesh);
    }

    #[test]
    fn full_chunk_meshes_only_its_outside() {
        let all: Vec<[i32; 3]> = LocalPos::all()
            .map(|l| [l.x(), l.y(), l.z()].map(i32::from))
            .collect();
        let mesh = mesh_of(&all);
        assert_eq!(quads(&mesh), 6 * 32 * 32);
        assert_counter_clockwise(&mesh);
    }

    #[test]
    fn neighbour_chunk_blocks_cull_border_faces() {
        // (31,5,5) touches (32,5,5), which lives in the +X neighbour chunk.
        let alone = mesh_of(&[[31, 5, 5]]);
        let touching = mesh_of(&[[31, 5, 5], [32, 5, 5]]);
        assert_eq!(quads(&alone), 6);
        assert_eq!(quads(&touching), 5);
    }

    #[test]
    fn neighbour_blocks_only_ever_add_occlusion_not_faces() {
        // A block outside the chunk is never meshed itself.
        assert!(mesh_of(&[[-1, 5, 5], [32, 0, 0], [5, 32, 5]]).is_empty());
    }

    #[test]
    fn side_neighbour_darkens_the_two_nearest_top_corners() {
        // (6,6,5) sits above and beside (5,5,5): the top face of (5,5,5) gets AO 2 on its
        // two corners at x = 6, and stays open (3) at x = 5.
        let mesh = mesh_of(&[[5, 5, 5], [6, 6, 5]]);
        let top: Vec<([f32; 3], u8)> = (0..mesh.positions.len())
            .filter(|&i| mesh.normals[i] == [0.0, 1.0, 0.0] && mesh.positions[i][1] == 6.0)
            .filter(|&i| (5.0..=6.0).contains(&mesh.positions[i][0]))
            .map(|i| (mesh.positions[i], mesh.ao[i]))
            .collect();
        assert_eq!(top.len(), 4, "{top:?}");
        for (pos, ao) in top {
            assert_eq!(ao, if pos[0] == 6.0 { 2 } else { 3 }, "corner {pos:?}");
        }
    }

    #[test]
    fn inner_corner_is_fully_occluded() {
        // Floor block with walls on two sides: the top-face corner where the walls meet is 0.
        let mesh = mesh_of(&[[5, 5, 5], [4, 6, 5], [5, 6, 4]]);
        let corner = (0..mesh.positions.len())
            .find(|&i| mesh.normals[i] == [0.0, 1.0, 0.0] && mesh.positions[i] == [5.0, 6.0, 5.0])
            .unwrap();
        assert_eq!(mesh.ao[corner], 0);
    }

    #[test]
    fn diagonal_follows_the_brighter_corners() {
        // One darkened corner: the split must not touch it twice.
        let mesh = mesh_of(&[[5, 5, 5], [4, 6, 4]]);
        assert_counter_clockwise(&mesh);
        let first = (0..mesh.positions.len())
            .step_by(4)
            .find(|&i| mesh.normals[i] == [0.0, 1.0, 0.0] && mesh.positions[i][1] == 6.0)
            .unwrap();
        let dark = (first..first + 4).find(|&i| mesh.ao[i] < 3).unwrap() as u32;
        let quad_start = mesh
            .indices
            .chunks(6)
            .find(|q| q.contains(&(first as u32)))
            .unwrap();
        let uses = quad_start.iter().filter(|&&i| i == dark).count();
        assert_eq!(
            uses, 1,
            "the dark corner should belong to a single triangle"
        );
    }

    #[test]
    fn non_opaque_block_does_not_hide_its_neighbour_face() {
        let mesh = mesh_blocks(&[([5, 5, 5], STONE), ([6, 5, 5], GLASS)]);
        // Stone keeps its six faces (glass hides nothing); glass loses the one against stone.
        let stone_faces = mesh.blocks.iter().filter(|&&b| b == STONE).count() / 4;
        let glass_faces = mesh.blocks.iter().filter(|&&b| b == GLASS).count() / 4;
        assert_eq!((stone_faces, glass_faces), (6, 5));
        // Nor does it darken the AO of the stone faces around it.
        let above = mesh_blocks(&[([5, 5, 5], STONE), ([6, 6, 5], GLASS)]);
        assert!(
            above
                .blocks
                .iter()
                .zip(&above.ao)
                .all(|(&b, &ao)| b != STONE || ao == 3)
        );
        assert_counter_clockwise(&mesh);
    }

    #[test]
    fn unknown_id_is_meshed_and_occludes_like_an_opaque_block() {
        let unknown = mesh_blocks(&[([5, 5, 5], STONE), ([6, 5, 5], UNKNOWN)]);
        assert_eq!(
            quads(&unknown),
            quads(&mesh_of(&[[5, 5, 5], [6, 5, 5]])),
            "shared face hidden on both sides"
        );
        assert!(unknown.blocks.contains(&UNKNOWN));
        let unknown_ao = mesh_blocks(&[([5, 5, 5], STONE), ([6, 6, 5], UNKNOWN)]);
        let stone_ao = mesh_of(&[[5, 5, 5], [6, 6, 5]]);
        assert_eq!(unknown_ao.ao, stone_ao.ao);
    }
}
