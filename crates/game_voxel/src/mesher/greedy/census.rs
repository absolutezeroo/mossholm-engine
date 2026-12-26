//! What the mesh of a chunk is made of: which block draws how many triangles, how many it would
//! draw were nothing merged, and what keeps its faces from merging. A tool to find what is heavy
//! in a world: it meshes the chunk, then merges its faces again for each question, several times
//! the work of [`mesh_greedy`].

use std::collections::BTreeMap;

use super::{Columns, FaceKey, SIZE, Slices, cell_of, merge_slice, mesh_greedy};
use crate::appearance::BlockAppearances;
use crate::chunk::storage::BlockId;
use crate::mesher::{FACES, PaddedChunk};
use crate::registry::BlockRegistry;

/// How the faces of full cubes merge: numbers of quads. What each question leaves out of a face's
/// look is all that changes, so the difference with [`Self::quads`] is what it costs. A block
/// counts the quads that begin on it: with one that looks the same, they share theirs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Merging {
    /// The faces seen, a quad each were nothing merged.
    pub faces: u64,
    /// The quads drawn.
    pub quads: u64,
    /// Did ambient occlusion not count.
    pub without_occlusion: u64,
    /// Did light not count.
    pub without_light: u64,
    /// Did neither: what remains is the shape of the land and its blocks' looks.
    pub without_shading: u64,
}

impl Merging {
    pub fn add(&mut self, other: Self) {
        self.faces += other.faces;
        self.quads += other.quads;
        self.without_occlusion += other.without_occlusion;
        self.without_light += other.without_light;
        self.without_shading += other.without_shading;
    }
}

/// The triangles of one block's cells, but for its moving parts'.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BlockTriangles {
    /// All that is drawn: its cube's faces, its boxes', its fluid's surface, its model.
    pub drawn: u64,
    /// Of those, its free model's.
    pub model: u64,
    /// How its cube's faces merge; those of boxes do too, and are only counted once drawn.
    pub merging: Merging,
}

impl BlockTriangles {
    pub fn add(&mut self, other: Self) {
        self.drawn += other.drawn;
        self.model += other.model;
        self.merging.add(other.merging);
    }
}

/// The triangles of the chunk `padded` was sampled from, by block, in the order of their ids.
#[must_use]
pub fn census(
    padded: &PaddedChunk,
    registry: &BlockRegistry,
    appearances: &BlockAppearances,
) -> Vec<(BlockId, BlockTriangles)> {
    let mut blocks: BTreeMap<BlockId, BlockTriangles> = BTreeMap::new();
    let buckets = mesh_greedy(padded, registry, appearances).split_buckets(registry, appearances);
    for mesh in [&buckets.opaque, &buckets.cutout, &buckets.translucent] {
        for quad in mesh.indices.as_chunks::<6>().0 {
            if let Some(&block) = mesh.blocks.get(quad[0] as usize) {
                blocks.entry(block).or_default().drawn += 2;
            }
        }
    }
    for cell in &buckets.models.cells {
        let faces = appearances
            .models()
            .faces(cell.block, cell.moved, cell.hidden, cell.links);
        let triangles: u64 = faces.map(|face| if face.both_sides { 4 } else { 2 }).sum();
        let of_its_block = blocks.entry(cell.block).or_default();
        of_its_block.drawn += triangles;
        of_its_block.model += triangles;
    }
    count_merging(padded, registry, appearances, |block, merging| {
        blocks.entry(block).or_default().merging.add(merging);
    });
    blocks.into_iter().collect()
}

/// Finds the faces of cubes as [`mesh_greedy`] does, and gives `count` those of each block, and
/// the quads that begin on it, a few at a time.
fn count_merging(
    padded: &PaddedChunk,
    registry: &BlockRegistry,
    appearances: &BlockAppearances,
    mut count: impl FnMut(BlockId, Merging),
) {
    let columns = Columns::new(padded, registry, appearances);
    let uniform = padded.uniform_light(|c| columns.is_opaque(c));
    let mut slices = Slices::new();
    for axes in &FACES {
        let mut any = slices.find_visible(axes, &columns);
        while any != 0 {
            let bit = any.trailing_zeros() as usize;
            any &= any - 1;
            slices.fill(axes, bit, padded, &columns, registry, appearances, uniform);
            let block = |at| padded.get(cell_of(axes, bit - 1, at));
            for (v, row) in slices.rows.iter().enumerate() {
                for u in (0..SIZE).filter(|u| row >> u & 1 != 0) {
                    let one = Merging {
                        faces: 1,
                        ..Merging::default()
                    };
                    count(block([u, v]), one);
                }
            }
            let mut quads = |seen: fn(FaceKey) -> FaceKey, one: Merging| {
                let mut rows = slices.rows;
                let keys: Vec<_> = slices.keys.iter().map(|&key| seen(key)).collect();
                merge_slice(&mut rows, &keys, |at, _, _| count(block(at), one));
            };
            let none = Merging::default();
            quads(|key| key, Merging { quads: 1, ..none });
            let one = Merging {
                without_occlusion: 1,
                ..none
            };
            quads(FaceKey::without_occlusion, one);
            let one = Merging {
                without_light: 1,
                ..none
            };
            quads(FaceKey::without_light, one);
            let one = Merging {
                without_shading: 1,
                ..none
            };
            quads(|key| key.without_occlusion().without_light(), one);
        }
    }
}
