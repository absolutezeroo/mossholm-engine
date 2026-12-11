//! What `benches/grass.rs` measures, behind one opaque type: a bench is a separate crate, and
//! exposing the grass types to it would make every setting reachable (and hide dead code).

use game_voxel::{BlockId, ChunkPos, ChunkStorage, LocalPos};

use super::GrassSettings;
use super::blades::{BladeParams, Lod, SECTIONS, SectionMask, Sides, build_blades};
use super::cards::{Above, CoverLooks};

/// A meadow chunk (1024 grass blocks with air above) and the default blade settings, built
/// once; [`MeadowBench::run`] generates its blades.
pub struct MeadowBench {
    chunk: ChunkStorage,
    looks: CoverLooks,
    params: BladeParams,
}

impl Default for MeadowBench {
    fn default() -> Self {
        let mut chunk = ChunkStorage::default();
        for x in 0..32 {
            for z in 0..32 {
                if let Some(pos) = LocalPos::new(x, 10, z) {
                    chunk.set(pos, BlockId(1));
                }
            }
        }
        Self {
            chunk,
            looks: CoverLooks::new(vec![None, Some([0.3, 0.5, 0.1])], None),
            params: BladeParams::new(&GrassSettings::default()),
        }
    }
}

impl MeadowBench {
    /// The blades at full density of the whole chunk, or of `section` alone (what an edit
    /// rebuilds), as a Bevy mesh when `mesh`; returns the vertex count.
    pub fn run(&self, section: Option<usize>, mesh: bool) -> usize {
        let lod: Lod = [self.params.blades(); SECTIONS];
        let sections = section.map_or(SectionMask::ALL, SectionMask::one);
        let blades = build_blades(
            ChunkPos::new(3, 0, -2),
            &self.chunk,
            Above::OutsideWorld,
            &Sides { chunks: [None; 8] },
            &self.looks,
            &self.params,
            &lod,
            sections,
        );
        let vertices = blades.vertex_count();
        if mesh {
            std::hint::black_box(blades.into_mesh());
        } else {
            std::hint::black_box(blades);
        }
        vertices
    }
}
