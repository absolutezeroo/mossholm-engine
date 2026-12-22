//! Fixtures shared by the meshers' tests: small registries, and worlds given as block lists.
//! The benches have their own (`benches/support/fixtures.rs`): they build against the library
//! without `cfg(test)`.

use std::collections::BTreeMap;

use super::PaddedChunk;
use crate::chunk::storage::{BlockId, ChunkStorage};
use crate::light::ChunkCells;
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
    shaped_registry_with_branches(blocks, &[])
}

/// [`shaped_registry`], then each of `branches` as a branching type (forests stage B3, as
/// content compiles one: radius 1 to 8 in state order, `solid_from: 3`, each state's own
/// shapes its core, opaque at radius 8 only), its states' ids following the blocks'.
pub(super) fn shaped_registry_with_branches(
    blocks: &[(&str, BlockFlags, Option<Vec<crate::shape::Box16>>)],
    branches: &[&str],
) -> BlockRegistry {
    use crate::registry::{BlockTypeDef, Branching, PropertyDef};
    use crate::shape::{Shape, StateShapes};
    use crate::spatial::raycast::Face;
    let def = |name: &str, flags| BlockDef {
        name: name.to_owned(),
        flags,
        color: [0, 0, 0],
    };
    let radii = 1..=crate::shape::MAX_BRANCH_RADIUS;
    let defs = std::iter::once(def(AIR_NAME, BlockFlags::default()))
        .chain(blocks.iter().map(|(name, flags, _)| def(name, *flags)))
        .chain(branches.iter().flat_map(|name| {
            radii.clone().map(move |r| {
                let mut flags = BlockFlags::default();
                if r >= 3 {
                    flags = flags.union(BlockFlags::SOLID);
                }
                if r == crate::shape::MAX_BRANCH_RADIUS {
                    flags = flags.union(BlockFlags::OPAQUE);
                }
                def(&format!("{name}[radius={r}]"), flags)
            })
        }))
        .collect();
    let core = |r: u8| {
        let selection = Shape::selection(crate::shape::branch_boxes(r, [0; 6], 1)).unwrap();
        let collision =
            Shape::collision(crate::shape::branch_boxes(r, [0; 6], 3)).unwrap_or_default();
        let opaque = r == crate::shape::MAX_BRANCH_RADIUS;
        StateShapes {
            support: Face::ALL.map(|face| collision.face_support(face)),
            occludes: if opaque { crate::shape::ALL_FACES } else { 0 },
            collision,
            selection,
            needs: None,
        }
    };
    let branch_types = branches.iter().map(|name| BlockTypeDef {
        name: (*name).to_owned(),
        properties: vec![PropertyDef {
            name: "radius".to_owned(),
            values: radii.clone().map(|r| r.to_string()).collect(),
        }],
        default: vec![7],
        shapes: radii.clone().map(core).collect(),
        branching: Some(Branching {
            radii: radii.clone().collect(),
            solid_from: 3,
        }),
        ..BlockTypeDef::default()
    });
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
        .chain(branch_types)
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

/// A chunk of `blocks` alone, without second parts nor fluids.
pub(super) fn dry(blocks: &ChunkStorage) -> ChunkCells<'_> {
    ChunkCells {
        blocks,
        seconds: None,
        fluids: None,
    }
}
