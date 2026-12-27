//! The shapes of each state: its file's boxes, turned as it is.

use std::collections::BTreeMap;

use game_voxel::{
    Face,
    shape::{Box16, FaceSupport, GRID, Need, Shape, StateShapes},
};

use super::turn::turn_of;
use super::{ShapeSpec, SupportSpec, area_boxes, doubled, shape_of};
use crate::blocks::BlockEntry;
use crate::blocks::components::{self, Component};

/// A state's collision and selection in the local frame, before its turn: the `shape`
/// written (`collision` and `selection` specs) or the defaults, a `half_cell` block's checks
/// and its `double` state.
pub(super) fn local_shapes(
    block: &BlockEntry,
    collision: Option<&ShapeSpec>,
    selection: Option<&ShapeSpec>,
    values: &BTreeMap<&str, &str>,
) -> Result<(Shape, Shape), String> {
    let collision = match collision {
        Some(spec) => shape_of(spec, false)?,
        None if block.solid => Shape::full(),
        None => Shape::EMPTY,
    };
    let selection = match selection {
        Some(spec) => shape_of(spec, true)?,
        None if collision.is_empty() => Shape::full(),
        None if collision.ramp().is_some() => collision.clone(),
        // The collision clipped to the cell: a post rising to 1.5 blocks is selected
        // up to its cell's top (a selection box never leaves the cell; review of B3-1b).
        None => Shape::selection(
            collision
                .boxes()
                .iter()
                .map(|one| Box16 {
                    min: one.min,
                    max: [one.max[0], one.max[1].min(GRID), one.max[2]],
                })
                .collect(),
        )
        .map_err(|error| error.to_string())?,
    };
    // A half-cell block's shape is its lower half, which the double state completes into the
    // full cube (review of B3-2b: the resolver finds a bottom half's open face at half height
    // and refuses a second click on a completed one because its top is then the cell's).
    if values.contains_key("half_cell") {
        let lower = |shape: &Shape| shape.boxes().iter().all(|one| one.max[1] <= GRID / 2);
        if !lower(&collision) || !lower(&selection) {
            return Err(
                "a `half_cell` block's `shape` is its lower half: every box within y 0 to 8"
                    .to_owned(),
            );
        }
    }
    let (collision, selection) = if values.get("half_cell") == Some(&"double") {
        let (collision, selection) = (doubled(&collision)?, doubled(&selection)?);
        if !collision.is_full() || !selection.is_full() {
            return Err(
                "a `half_cell` block's two halves must fill its cell: its lower half covers y 0 \
                 to 8 whole"
                    .to_owned(),
            );
        }
        (collision, selection)
    } else {
        (collision, selection)
    };
    Ok((collision, selection))
}

/// One state's shapes from its components, turned by its properties' `values`.
pub(super) fn state_shapes(
    block: &BlockEntry,
    components: &[&Component],
    values: &BTreeMap<&str, &str>,
) -> Result<StateShapes, String> {
    let (mut collision, mut selection, mut faces) = (None, None, None);
    let mut requires = None;
    for component in components {
        match component {
            Component::Shape {
                collision: c,
                selection: s,
            } => (collision, selection) = (c.as_ref(), s.as_ref()),
            Component::Support { faces: f } => faces = Some(f),
            Component::RequiresSupport { side, area, .. }
                if components::asks_support(block, values) =>
            {
                requires = Some((*side, area.as_ref()));
            }
            Component::RequiresSupport { .. }
            | Component::Orientable { .. }
            | Component::Half
            | Component::Mount
            | Component::HalfCell
            | Component::Replaceable
            | Component::Connects { .. }
            | Component::Corners
            | Component::Swing { .. }
            | Component::Interact { .. }
            | Component::Joins { .. }
            | Component::Connected { .. }
            | Component::Tapered { .. }
            | Component::Branching { .. }
            | Component::Light { .. }
            | Component::Surface { .. }
            | Component::Climbable { .. }
            | Component::Drag { .. }
            | Component::Carries { .. }
            | Component::Lift { .. }
            | Component::Field { .. }
            | Component::SkyCap { .. }
            | Component::Dampens { .. }
            | Component::Collapse { .. }
            | Component::Placed
            | Component::Fluid { .. }
            | Component::HoldsFluid
            | Component::Falls { .. }
            | Component::Floodable { .. }
            | Component::Becomes { .. }
            | Component::MultiCell { .. }
            | Component::Pushes { .. }
            | Component::Push { .. }
            | Component::Responds { .. }
            | Component::Timed { .. }
            | Component::Spreads { .. }
            | Component::Signal { .. }
            | Component::Senses { .. }
            | Component::Matches { .. }
            | Component::Network { .. }
            | Component::Hurts { .. }
            | Component::Cushions { .. }
            | Component::DestroysItems { .. }
            | Component::Script { .. }
            | Component::Container { .. }
            | Component::Opens { .. }
            | Component::KeepsData
            | Component::Works { .. }
            | Component::Gathers { .. }
            | Component::Throws { .. }
            | Component::Reservoir { .. }
            | Component::Draws { .. }
            | Component::Drains { .. }
            | Component::Worked { .. } => {}
        }
    }
    let (collision, selection) = local_shapes(block, collision, selection, values)?;
    let turn = turn_of(values);
    let collision = collision.turned(turn).ok_or_else(|| {
        "a ramp or a collision box rising past the cell cannot turn with this state (only the \
         vertical may hold it: not `half=top`, a laid `axis` or a `facing` up or down)"
            .to_owned()
    })?;
    // Selection boxes stay inside the cell, which every turn keeps: only a ramp is refused.
    let selection = selection
        .turned(turn)
        .ok_or_else(|| "a selected ramp stays upright in every state".to_owned())?;
    let mut support = Face::ALL.map(|face| collision.face_support(face));
    for (face, spec) in faces.into_iter().flatten() {
        let world = turn.face(face.face());
        let offered = match spec {
            SupportSpec::None => FaceSupport::None,
            SupportSpec::Full => FaceSupport::Full,
            SupportSpec::Area(rects) => area_boxes(face.face(), rects)?
                .turned(turn)
                .map_or(FaceSupport::None, |area| area.face_support(world)),
        };
        if let Some(slot) = support.get_mut(world as usize) {
            *slot = offered;
        }
    }
    let occludes = if block.opaque {
        Face::ALL
            .into_iter()
            .filter(|&face| selection.face_support(face) == FaceSupport::Full)
            .fold(0, |bits, face| bits | 1 << face as u8)
    } else {
        0
    };
    // What it needs to stand, its local side and area turned like its shapes.
    let needs = match requires {
        None => None,
        Some((side, area)) => {
            let local = side.local_face().face();
            let face = turn.face(local);
            let area = match area {
                None | Some(SupportSpec::Full) => FaceSupport::Full,
                Some(SupportSpec::None) => FaceSupport::None,
                Some(SupportSpec::Area(rects)) => area_boxes(local, rects)?
                    .turned(turn)
                    .map_or(FaceSupport::None, |area| area.face_support(face)),
            };
            Some(Need { face, area })
        }
    };
    Ok(StateShapes {
        collision,
        selection,
        support,
        occludes,
        needs,
    })
}

/// A branching state's own shapes (ADR 0034 amendment of 2026-12-21): its
/// core alone, what a reader that knows no neighbour sees, every arm being derived when read
/// (`BlockRegistry::variant_at`). It collides from `solid_from` on, offers what its collision
/// covers on each face (only radius 8 reaches one) and, when `opaque`, hides the faces its
/// core covers whole (radius 8 only: a thinner branch hides nothing, like a connected block).
pub(super) fn branch_core(radius: u8, solid_from: u8, opaque: bool) -> StateShapes {
    let collision = Shape::collision(game_voxel::shape::branch_boxes(radius, [0; 6], solid_from))
        .unwrap_or_default();
    let selection =
        Shape::selection(game_voxel::shape::branch_boxes(radius, [0; 6], 1)).unwrap_or_default();
    let occludes = if opaque {
        Face::ALL
            .into_iter()
            .filter(|&face| selection.face_support(face) == FaceSupport::Full)
            .fold(0, |bits, face| bits | 1 << face as u8)
    } else {
        0
    };
    StateShapes {
        support: Face::ALL.map(|face| collision.face_support(face)),
        collision,
        selection,
        occludes,
        needs: None,
    }
}
