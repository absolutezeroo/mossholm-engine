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

/// [`registry`] where a block may declare its selection and collision boxes (step B3-4): an
/// opaque block with boxes occludes the faces those boxes cover whole, as content compiles
/// it (`StateShapes`: support from the collision, occlusion of an opaque block).
pub(super) fn shaped_registry(
    blocks: &[(&str, BlockFlags, Option<Vec<crate::shape::Box16>>)],
) -> BlockRegistry {
    use crate::registry::BlockTypeDef;
    use crate::shape::{Shape, StateShapes};
    use crate::spatial::raycast::Face;
    let def = |name: &str, flags| BlockDef {
        name: name.to_owned(),
        flags,
        color: [0, 0, 0],
    };
    let defs = std::iter::once(def(AIR_NAME, BlockFlags::default()))
        .chain(blocks.iter().map(|(name, flags, _)| def(name, *flags)))
        .collect();
    let types = std::iter::once((AIR_NAME, None))
        .chain(
            blocks
                .iter()
                .map(|(name, _, boxes)| (*name, boxes.as_ref())),
        )
        .map(|(name, boxes)| BlockTypeDef {
            name: name.to_owned(),
            shapes: boxes
                .map(|boxes| {
                    let shape = Shape::selection(boxes.clone()).unwrap();
                    let support = Face::ALL.map(|face| shape.face_support(face));
                    let occludes = Face::ALL
                        .into_iter()
                        .filter(|&face| shape.face_support(face) == crate::shape::FaceSupport::Full)
                        .fold(0, |bits, face| bits | 1 << face as u8);
                    vec![StateShapes {
                        collision: Shape::collision(boxes.clone()).unwrap(),
                        selection: shape,
                        support,
                        occludes,
                        needs: None,
                    }]
                })
                .unwrap_or_default(),
            ..BlockTypeDef::default()
        })
        .collect();
    BlockRegistry::with_types(defs, types).unwrap()
}

/// The padded sample of `chunk` in a world made of `blocks` (world positions), air elsewhere.
pub(super) fn sample_blocks(chunk: ChunkPos, blocks: &[([i32; 3], BlockId)]) -> PaddedChunk {
    let world: BTreeMap<[i32; 3], BlockId> = blocks.iter().copied().collect();
    PaddedChunk::sample(chunk, |p| {
        world.get(&[p.x, p.y, p.z]).copied().unwrap_or(BlockId::AIR)
    })
}
