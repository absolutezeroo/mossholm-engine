//! Block shapes from components (ADR 0034): the `shape` and `support` components,
//! checked where they are written, then compiled per state into
//! [`game_voxel::shape::StateShapes`], turned from the block's local frame by the state's
//! orientation.
//!
//! ```ron
//! // content/mymod/blocks/lower_half.ron
//! (
//!     color: (120, 120, 125),
//!     components: [half, shape(collision: boxes([(0, 0, 0, 16, 8, 16)]))],
//! )
//! ```
//!
//! - **A slope** is `shape(collision: ramp(from: 0, to: 16))`, rising from its front to its back; a
//!   gentler one is two blocks, `ramp(from: 0, to: 8)` then `ramp(from: 8, to: 16)`. It turns about
//!   the vertical only, and forms no corner.
//! - **The local frame**: a block is authored as its default orientation: front −Z (north),
//!   right +X (east, the block's own right as it looks out of its front), up +Y. Boxes are
//!   `(min x, min y, min z, max x, max y, max z)` in sixteenths of a block; a support area's
//!   rectangles `(min u, min v, max u, max v)` on the face's plane (±X faces: u = z, v = y;
//!   ±Y: u = x, v = z; ±Z: u = x, v = y; see [`game_voxel::shape::Footprint`]). Faces: `down`, `up`,
//!   `front` (−Z), `back` (+Z), `left` (−X), `right` (+X).
//! - **Each state turns** by its reserved properties ([`turn_of`]): `half=top` flips it top to
//!   bottom, then `facing` turns it about the vertical (`north` unturned, `west`, `south`,
//!   `east`) or tips its front up or down, and `axis` lays its up along x or z; a vertical
//!   half (`half_cell` of `north`...`west`) turns its lower half against that side. A
//!   collision box rising past the cell (a post 1.5 blocks tall) may only keep the vertical: a
//!   state that would tip it is an error.
//! - **Defaults keep today's meaning**: collision the full cube when the file's `solid` is true
//!   (its default), none otherwise; selection the collision clipped to the cell, or the full
//!   cell when there is none (a block is always selectable: `empty` is for collision only); each face's support
//!   what the collision covers on it ([`game_voxel::shape::Shape::face_support`]), unless `support`
//!   names the face; occlusion the faces an `opaque` block's selection covers whole (partial
//!   occlusion waits for a measured need, ADR 0034). `SOLID` is then derived per state: a
//!   collision that is not empty.
//! - A permutation's `shape` or `support` replaces the root's **whole** (ADR 0033's rule): a
//!   field it leaves out takes the default above, not the root's value.
//! - A type declares shapes for all its states or none: only when some list (the root or a
//!   permutation's) holds `shape`, `support` or `requires_support`, so every other block keeps its flags' shapes
//!   and its bytes in the snapshot. Pack-wide named profiles wait for D05's offline generator
//!   experiment (the audit's verdict); `full` and `empty` are the engine's.

mod states;
mod turn;
mod variants;

use std::collections::BTreeMap;

use game_voxel::{
    Face,
    registry::BlockTypeDef,
    shape::{Box16, CellTurn, CornerShapes, FaceSupport, Shape, StateShapes},
};
use serde::Deserialize;

use super::BlockEntry;
use super::components::{self, Component, Placed};
use crate::ContentError;

use states::{branch_core, state_shapes};
use turn::turning_finely;
pub(crate) use turn::{fine_turn_of, is_flipped, orientation_of, turn_of};
pub(crate) use variants::tapered_part;
use variants::{common_support, corner_variants};
pub(super) use variants::{connected_variants, tapered_parts, tapered_variants};

/// A shape as a file writes it.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShapeSpec {
    /// The whole cell.
    Full,
    /// No box (collision only: a block is always selectable).
    Empty,
    /// Boxes `(min x, min y, min z, max x, max y, max z)` in sixteenths, at most
    /// [`game_voxel::shape::MAX_BOXES_PER_SHAPE`].
    Boxes(Vec<[u8; 6]>),
    /// A slope over the whole cell, from `from` sixteenths of a block at its front up to `to` at
    /// its back ([`game_voxel::shape::Ramp`]).
    Ramp { from: u8, to: u8 },
}

/// The support one face offers, as a file writes it.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SupportSpec {
    /// Nothing may stand on this face.
    None,
    /// The whole face.
    Full,
    /// Rectangles `(min u, min v, max u, max v)` of the face, at most [`game_voxel::shape::MAX_BOXES_PER_SHAPE`].
    Area(Vec<[u8; 4]>),
}

/// A face of the block's local frame.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LocalFace {
    Down,
    Up,
    /// −Z: where an oriented block faces.
    Front,
    Back,
    /// −X.
    Left,
    /// +X.
    Right,
}

impl LocalFace {
    /// The face as a file writes it.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Down => "down",
            Self::Up => "up",
            Self::Front => "front",
            Self::Back => "back",
            Self::Left => "left",
            Self::Right => "right",
        }
    }

    /// The face in the local frame's axes.
    #[must_use]
    pub const fn face(self) -> Face {
        match self {
            Self::Down => Face::NegY,
            Self::Up => Face::PosY,
            Self::Front => Face::NegZ,
            Self::Back => Face::PosZ,
            Self::Left => Face::NegX,
            Self::Right => Face::PosX,
        }
    }
}

/// A `support`'s faces, each named once: a face written twice is an error, never "the later
/// wins" (serde's map would keep the last silently; review of B3-1b).
pub(super) fn unique_faces<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<BTreeMap<LocalFace, SupportSpec>, D::Error> {
    struct Faces;

    impl<'de> serde::de::Visitor<'de> for Faces {
        type Value = BTreeMap<LocalFace, SupportSpec>;

        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("a map of faces (`up`, `front`...) to supports")
        }

        fn visit_map<A: serde::de::MapAccess<'de>>(
            self,
            mut map: A,
        ) -> Result<Self::Value, A::Error> {
            let mut faces = BTreeMap::new();
            // At most six distinct keys: the seventh entry is always a repeat.
            while let Some((face, spec)) = map.next_entry::<LocalFace, SupportSpec>()? {
                if faces.insert(face, spec).is_some() {
                    return Err(serde::de::Error::custom(format!(
                        "the face `{}` is named twice",
                        face.name()
                    )));
                }
            }
            Ok(faces)
        }
    }

    deserializer.deserialize_map(Faces)
}

/// What a box written as six numbers is.
const fn box_of(numbers: [u8; 6]) -> Box16 {
    let [x0, y0, z0, x1, y1, z1] = numbers;
    Box16 {
        min: [x0, y0, z0],
        max: [x1, y1, z1],
    }
}

/// `spec` as a collision shape (`selection` false) or a selection one.
fn shape_of(spec: &ShapeSpec, selection: bool) -> Result<Shape, String> {
    let boxes = match spec {
        ShapeSpec::Full => return Ok(Shape::full()),
        ShapeSpec::Empty if selection => {
            return Err(
                "a block is always selectable: `empty` is for its collision only".to_owned(),
            );
        }
        ShapeSpec::Empty => return Ok(Shape::EMPTY),
        ShapeSpec::Boxes(boxes) if boxes.is_empty() => {
            return Err(if selection {
                "a block is always selectable: `boxes` lists no box".to_owned()
            } else {
                "`boxes` lists no box: write `empty`".to_owned()
            });
        }
        ShapeSpec::Boxes(boxes) => boxes.iter().copied().map(box_of).collect(),
        &ShapeSpec::Ramp { from, to } => {
            return Shape::rising(LocalFace::Back.face(), from, to).map_err(|why| why.to_string());
        }
    };
    let shape = if selection {
        Shape::selection(boxes)
    } else {
        Shape::collision(boxes)
    };
    shape.map_err(|error| error.to_string())
}

/// The part of `face` (of a block not turned) that `rects` cover together.
pub(super) fn area_support(face: Face, rects: &[[u8; 4]]) -> Result<FaceSupport, String> {
    Ok(area_boxes(face, rects)?.face_support(face))
}

/// The rectangles of `face`'s area as thin boxes on that face (a sixteenth deep), so they turn
/// with the shapes; `None` with the reason when one is empty or leaves the face.
fn area_boxes(face: Face, rects: &[[u8; 4]]) -> Result<Shape, String> {
    if rects.is_empty() {
        return Err("an `area` lists no rectangle: write `none`".to_owned());
    }
    if rects.len() > game_voxel::shape::MAX_BOXES_PER_SHAPE {
        return Err(format!(
            "an `area` has more than {} rectangles",
            game_voxel::shape::MAX_BOXES_PER_SHAPE
        ));
    }
    let (axis, positive) = game_voxel::shape::face_axis(face);
    let (u, v) = game_voxel::shape::plane_axes(axis);
    let mut boxes = Vec::with_capacity(rects.len());
    for &[u0, v0, u1, v1] in rects {
        if u0 >= u1 || v0 >= v1 || u1 > 16 || v1 > 16 {
            return Err(format!(
                "the rectangle ({u0}, {v0}, {u1}, {v1}) is empty or leaves the face (0 to 16)"
            ));
        }
        let mut one = Box16 {
            min: [0; 3],
            max: [16; 3],
        };
        (one.min[u], one.max[u], one.min[v], one.max[v]) = (u0, u1, v0, v1);
        (one.min[axis], one.max[axis]) = if positive { (15, 16) } else { (0, 1) };
        boxes.push(one);
    }
    Shape::selection(boxes).map_err(|error| error.to_string())
}

/// Why a `shape` or `support` component is invalid on its own (`None` for any other
/// component): boxes for their role, the selection never empty, areas inside their face.
pub(super) fn problem(component: &Component) -> Option<String> {
    match component {
        Component::Shape {
            collision,
            selection,
        } => {
            if collision.is_none() && selection.is_none() {
                return Some("`shape` sets neither `collision` nor `selection`".to_owned());
            }
            let collision = collision.as_ref().map(|spec| shape_of(spec, false));
            let selection = selection.as_ref().map(|spec| shape_of(spec, true));
            [("collision", collision), ("selection", selection)]
                .into_iter()
                .find_map(|(role, result)| {
                    result
                        .and_then(Result::err)
                        .map(|why| format!("{role}: {why}"))
                })
        }
        Component::Support { faces } => {
            if faces.is_empty() {
                return Some("`support` names no face".to_owned());
            }
            faces.iter().find_map(|(face, spec)| match spec {
                SupportSpec::Area(rects) => area_boxes(face.face(), rects)
                    .err()
                    .map(|why| format!("{}: {why}", face.name())),
                SupportSpec::None | SupportSpec::Full => None,
            })
        }
        Component::Orientable { .. }
        | Component::Half
        | Component::Mount
        | Component::HalfCell
        | Component::Replaceable
        | Component::Connects { .. }
        | Component::Corners
        | Component::Swing { .. }
        | Component::Interact { .. }
        | Component::Joins { .. }
        | Component::Light { .. }
        | Component::Surface { .. }
        | Component::Climbable { .. }
        | Component::Drag { .. }
        | Component::Carries { .. }
        | Component::Lift { .. }
        | Component::Field { .. }
        | Component::SkyCap { .. }
        | Component::Dampens { .. }
        | Component::Branching { .. }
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
        | Component::LeadsTo { .. }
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
        | Component::Worked { .. } => None,
        Component::Connected {
            post,
            arm,
            straight_post,
            collides,
            ..
        } => connected_variants(post, arm, *straight_post, *collides).err(),
        Component::Tapered { base, middle, tip } => tapered_parts(base, middle, tip).err(),
        // The needed area, checked as a `support` face's.
        Component::RequiresSupport { side, area, .. } => match area {
            Some(SupportSpec::None) => Some(
                "`requires_support` with `area: none` needs nothing: drop the component".to_owned(),
            ),
            Some(SupportSpec::Area(rects)) => area_boxes(side.local_face().face(), rects)
                .err()
                .map(|why| format!("area: {why}")),
            Some(SupportSpec::Full) | None => None,
        },
    }
}

/// `shape` and itself flipped top to bottom: the `double` state's (two halves make the full
/// cube).
fn doubled(shape: &Shape) -> Result<Shape, String> {
    let flipped = shape.turned(CellTurn::FLIP_Y).ok_or_else(|| {
        "a collision box rising past the cell cannot make a `double` state (it would be flipped)"
            .to_owned()
    })?;
    shape.union(&flipped).map_err(|error| error.to_string())
}

/// A look turned in its cell would leave holes where the block hides its neighbours' faces, and
/// a whole cube is no box to turn: the mistake, at the component that turns `block`.
fn cannot_turn_finely(block: &BlockEntry, placed: &Placed) -> Vec<ContentError> {
    vec![ContentError::Component {
        file: block.file.clone(),
        line: placed.line,
        col: placed.col,
        at: "orientable".to_owned(),
        message: "a block that turns by less than a quarter turn needs a `shape` whose selection \
                  does not fill its cell nor, on an `opaque` block, any side of it"
            .to_owned(),
    }]
}

/// Whether some list of `block` holds `shape`, `support` or `requires_support`: its type then
/// declares shapes.
fn declares_shapes(block: &BlockEntry) -> bool {
    block
        .components
        .iter()
        .chain(block.permutations.iter().flat_map(|p| &p.components))
        .any(|placed| {
            matches!(
                placed.component,
                Component::Shape { .. }
                    | Component::Support { .. }
                    | Component::RequiresSupport { .. }
                    | Component::Corners
                    | Component::Connected { .. }
                    | Component::Tapered { .. }
            )
        })
}

/// The shapes of every state of `def` (`block`'s type), in state index order, or none when the
/// block declares none (or holds an invalid component: [`problem`]'s, reported by the
/// component check); every state that cannot turn its shapes is an error.
pub(super) fn compile(
    block: &BlockEntry,
    def: &BlockTypeDef,
) -> Result<Compiled, Vec<ContentError>> {
    // An invalid component is `check`'s error, reported once at its line: nothing to compile.
    let invalid = block
        .components
        .iter()
        .chain(block.permutations.iter().flat_map(|p| &p.components))
        .any(|placed| problem(&placed.component).is_some());
    if invalid {
        return Ok(Compiled::default());
    }
    // Branching: each state is its core; its arms are derived when read.
    if block
        .components
        .iter()
        .any(|placed| matches!(placed.component, Component::Branching { .. }))
    {
        return Ok(components::type_branching(block, def).map_or_else(
            Compiled::default,
            |branching| Compiled {
                shapes: branching
                    .radii
                    .iter()
                    .map(|&radius| branch_core(radius, branching.solid_from, block.opaque))
                    .collect(),
                ..Compiled::default()
            },
        ));
    }
    let turning = turning_finely(block);
    if !declares_shapes(block) {
        return turning.map_or_else(
            || Ok(Compiled::default()),
            |placed| Err(cannot_turn_finely(block, placed)),
        );
    }
    let forms_corners = block
        .components
        .iter()
        .any(|placed| matches!(placed.component, Component::Corners));
    // A connected block (ADR 0034 amendment of 2026-12-19): its variants, and its post as
    // every state's own shapes.
    let connected = block
        .components
        .iter()
        .find_map(|placed| match &placed.component {
            Component::Connected {
                post,
                arm,
                straight_post,
                collides,
                ..
            } => Some((placed, post, arm, [*straight_post, *collides])),
            _ => None,
        });
    let variants = match connected {
        Some((placed, post, arm, [straight_post, collides])) => Some(
            connected_variants(post, arm, straight_post, collides).map_err(|message| {
                vec![ContentError::Component {
                    file: block.file.clone(),
                    line: placed.line,
                    col: placed.col,
                    at: "connected".to_owned(),
                    message,
                }]
            })?,
        ),
        None => None,
    };
    // A tapered stack: its three parts, turned per state.
    let tapered = block
        .components
        .iter()
        .find_map(|placed| match &placed.component {
            Component::Tapered { base, middle, tip } => Some((base, middle, tip)),
            _ => None,
        });
    let mut shapes = Vec::new();
    let mut corners = Vec::new();
    let mut connections = Vec::new();
    let mut errors = Vec::new();
    for (index, key) in def.state_keys().into_iter().enumerate() {
        let values = components::state_values(def, index);
        let components = components::of_state(block, def, index);
        let compiled = state_shapes(block, &components, &values).and_then(|mut state| {
            if forms_corners {
                corners.push(corner_variants(block, &components, &values, &mut state)?);
            }
            if let Some(variants) = &variants {
                let post = &variants[0];
                state.collision = post.collision.clone();
                state.selection = post.selection.clone();
                state.support = common_support(variants);
                state.occludes = 0;
                connections.push(variants.clone());
            }
            if let Some((base, middle, tip)) = tapered {
                let variants = tapered_variants(base, middle, tip, &values)?;
                // Alone (no neighbour read), a segment is a tip.
                state.collision = variants[0].collision.clone();
                state.selection = variants[0].selection.clone();
                state.support = common_support(&variants);
                state.occludes = 0;
                connections.push(variants);
            }
            Ok(state)
        });
        match compiled {
            Ok(state) => shapes.push(state),
            Err(message) => {
                // At the `shape` this state takes (the root's or a permutation's), found by
                // identity: `of_state` hands out references into `block`.
                let placed = components
                    .iter()
                    .find(|component| matches!(component, Component::Shape { .. }))
                    .and_then(|shape| {
                        block
                            .components
                            .iter()
                            .chain(block.permutations.iter().flat_map(|p| &p.components))
                            .find(|placed| std::ptr::eq(&placed.component, *shape))
                    });
                errors.push(ContentError::Component {
                    file: block.file.clone(),
                    line: placed.map_or(0, |placed| placed.line),
                    col: placed.map_or(0, |placed| placed.col),
                    at: format!("state `{key}`"),
                    message,
                });
            }
        }
    }
    if let Some(placed) = turning
        && shapes.iter().any(|state| {
            // As wide and as high as its cell, a ramp too.
            state.selection.boxes() == Shape::full().boxes() || state.occludes != 0
        })
    {
        errors.extend(cannot_turn_finely(block, placed));
    }
    if errors.is_empty() {
        Ok(Compiled {
            shapes,
            corners,
            connections,
        })
    } else {
        Err(errors)
    }
}

/// A type's compiled shapes: one set per state, and its corner variants, both
/// empty when it declares none.
#[derive(Default)]
pub(super) struct Compiled {
    pub(super) shapes: Vec<StateShapes>,
    pub(super) corners: Vec<[CornerShapes; 4]>,
    pub(super) connections: Vec<[CornerShapes; game_voxel::shape::CONNECTION_VARIANTS]>,
}

#[cfg(test)]
mod scan_tests;

#[cfg(test)]
mod tests;
