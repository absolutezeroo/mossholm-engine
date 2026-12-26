//! What the triangles in view are made of: added up chunk by chunk, then told whole.

use std::collections::{BTreeMap, HashMap};

use game_voxel::{BlockId, BlockRegistry, ChunkPos, mesher::BlockTriangles};
use serde::Serialize;

use crate::terrain::chunks::{Bucket, Counted, MeshSize};

/// Some chunks and what they draw.
#[derive(Serialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Drawn {
    pub chunks: u64,
    pub triangles: u64,
}

/// What some blocks draw and why, in triangles. The parts kept apart are what drawing them alike
/// would save: they overlap, and `by_shading` is that of both together.
#[derive(Serialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Made {
    pub drawn: u64,
    /// What it would be, were no face merged with the next.
    pub unmerged: u64,
    /// Of what is drawn: the faces of full cubes, whose merging is told below.
    pub cubes: u64,
    /// The boxes of the shapes, merged, and the surfaces of the fluids.
    pub shapes: u64,
    /// The free models.
    pub models: u64,
    /// Kept apart by ambient occlusion alone, by light alone, by both.
    pub by_occlusion: u64,
    pub by_light: u64,
    pub by_shading: u64,
}

impl From<BlockTriangles> for Made {
    fn from(block: BlockTriangles) -> Self {
        let merging = block.merging;
        let cubes = 2 * merging.quads;
        let shapes = block.drawn.saturating_sub(cubes + block.model);
        // Merging takes the first faces it can: with fewer things to tell them apart, it may now
        // and then end with a quad more.
        let saved = |without: u64| 2 * merging.quads.saturating_sub(without);
        Self {
            drawn: block.drawn,
            unmerged: 2 * merging.faces + shapes + block.model,
            cubes,
            shapes,
            models: block.model,
            by_occlusion: saved(merging.without_occlusion),
            by_light: saved(merging.without_light),
            by_shading: saved(merging.without_shading),
        }
    }
}

/// The chunks of a ring around the camera, in chunks: from `from` to under `to`.
#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ring {
    pub from: u32,
    /// `None`: as far as there are any.
    pub to: Option<u32>,
    pub drawn: Drawn,
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
pub struct BlockPart {
    /// Its registry name, all its states together.
    pub name: String,
    pub made: Made,
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
pub struct HeavyChunk {
    pub chunk: [i32; 3],
    pub triangles: u64,
    /// The block that draws the most there, once it is counted.
    pub mostly: Option<String>,
}

/// A pass of the graphics card, as it counted itself.
#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pass {
    pub name: &'static str,
    /// Triangles sent to it, and those left on the screen's surface.
    pub sent: u64,
    pub on_screen: u64,
}

/// By how it is drawn, in triangles.
#[derive(Serialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Buckets {
    pub opaque: u64,
    pub cutout: u64,
    pub translucent: u64,
    pub models: u64,
}

impl Buckets {
    fn add(&mut self, bucket: Bucket, triangles: u64) {
        *match bucket {
            Bucket::Opaque => &mut self.opaque,
            Bucket::Cutout => &mut self.cutout,
            Bucket::Translucent => &mut self.translucent,
            Bucket::Models => &mut self.models,
        } += triangles;
    }
}

/// The triangles the client draws. All but the first two numbers and the passes are of the chunks
/// in the camera's view, those behind a hill included: only the card knows it skips them.
#[derive(Serialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct TriangleReport {
    /// Of every chunk mesh, and of the far view's.
    pub loaded: u64,
    pub far_view: u64,
    pub in_view: Drawn,
    pub buckets: Buckets,
    pub rings: Vec<Ring>,
    /// The chunks counted block by block so far, and the triangles of their moving parts, which no
    /// block is given.
    pub counted: Drawn,
    pub moving_parts: u64,
    /// Of the chunks counted, all blocks together, then by block, the most first.
    pub made: Made,
    pub blocks: Vec<BlockPart>,
    /// The heaviest first.
    pub heaviest: Vec<HeavyChunk>,
    /// Empty where the card is not asked (`DebugSettings::gpu_timings`) or cannot say.
    pub passes: Vec<Pass>,
}

/// The heaviest chunks a report names.
const HEAVIEST: usize = 5;

/// A report in the making.
#[derive(Debug, Default)]
pub struct Tally {
    in_view: Drawn,
    buckets: Buckets,
    rings: Vec<Drawn>,
    counted: Drawn,
    moving_parts: u64,
    blocks: HashMap<BlockId, BlockTriangles>,
    /// The heaviest first, each with the block that draws the most there.
    heaviest: Vec<(u64, ChunkPos, Option<BlockId>)>,
}

impl Tally {
    /// Adds chunk `pos`, in view, `away` chunks from the camera, which draws `meshes`; `counted`,
    /// when it has been. The rings end at `rings`, the nearest first.
    pub fn add(
        &mut self,
        pos: ChunkPos,
        away: f32,
        rings: &[u32],
        meshes: &[(Bucket, MeshSize)],
        counted: Option<&Counted>,
    ) {
        let triangles: u64 = meshes.iter().map(|(_, size)| size.triangles).sum();
        for &(bucket, size) in meshes {
            self.buckets.add(bucket, size.triangles);
        }
        let ring = rings.iter().position(|&end| away < end as f32);
        self.rings.resize(rings.len() + 1, Drawn::default());
        let ring = self.rings.get_mut(ring.unwrap_or(rings.len()));
        for drawn in [Some(&mut self.in_view), ring].into_iter().flatten() {
            drawn.chunks += 1;
            drawn.triangles += triangles;
        }

        let mut mostly = None;
        if let Some(blocks) = counted {
            let mut of_blocks = 0;
            for &(block, triangles) in blocks {
                self.blocks.entry(block).or_default().add(triangles);
                of_blocks += triangles.drawn;
            }
            self.counted.chunks += 1;
            self.counted.triangles += triangles;
            self.moving_parts += triangles.saturating_sub(of_blocks);
            mostly = blocks.iter().max_by_key(|(_, made)| made.drawn);
        }
        let place = self
            .heaviest
            .partition_point(|&(heavier, ..)| heavier >= triangles);
        if place < HEAVIEST {
            let mostly = mostly.map(|&(block, _)| block);
            self.heaviest.insert(place, (triangles, pos, mostly));
            self.heaviest.truncate(HEAVIEST);
        }
    }

    /// What was added up, the blocks named by `registry`.
    pub fn report(self, rings: &[u32], registry: Option<&BlockRegistry>) -> TriangleReport {
        // Its type's name: how it is turned or halved is written after it.
        let name = |block: BlockId| {
            let name = registry.and_then(|registry| registry.name(block));
            let name = name.and_then(|name| name.split('[').next());
            name.map_or_else(|| format!("#{}", block.0), str::to_owned)
        };
        let mut all = BlockTriangles::default();
        let mut by_name: BTreeMap<String, BlockTriangles> = BTreeMap::new();
        for (&block, &triangles) in &self.blocks {
            all.add(triangles);
            by_name.entry(name(block)).or_default().add(triangles);
        }
        let mut blocks: Vec<BlockPart> = by_name
            .into_iter()
            .map(|(name, triangles)| BlockPart {
                name,
                made: triangles.into(),
            })
            .collect();
        blocks.sort_by_key(|block| std::cmp::Reverse(block.made.drawn));
        let from = std::iter::once(0).chain(rings.iter().copied());
        let to = rings.iter().copied().map(Some).chain([None]);
        TriangleReport {
            in_view: self.in_view,
            buckets: self.buckets,
            rings: from
                .zip(to)
                .zip(self.rings)
                .map(|((from, to), drawn)| Ring { from, to, drawn })
                .collect(),
            counted: self.counted,
            moving_parts: self.moving_parts,
            made: all.into(),
            blocks,
            heaviest: self
                .heaviest
                .into_iter()
                .map(|(triangles, pos, mostly)| HeavyChunk {
                    chunk: [pos.x, pos.y, pos.z],
                    triangles,
                    mostly: mostly.map(name),
                })
                .collect(),
            ..TriangleReport::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use game_voxel::mesher::Merging;

    use super::*;

    const RINGS: [u32; 2] = [4, 8];

    fn meshes(triangles: u64) -> [(Bucket, MeshSize); 1] {
        let size = MeshSize {
            vertices: 2 * triangles,
            triangles,
        };
        [(Bucket::Opaque, size)]
    }

    /// 100 faces drawn as 20 quads, 12 were it not for the light, and a box.
    fn block() -> BlockTriangles {
        BlockTriangles {
            drawn: 52,
            model: 0,
            merging: Merging {
                faces: 100,
                quads: 20,
                without_occlusion: 21,
                without_light: 12,
                without_shading: 10,
            },
        }
    }

    #[test]
    fn what_a_block_draws_is_told_apart() {
        let made = Made::from(block());
        let expected = Made {
            drawn: 52,
            unmerged: 212,
            cubes: 40,
            shapes: 12,
            models: 0,
            by_occlusion: 0,
            by_light: 16,
            by_shading: 20,
        };
        assert_eq!(made, expected);
    }

    #[test]
    fn chunks_are_added_up_by_distance_and_by_block() {
        let mut tally = Tally::default();
        let counted = vec![
            (BlockId(1), block()),
            (BlockId(2), BlockTriangles::default()),
        ];
        let at = |x| ChunkPos::new(x, 0, 0);
        tally.add(at(0), 0.5, &RINGS, &meshes(60), Some(&counted));
        tally.add(at(5), 5.0, &RINGS, &meshes(500), None);
        tally.add(at(9), 9.0, &RINGS, &meshes(52), Some(&counted));
        let report = tally.report(&RINGS, None);

        let drawn = |chunks, triangles| Drawn { chunks, triangles };
        assert_eq!(report.in_view, drawn(3, 612));
        assert_eq!(report.buckets.opaque, 612);
        let rings: Vec<_> = report
            .rings
            .iter()
            .map(|r| (r.from, r.to, r.drawn))
            .collect();
        let expected = [
            (0, Some(4), drawn(1, 60)),
            (4, Some(8), drawn(1, 500)),
            (8, None, drawn(1, 52)),
        ];
        assert_eq!(rings, expected);
        assert_eq!(report.counted, drawn(2, 112));
        assert_eq!(report.moving_parts, 8, "what no block of the first draws");
        assert_eq!(report.made.drawn, 104);
        let blocks: Vec<_> = report.blocks.iter().map(|b| b.name.as_str()).collect();
        assert_eq!(blocks, ["#1", "#2"], "the most first");
        let heaviest: Vec<_> = report
            .heaviest
            .iter()
            .map(|chunk| (chunk.chunk[0], chunk.mostly.as_deref()))
            .collect();
        assert_eq!(heaviest, [(5, None), (0, Some("#1")), (9, Some("#1"))]);
    }

    #[test]
    fn only_the_heaviest_chunks_are_named() {
        let mut tally = Tally::default();
        for triangles in [3, 9, 1, 7, 5, 8, 2] {
            let pos = ChunkPos::new(triangles as i32, 0, 0);
            tally.add(pos, 0.0, &RINGS, &meshes(triangles), None);
        }
        let report = tally.report(&RINGS, None);
        let heaviest: Vec<u64> = report
            .heaviest
            .iter()
            .map(|chunk| chunk.triangles)
            .collect();
        assert_eq!(heaviest, [9, 8, 7, 5, 3]);
    }
}
