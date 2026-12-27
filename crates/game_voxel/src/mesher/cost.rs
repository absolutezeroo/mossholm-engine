//! What the shape of a block costs the chunks full of it: the faces inside a mass of full cubes
//! are hidden, never those of a shape made of boxes, so a chunk full of one is the heaviest mesh a
//! player can build. The count is of the faces before any is merged, what the naive mesher draws:
//! the greedy one merges those that line up, and never draws more.

use super::boxes::inside_the_branch;
use super::drawn_as_boxes;
use crate::chunk::storage::BlockId;
use crate::registry::BlockRegistry;
use crate::shape::{CONNECTION_VARIANTS, Corner, GRID, ShapeVariant, branch_arm_face, face_axis};
use crate::spatial::raycast::Face;

/// Most faces a cell of `id` draws in a chunk full of it, whatever shape its neighbours choose;
/// `None` for a block that is not drawn box by box. A cell shared by two blocks draws both.
#[must_use]
pub fn most_box_faces(registry: &BlockRegistry, id: BlockId) -> Option<usize> {
    if !drawn_as_boxes(registry, id) {
        return None;
    }
    let mut variants: Vec<Option<ShapeVariant>> = vec![None];
    if registry.forms_corners(id) {
        variants.extend(Corner::ALL.map(|corner| Some(ShapeVariant::Corner(corner))));
    }
    if registry.connects_shapes(id) {
        let masks = (0..=u8::MAX).take(CONNECTION_VARIANTS);
        variants.extend(masks.map(|mask| Some(ShapeVariant::Connected(mask))));
    }
    if let Some((radius, _)) = registry.branch(id) {
        // Arms as wide as the core hide its faces, thinner ones leave them drawn.
        let arms = [radius, radius.saturating_sub(1)];
        variants = arms
            .map(|arm| Some(ShapeVariant::Branch { arms: [arm; 6] }))
            .to_vec();
    }
    variants
        .into_iter()
        .map(|variant| faces(registry, id, variant))
        .max()
}

/// The faces `id` draws as `variant` among cells of its own kind, by the rules of `push_boxes`.
fn faces(registry: &BlockRegistry, id: BlockId, variant: Option<ShapeVariant>) -> usize {
    let hidden = registry.occluded_faces(id);
    let branch = match variant {
        Some(ShapeVariant::Branch { arms }) => registry.branch(id).map(|(r, _)| (r, arms)),
        _ => None,
    };
    let shape = registry.selection_at(id, variant);
    let drawn = |one: &crate::shape::Box16| {
        let arm = branch.and_then(|(radius, _)| branch_arm_face(radius, one));
        let of_the_box = Face::ALL.into_iter().filter(|&face| {
            let (axis, positive) = face_axis(face);
            let on_boundary = if positive {
                one.max[axis] >= GRID
            } else {
                one.min[axis] == 0
            };
            let covered = on_boundary && hidden & (1 << face.opposite() as u8) != 0;
            let inside = branch.is_some_and(|(radius, arms)| {
                inside_the_branch(radius, arms, arm, face, on_boundary, || true)
            });
            !covered && !inside
        });
        of_the_box.count()
    };
    shape.boxes().iter().map(drawn).sum()
}

#[cfg(test)]
mod tests {
    use super::super::fixtures::{OPAQUE, shaped_registry_with_branches};
    use super::*;
    use crate::appearance::BlockAppearances;
    use crate::mesher::{PaddedChunk, mesh_greedy, mesh_naive};
    use crate::shape::Box16;
    use crate::spatial::coords::{CHUNK_VOLUME, ChunkPos};

    const CUBE: BlockId = BlockId(1);
    const HALF: BlockId = BlockId(2);
    const COMB: BlockId = BlockId(3);
    /// Radius 1; the others follow.
    const THIN: BlockId = BlockId(4);
    const FULL_BRANCH: BlockId = BlockId(11);

    fn registry() -> BlockRegistry {
        let boxes = |list: &[([u8; 3], [u8; 3])]| {
            Some(list.iter().map(|&(min, max)| Box16 { min, max }).collect())
        };
        // As many boxes as a shape has at most, none touching another.
        let comb: Vec<_> = (0..8_u8)
            .map(|n| ([2 * n, 1, 1], [2 * n + 1, 15, 15]))
            .collect();
        shaped_registry_with_branches(
            &[
                ("test:cube", OPAQUE, None),
                ("test:half", OPAQUE, boxes(&[([0, 0, 0], [16, 8, 16])])),
                ("test:comb", OPAQUE, boxes(&comb)),
            ],
            &["test:branch"],
        )
    }

    /// The count is the naive mesher's own, for a chunk full of the block inside a world full of it, and
    /// the most the greedy one draws.
    #[test]
    fn a_chunk_full_of_boxes_draws_what_is_announced() {
        let registry = registry();
        let appearances = BlockAppearances::default();
        for (id, faces) in [(HALF, 6), (COMB, 48), (THIN, 20), (BlockId(9), 20)] {
            let padded = PaddedChunk::sample(ChunkPos::new(0, 0, 0), |_| id);
            let drawn = [mesh_naive, mesh_greedy]
                .map(|mesh| mesh(&padded, &registry, &appearances).indices.len() / 6);
            assert_eq!(drawn[0], CHUNK_VOLUME * faces, "{id:?}");
            assert!(0 < drawn[1] && drawn[1] <= drawn[0], "{id:?}: {drawn:?}");
            let most = most_box_faces(&registry, id).unwrap();
            assert!(most >= faces, "{id:?}: {most} announced, {faces} drawn");
        }
        assert_eq!(most_box_faces(&registry, HALF), Some(6));
        assert_eq!(most_box_faces(&registry, COMB), Some(48));
        // A core of 2 with six arms of 1: four sides an arm, and the core's six faces.
        assert_eq!(most_box_faces(&registry, BlockId(5)), Some(30));
    }

    /// A face left out as inside a branch has another part of the branch in front of the whole of
    /// it. Failed before: a stem that runs through its cell and has a limb as wide as itself drew
    /// nothing of its side around the limb.
    #[test]
    fn a_face_left_out_of_a_branch_is_covered_whole() {
        for radius in [1_u8, 3, 7] {
            for code in 0..3_u32.pow(6) {
                let arms: [u8; 6] = std::array::from_fn(|face| {
                    [0, radius - 1, radius][(code / 3_u32.pow(face as u32) % 3) as usize]
                });
                let boxes = crate::shape::branch_boxes(radius, arms, 1);
                for one in &boxes {
                    let arm = branch_arm_face(radius, one);
                    for face in Face::ALL {
                        let (axis, positive) = face_axis(face);
                        let beyond = if positive {
                            one.max[axis]
                        } else {
                            one.min[axis].wrapping_sub(1)
                        };
                        // On the cell's side, the next cell has the rest of the branch.
                        if beyond >= GRID
                            || !inside_the_branch(radius, arms, arm, face, false, || true)
                        {
                            continue;
                        }
                        let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
                        for a in one.min[u]..one.max[u] {
                            for b in one.min[v]..one.max[v] {
                                let mut at = [beyond; 3];
                                (at[u], at[v]) = (a, b);
                                let covered = boxes.iter().any(|other| {
                                    (0..3).all(|i| other.min[i] <= at[i] && at[i] < other.max[i])
                                });
                                assert!(
                                    covered,
                                    "radius {radius}, arms {arms:?}, {face:?}: {at:?}"
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn a_full_cube_and_air_are_not_drawn_box_by_box() {
        let registry = registry();
        for id in [BlockId::AIR, CUBE, FULL_BRANCH] {
            assert_eq!(most_box_faces(&registry, id), None, "{id:?}");
        }
    }
}
