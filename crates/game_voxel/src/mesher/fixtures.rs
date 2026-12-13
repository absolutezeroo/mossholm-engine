//! Fixtures shared by the meshers' tests: small registries, and worlds given as block lists.
//! The benches have their own (`benches/support/fixtures.rs`): they build against the library
//! without `cfg(test)`.

use std::collections::BTreeMap;

use super::PaddedChunk;
use crate::chunk::storage::BlockId;
use crate::registry::{AIR_NAME, BlockDef, BlockFlags, BlockRegistry};
use crate::spatial::coords::ChunkPos;

/// Solid and opaque, like terrain blocks: hides the faces it touches and darkens the AO.
pub(super) const OPAQUE: BlockFlags = BlockFlags::SOLID.union(BlockFlags::OPAQUE);

/// `mossholm:air` as id 0, then `blocks` in order as ids 1, 2... (black map colour: the meshers
/// read only the flags).
pub(super) fn registry(blocks: &[(&str, BlockFlags)]) -> BlockRegistry {
    let def = |name: &str, flags| BlockDef {
        name: name.to_owned(),
        flags,
        color: [0, 0, 0],
    };
    let defs = std::iter::once(def(AIR_NAME, BlockFlags::default()))
        .chain(blocks.iter().map(|&(name, flags)| def(name, flags)))
        .collect();
    BlockRegistry::new(defs).unwrap()
}

/// The padded sample of `chunk` in a world made of `blocks` (world positions), air elsewhere.
pub(super) fn sample_blocks(chunk: ChunkPos, blocks: &[([i32; 3], BlockId)]) -> PaddedChunk {
    let world: BTreeMap<[i32; 3], BlockId> = blocks.iter().copied().collect();
    PaddedChunk::sample(chunk, |p| {
        world.get(&[p.x, p.y, p.z]).copied().unwrap_or(BlockId::AIR)
    })
}
