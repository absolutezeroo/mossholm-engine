//! The variants of connected, tapered and corner blocks, made from the shapes their file writes.

use std::collections::BTreeMap;

use game_voxel::{
    Face,
    shape::{Box16, CellTurn, CornerShapes, FaceSupport, Footprint, Shape, StateShapes},
};

use super::box_of;
use super::states::local_shapes;
use super::turn::{is_flipped, turn_of};
use crate::blocks::BlockEntry;
use crate::blocks::components::Component;

/// A connected block's 16 variants (ADR 0034 amendment of 2026-12-19), in mask order (bit `i`
/// for `game_voxel::shape::CONNECTION_FACES[i]`: north, east, south, west): the post, and the arm
/// (authored toward the front, north) turned toward each side of the mask, **concatenated**
/// (never `Shape::union`, which would cut the rails apart); an arm and the arm across the
/// post merge into one rail through it when their sections match and the post spans the gap,
/// so a block of two rails per arm fits the box cap. Collision, when it `collides`, and selection
/// alike; nothing may rise past the cell (one block tall, the owner's choice).
pub(in crate::blocks) fn connected_variants(
    post: &[[u8; 6]],
    arm: &[[u8; 6]],
    straight_post: bool,
    collides: bool,
) -> Result<[CornerShapes; game_voxel::shape::CONNECTION_VARIANTS], String> {
    if post.is_empty() || arm.is_empty() {
        return Err("`connected` needs a `post` and an `arm`, each one box at least".to_owned());
    }
    let post: Vec<Box16> = post.iter().copied().map(box_of).collect();
    let arm: Vec<Box16> = arm.iter().copied().map(box_of).collect();
    if post.iter().chain(&arm).any(|one| one.max[1] > 16) {
        return Err(
            "a connected block is one block tall: no box of its post or arm rises past the \
             cell (y up to 16)"
                .to_owned(),
        );
    }
    // Each box valid for its role (inside the cell, min below max), and the arm turnable.
    Shape::collision(post.clone()).map_err(|error| format!("post: {error}"))?;
    let arm_shape = Shape::collision(arm.clone()).map_err(|error| format!("arm: {error}"))?;
    // A quarter counter-clockwise from above brings the front (north) to the west.
    let toward = |quarters: u8| -> Result<Vec<Box16>, String> {
        arm_shape
            .turned(CellTurn::about_y(quarters))
            .map(|shape| shape.boxes().to_vec())
            .ok_or_else(|| "the arm cannot turn about the vertical".to_owned())
    };
    // North, east, south, west: no turn, three quarters, two, one.
    let arms = [toward(0)?, toward(3)?, toward(2)?, toward(1)?];
    let mut variants: [CornerShapes; game_voxel::shape::CONNECTION_VARIANTS] =
        std::array::from_fn(|_| CornerShapes::default());
    for (mask, slot) in variants.iter_mut().enumerate() {
        // A smooth wall: two opposite sides only (north and south, or east and west).
        let straight = mask == 0b0101 || mask == 0b1010;
        // Without its post, nothing bridges two arms that do not touch (review of C1-C4).
        let post_here: &[Box16] = if straight && !straight_post {
            &[]
        } else {
            &post
        };
        let mut boxes = post_here.to_vec();
        for (bit, boxes_of_arm) in arms.iter().enumerate() {
            if mask & (1 << bit) != 0 {
                boxes.extend(boxes_of_arm.iter().copied());
            }
        }
        let boxes = through_rails(boxes, post_here);
        let shape = |selection: bool| {
            if selection {
                Shape::selection(boxes.clone())
            } else {
                Shape::collision(boxes.clone())
            }
            .map_err(|error| format!("the variant of mask {mask:04b}: {error}"))
        };
        *slot = CornerShapes {
            collision: if collides {
                shape(false)?
            } else {
                Shape::default()
            },
            selection: shape(true)?,
        };
    }
    Ok(variants)
}

/// A tapered stack's three parts, each one box at least, inside the cell and
/// valid for both roles; `(base, middle, tip)`, authored standing on the floor.
pub(in crate::blocks) fn tapered_parts(
    base: &[[u8; 6]],
    middle: &[[u8; 6]],
    tip: &[[u8; 6]],
) -> Result<[Vec<Box16>; 3], String> {
    let mut parts: [Vec<Box16>; 3] = Default::default();
    for (slot, (name, boxes)) in
        parts
            .iter_mut()
            .zip([("base", base), ("middle", middle), ("tip", tip)])
    {
        if boxes.is_empty() {
            return Err(format!("`tapered` needs a `{name}` of one box at least"));
        }
        let boxes: Vec<Box16> = boxes.iter().copied().map(box_of).collect();
        if boxes.iter().any(|one| one.max[1] > 16) {
            return Err(format!(
                "`tapered`'s `{name}` rises past the cell: a segment is one block tall"
            ));
        }
        Shape::collision(boxes.clone()).map_err(|error| format!("{name}: {error}"))?;
        Shape::selection(boxes.clone()).map_err(|error| format!("{name}: {error}"))?;
        *slot = boxes;
    }
    Ok(parts)
}

/// A tapered state's 16 variants, by the mask `BlockRegistry::connection_mask` reads for a
/// vertical stack (bit 0: the cell below continues the stack, bit 1: the cell above does;
/// the masks past 3 never occur and repeat them): on the side it is attached to (below a
/// standing one, above a hanging one: `half=top`) rock and on the other more stack is the base,
/// stack on both the middle, and nothing beyond it the tip; each part turned with the state.
pub(in crate::blocks) fn tapered_variants(
    base: &[[u8; 6]],
    middle: &[[u8; 6]],
    tip: &[[u8; 6]],
    values: &BTreeMap<&str, &str>,
) -> Result<[CornerShapes; game_voxel::shape::CONNECTION_VARIANTS], String> {
    let [base, middle, tip] = tapered_parts(base, middle, tip)?;
    let turn = turn_of(values);
    let flipped = is_flipped(values);
    let part = |boxes: &[Box16]| -> Result<CornerShapes, String> {
        let turned = |shape: Shape| {
            shape
                .turned(turn)
                .ok_or_else(|| "a `tapered` part cannot turn with this state".to_owned())
        };
        Ok(CornerShapes {
            collision: turned(Shape::collision(boxes.to_vec()).map_err(|e| e.to_string())?)?,
            selection: turned(Shape::selection(boxes.to_vec()).map_err(|e| e.to_string())?)?,
        })
    };
    let parts = [part(&base)?, part(&middle)?, part(&tip)?];
    Ok(std::array::from_fn(|mask| {
        parts[tapered_part(mask, flipped)].clone()
    }))
}

/// The part (0 base, 1 middle, 2 tip) a tapered segment takes from its stack's vertical
/// mask (bit 0 below, bit 1 above, in the world), `flipped` for a hanging one (`half=top`):
/// the stack on its free side only, after the rock, is the base, on both sides the middle,
/// nothing beyond it the tip. Its shapes ([`tapered_variants`]) and its look (an appearance's
/// `parts`) read the same part.
pub(crate) fn tapered_part(mask: usize, flipped: bool) -> usize {
    let (below, above) = (mask & 1 != 0, mask & 2 != 0);
    // The attached side and the free one, in the world.
    let (attached, free) = if flipped {
        (above, below)
    } else {
        (below, above)
    };
    match (attached, free) {
        (false, true) => 0,
        (true, true) => 1,
        (_, false) => 2,
    }
}

/// `boxes` with every two arms across the post merged into one rail through it: equal on two
/// axes, and on the third touching (a smooth wall's arms meeting in the middle) or the post
/// (one of `post`'s boxes) spanning the gap between them and covering their section. Merged
/// until no pair is left; the order of the result is the shape's, which sorts its boxes.
/// Exact: the merged box covers only what the two boxes and the post covered.
fn through_rails(mut boxes: Vec<Box16>, post: &[Box16]) -> Vec<Box16> {
    'merge: loop {
        for i in 0..boxes.len() {
            for j in i + 1..boxes.len() {
                let (a, b) = (boxes[i], boxes[j]);
                for axis in 0..3 {
                    let others = [(axis + 1) % 3, (axis + 2) % 3];
                    let same = others
                        .iter()
                        .all(|&o| a.min[o] == b.min[o] && a.max[o] == b.max[o]);
                    if !same {
                        continue;
                    }
                    let gap = (a.max[axis].min(b.max[axis]), a.min[axis].max(b.min[axis]));
                    let touching = gap.1 <= gap.0;
                    let bridged = touching
                        || post.iter().any(|p| {
                            others
                                .iter()
                                .all(|&o| p.min[o] <= a.min[o] && a.max[o] <= p.max[o])
                                && p.min[axis] <= gap.0
                                && gap.1 <= p.max[axis]
                        });
                    if bridged {
                        let mut rail = a;
                        rail.min[axis] = a.min[axis].min(b.min[axis]);
                        rail.max[axis] = a.max[axis].max(b.max[axis]);
                        boxes[i] = rail;
                        boxes.remove(j);
                        continue 'merge;
                    }
                }
            }
        }
        return boxes;
    }
}

/// What a connected state offers its neighbours on each face: what **every** variant offers
/// (ADR 0034 amendment of 2026-12-19, as corners narrow theirs), since the support a state
/// offers cannot depend on its neighbours. Its post; for a smooth wall, only what its straight
/// runs share with its post.
pub(super) fn common_support(
    variants: &[CornerShapes; game_voxel::shape::CONNECTION_VARIANTS],
) -> [FaceSupport; 6] {
    Face::ALL.map(|face| {
        let rows = variants
            .iter()
            .fold(Footprint::FULL.0, |mut rows, variant| {
                let offered = match variant.collision.face_support(face) {
                    FaceSupport::None => [0; 16],
                    FaceSupport::Full => Footprint::FULL.0,
                    FaceSupport::Footprint(footprint) => footprint.0,
                };
                for (row, other) in rows.iter_mut().zip(offered) {
                    *row &= other;
                }
                rows
            });
        FaceSupport::of_footprint(Footprint(rows))
    })
}

/// The corner variants of a state of a block with `corners`, in `Corner::ALL`'s
/// order, made in the local frame from its shapes (an outer corner on a side: the shape and
/// itself turned so its back is on that side, in common; an inner one: both together), then
/// turned as the state is. `state`'s occlusion and offered support are narrowed to what every
/// variant shares (the two outer corners' common part, which each other variant holds), so
/// what a neighbour reads never depends on the corner (no rule reads two cells away).
pub(super) fn corner_variants(
    block: &BlockEntry,
    components: &[&Component],
    values: &BTreeMap<&str, &str>,
    state: &mut StateShapes,
) -> Result<[CornerShapes; 4], String> {
    let (mut collision, mut selection) = (None, None);
    for component in components {
        if let Component::Shape {
            collision: c,
            selection: s,
        } = component
        {
            (collision, selection) = (c.as_ref(), s.as_ref());
        }
    }
    let (collision, selection) = local_shapes(block, collision, selection, values)?;
    let turn = turn_of(values);
    // A quarter counter-clockwise from above brings the back (+Z) to the right (+X); three
    // bring it to the left.
    let made = |shape: &Shape, quarters: u8, outer: bool| -> Result<Shape, String> {
        let turned = shape
            .turned(CellTurn::about_y(quarters))
            .ok_or_else(|| "a corner's shape cannot turn about the vertical".to_owned())?;
        let combined = if outer {
            shape.intersection(&turned)
        } else {
            shape.union(&turned)
        }
        .map_err(|error| format!("a corner of this shape: {error}"))?;
        combined.turned(turn).ok_or_else(|| {
            "a corner's collision rising past the cell cannot turn with this state".to_owned()
        })
    };
    let variant = |quarters: u8, outer: bool| -> Result<CornerShapes, String> {
        Ok(CornerShapes {
            collision: made(&collision, quarters, outer)?,
            selection: made(&selection, quarters, outer)?,
        })
    };
    let (outer_left, outer_right) = (variant(3, true)?, variant(1, true)?);
    let (inner_left, inner_right) = (variant(3, false)?, variant(1, false)?);
    let shared = |left: &Shape, right: &Shape| {
        left.intersection(right)
            .map_err(|error| format!("a corner of this shape: {error}"))
    };
    let common_collision = shared(&outer_left.collision, &outer_right.collision)?;
    let common_selection = shared(&outer_left.selection, &outer_right.selection)?;
    for (face, slot) in Face::ALL.into_iter().zip(state.support.iter_mut()) {
        *slot = narrowed(*slot, common_collision.face_support(face));
    }
    for face in Face::ALL {
        if common_selection.face_support(face) != FaceSupport::Full {
            state.occludes &= !(1 << face as u8);
        }
    }
    Ok([outer_left, outer_right, inner_left, inner_right])
}

/// The part of a face both supports offer.
fn narrowed(one: FaceSupport, other: FaceSupport) -> FaceSupport {
    match (one, other) {
        (FaceSupport::None, _) | (_, FaceSupport::None) => FaceSupport::None,
        (FaceSupport::Full, kept) | (kept, FaceSupport::Full) => kept,
        (FaceSupport::Footprint(a), FaceSupport::Footprint(b)) => {
            let mut rows = a.0;
            for (row, other_row) in rows.iter_mut().zip(b.0) {
                *row &= other_row;
            }
            FaceSupport::of_footprint(Footprint(rows))
        }
    }
}
