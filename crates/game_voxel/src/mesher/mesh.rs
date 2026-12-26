//! The mesh of a chunk as plain vertex arrays, and its parts by how they are drawn: opaque, with
//! holes, blended.

use super::models::ChunkModels;
use super::moving::MovingCell;
use crate::appearance::{Away, BlockAppearances, FaceTexture};
use crate::chunk::storage::BlockId;
use crate::registry::{BlockFlags, BlockRegistry};

/// Vertex arrays of a chunk mesh, positions relative to the chunk origin.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ChunkMesh {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    /// Texture coordinates in blocks (`0..1` on a naive quad, `0..w` × `0..h` on a greedy
    /// quad of w × h cells, tiled by a `Repeat` sampler). `u` goes right and `v` down on the texture as seen from
    /// outside the face; on side faces `v` points down the world, so textures stand upright.
    /// Never rotated, even on a face flagged [`FaceFlags::RANDOM_ROTATION`](crate::appearance::FaceFlags::RANDOM_ROTATION): the shader turns
    /// those per block cell, so a rotated face's vertices only differ from an unrotated one's
    /// by that flag.
    pub uvs: Vec<[f32; 2]>,
    /// Per-vertex ambient occlusion: 0 = fully occluded .. 3 = open.
    pub ao: Vec<u8>,
    /// Per-vertex light (ADR 0042): red, green, blue block light and sky light, each 0 (dark)
    /// to 255 (level 15), the average of the cells in front of the corner (smooth light).
    pub light: Vec<[u8; 4]>,
    /// Block of the vertex's face, for the client's tint lookup. On a greedy quad, the block of
    /// its first cell: every cell of a quad has the same layer, flags and tint, so any of them
    /// gives the same vertex data.
    pub blocks: Vec<BlockId>,
    /// Texture layer and flags of the vertex's face (the same for the 4 vertices of a quad),
    /// with [`FaceFlags::RANDOM_ROTATION`](crate::appearance::FaceFlags::RANDOM_ROTATION) added on the faces listed in the block's
    /// [`BlockAppearance::random_rotation`].
    ///
    /// [`BlockAppearance::random_rotation`]: crate::appearance::BlockAppearance::random_rotation
    pub textures: Vec<FaceTexture>,
    pub indices: Vec<u32>,
    /// The quads drawn away from their positions (a look with an [`Offset`](crate::appearance::Offset), or
    /// turned by less than a quarter turn): each one's number, in order, and how. Their
    /// positions, normals and UVs stay those of the look in its place, so that its texture goes
    /// with it; a quad with none is where its positions say.
    pub moved: Vec<(u32, Away)>,
    /// The cells whose look has moving parts (ADR 0059), in their order in the chunk: no quad
    /// here is one of a moving part's.
    pub moving: Vec<MovingCell>,
    /// The cells whose look has a free model (ADR 0076): no quad here is one of a model's.
    pub models: ChunkModels,
    /// Meshed as seen from afar ([`PaddedChunk::from_afar`](super::PaddedChunk::from_afar)): the
    /// blocks whose holes are closed there are drawn with the opaque ones.
    pub from_afar: bool,
}

impl ChunkMesh {
    /// Whether it has no quad: moving parts and models are not among them.
    pub fn is_empty(&self) -> bool {
        self.indices.is_empty()
    }

    /// The mesh's quads sorted by how they are drawn, each whole and in order, its indices
    /// renumbered. Both meshers emit every quad as 4 vertices and 6 indices in order, each quad
    /// of one block (a greedy quad merges one look and one bucket only), so a quad goes where
    /// its first vertex's block draws: a fluid whose look is translucent (ADR 0047) and a block
    /// whose look is (ADR 0022) to `translucent`, a cutout block (ADR 0022 stage D) to `cutout`
    /// unless its holes are closed (`from_afar`), any other to `opaque`. The cells with moving
    /// parts go apart, and so do those with a model.
    #[must_use]
    pub fn split_buckets(
        mut self,
        registry: &BlockRegistry,
        appearances: &BlockAppearances,
    ) -> ChunkBuckets {
        let moving = std::mem::take(&mut self.moving);
        let models = std::mem::take(&mut self.models);
        let is_fluid = |block: BlockId| registry.is(block, BlockFlags::LIQUID);
        let bucket = |block: BlockId| {
            let blended = if is_fluid(block) {
                appearances.fluid(block).translucent
            } else {
                appearances.is_translucent(block)
            };
            if blended {
                2
            } else if self.from_afar && appearances.is_filled_afar(block) {
                0
            } else {
                usize::from(registry.is(block, BlockFlags::CUTOUT))
            }
        };
        if self.blocks.iter().all(|&block| bucket(block) == 0) {
            return ChunkBuckets {
                opaque: self,
                moving,
                models,
                ..ChunkBuckets::default()
            };
        }
        let mut quads: [Vec<usize>; 3] = Default::default();
        for quad in 0..self.indices.len() / 6 {
            if let Some(&block) = self.blocks.get(quad * 4) {
                quads[bucket(block)].push(quad);
            }
        }
        let [opaque, cutout, translucent] = quads;
        ChunkBuckets {
            opaque: self.take_quads(&opaque),
            cutout: self.take_quads(&cutout),
            translucent: self.take_quads(&translucent).blended(is_fluid),
            moving,
            models,
        }
    }

    /// This mesh with its quads in the order blended ones are drawn in, which is their indices':
    /// the renderer never sorts them. Only fronts are drawn, so a quad of a block `seen_from_both`
    /// sides (a fluid, whose surface is seen from below) has its indices a second time, wound the
    /// other way: over the same vertices, lit as its front, in its own place in the order. A
    /// block's back faces stay hidden, or a cube would show its far sides through its near ones.
    fn blended(mut self, seen_from_both: impl Fn(BlockId) -> bool) -> Self {
        let quads = self.indices.as_chunks::<6>().0;
        let mut drawn: Vec<((u8, f32), [u32; 6])> = Vec::with_capacity(quads.len());
        for (quad, &[a, b, c, d, e, f]) in quads.iter().enumerate() {
            drawn.push((self.blend_order(quad, false), [a, b, c, d, e, f]));
            if self
                .blocks
                .get(quad * 4)
                .copied()
                .is_some_and(&seen_from_both)
            {
                drawn.push((self.blend_order(quad, true), [a, c, b, d, f, e]));
            }
        }
        drawn.sort_by(|((side, plane), _), ((other_side, other_plane), _)| {
            side.cmp(other_side).then(plane.total_cmp(other_plane))
        });
        self.indices = drawn.into_iter().flat_map(|(_, indices)| indices).collect();
        self
    }

    /// Where quad `quad`, or its other side when seen from `behind`, comes among blended ones:
    /// among those facing one way, the farther along the way they face the later, so whoever sees
    /// them sees the nearer drawn over the farther; bottoms, then sides, then tops, a surface
    /// being mostly looked at from above.
    fn blend_order(&self, quad: usize, behind: bool) -> (u8, f32) {
        let first = quad * 4;
        let mut normal = self.normals.get(first).copied().unwrap_or_default();
        if behind {
            normal = normal.map(|along| -along);
        }
        let position = self.positions.get(first).copied().unwrap_or_default();
        let side = if normal[1] < 0.0 {
            0
        } else if normal[1] > 0.0 {
            5
        } else {
            1 + u8::from(normal[0] > 0.0)
                + 2 * u8::from(normal[2] != 0.0)
                + u8::from(normal[2] > 0.0)
        };
        let plane = normal.iter().zip(position).map(|(n, p)| n * p).sum();
        (side, plane)
    }

    /// Makes room for `quads` more.
    pub(super) fn reserve(&mut self, quads: usize) {
        self.positions.reserve(4 * quads);
        self.normals.reserve(4 * quads);
        self.uvs.reserve(4 * quads);
        self.ao.reserve(4 * quads);
        self.light.reserve(4 * quads);
        self.blocks.reserve(4 * quads);
        self.textures.reserve(4 * quads);
        self.indices.reserve(6 * quads);
    }

    /// Adds the quads of `other` after its own.
    pub(super) fn append(&mut self, other: Self) {
        let first = self.positions.len() as u32;
        self.positions.extend(other.positions);
        self.normals.extend(other.normals);
        self.uvs.extend(other.uvs);
        self.ao.extend(other.ao);
        self.light.extend(other.light);
        self.blocks.extend(other.blocks);
        self.textures.extend(other.textures);
        self.indices.extend(other.indices.iter().map(|i| first + i));
        let moved = other.moved.iter();
        self.moved
            .extend(moved.map(|&(quad, away)| (first / 4 + quad, away)));
    }

    /// The mesh of the quads numbered `quads`, in that order.
    pub(super) fn take_quads(&self, quads: &[usize]) -> Self {
        fn vertices<T: Copy>(from: &[T], quads: &[usize]) -> Vec<T> {
            quads
                .iter()
                .filter_map(|quad| from.get(quad * 4..quad * 4 + 4))
                .flatten()
                .copied()
                .collect()
        }
        let indices = quads
            .iter()
            .enumerate()
            .filter_map(|(new, quad)| Some((new, quad, self.indices.get(quad * 6..quad * 6 + 6)?)))
            .flat_map(|(new, quad, indices)| {
                // Fewer than 2^32 vertices per chunk (at most 6 faces × 4 × 32768, twice).
                let (from, to) = ((quad * 4) as u32, (new * 4) as u32);
                indices
                    .iter()
                    .map(move |index| index.wrapping_sub(from) + to)
            })
            .collect();
        let moved = if self.moved.is_empty() {
            Vec::new()
        } else {
            quads
                .iter()
                .enumerate()
                .filter_map(|(new, &quad)| {
                    let quad = quad as u32;
                    let at = self.moved.binary_search_by_key(&quad, |&(of, _)| of).ok()?;
                    Some((new as u32, self.moved.get(at)?.1))
                })
                .collect()
        };
        Self {
            positions: vertices(&self.positions, quads),
            normals: vertices(&self.normals, quads),
            uvs: vertices(&self.uvs, quads),
            ao: vertices(&self.ao, quads),
            light: vertices(&self.light, quads),
            blocks: vertices(&self.blocks, quads),
            textures: vertices(&self.textures, quads),
            indices,
            moved,
            moving: Vec::new(),
            models: ChunkModels::default(),
            from_afar: self.from_afar,
        }
    }
}

/// A chunk's mesh by render bucket ([`ChunkMesh::split_buckets`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ChunkBuckets {
    pub opaque: ChunkMesh,
    /// Faces with holes (alpha-tested).
    pub cutout: ChunkMesh,
    /// Blended faces, in the order they are drawn in: a fluid's has its indices twice, once for
    /// each side.
    pub translucent: ChunkMesh,
    /// The cells whose look has moving parts: each part's boxes go to the bucket they say.
    pub moving: Vec<MovingCell>,
    /// The cells whose look has a free model: a mesh of their own.
    pub models: ChunkModels,
}

/// The two triangles of a quad whose corners c0..c3 have AO `aos` and light `lights`, as
/// offsets from its first vertex. Split along the diagonal whose corners are brighter, so the
/// darkening stays on one triangle instead of streaking across the quad (0fps anisotropy
/// fix); brightness is (AO + 1) × (brightest channel + 1), so under even light the split is
/// AO's alone, as before light (ADR 0042).
pub(super) fn quad_indices(aos: [u8; 4], lights: [[u8; 4]; 4]) -> [u32; 6] {
    let weight = |i: usize| {
        let ao = aos.get(i).copied().map_or(0, u32::from);
        let light = lights
            .get(i)
            .and_then(|light| light.iter().max())
            .copied()
            .map_or(0, u32::from);
        (ao + 1) * (light + 1)
    };
    if weight(0) + weight(2) > weight(1) + weight(3) {
        [0, 1, 2, 0, 2, 3]
    } else {
        [0, 1, 3, 1, 2, 3]
    }
}
