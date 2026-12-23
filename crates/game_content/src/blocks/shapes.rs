//! Block shapes from components (step B3-1b, ADR 0034): the `shape` and `support` components,
//! checked where they are written, then compiled per state into
//! [`game_voxel::StateShapes`], turned from the block's local frame by the state's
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
//! - **The local frame**: a block is authored as its default orientation: front −Z (north),
//!   right +X (east, the block's own right as it looks out of its front), up +Y. Boxes are
//!   `(min x, min y, min z, max x, max y, max z)` in sixteenths of a block; a support area's
//!   rectangles `(min u, min v, max u, max v)` on the face's plane (±X faces: u = z, v = y;
//!   ±Y: u = x, v = z; ±Z: u = x, v = y; see [`game_voxel::Footprint`]). Faces: `down`, `up`,
//!   `front` (−Z), `back` (+Z), `left` (−X), `right` (+X).
//! - **Each state turns** by its reserved properties ([`turn_of`]): `half=top` flips it top to
//!   bottom, then `facing` turns it about the vertical (`north` unturned, `west`, `south`,
//!   `east`) or tips its front up or down, and `axis` lays its up along x or z; a vertical
//!   half (`half_cell` of `north`...`west`, step M1) turns its lower half against that side. A
//!   collision box rising past the cell (a post 1.5 blocks tall) may only keep the vertical: a
//!   state that would tip it is an error.
//! - **Defaults keep today's meaning**: collision the full cube when the file's `solid` is true
//!   (its default), none otherwise; selection the collision clipped to the cell, or the full
//!   cell when there is none (a block is always selectable: `empty` is for collision only); each face's support
//!   what the collision covers on it ([`game_voxel::Shape::face_support`]), unless `support`
//!   names the face; occlusion the faces an `opaque` block's selection covers whole (partial
//!   occlusion waits for a measured need, ADR 0034). `SOLID` is then derived per state: a
//!   collision that is not empty.
//! - A permutation's `shape` or `support` replaces the root's **whole** (ADR 0033's rule): a
//!   field it leaves out takes the default above, not the root's value.
//! - A type declares shapes for all its states or none: only when some list (the root or a
//!   permutation's) holds `shape`, `support` or `requires_support`, so every other block keeps its flags' shapes
//!   and its bytes in the snapshot. Pack-wide named profiles wait for D05's offline generator
//!   experiment (the audit's verdict); `full` and `empty` are the engine's.

use std::collections::BTreeMap;

use game_voxel::{
    BlockTypeDef, Box16, CellTurn, CornerShapes, Face, FaceSupport, Footprint, GRID, Need, Shape,
    StateShapes,
};
use serde::Deserialize;

use super::BlockEntry;
use super::components::{self, Component, Placed};
use crate::ContentError;

/// A shape as a file writes it.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShapeSpec {
    /// The whole cell.
    Full,
    /// No box (collision only: a block is always selectable).
    Empty,
    /// Boxes `(min x, min y, min z, max x, max y, max z)` in sixteenths, at most
    /// [`game_voxel::MAX_BOXES_PER_SHAPE`].
    Boxes(Vec<[u8; 6]>),
}

/// The support one face offers, as a file writes it.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SupportSpec {
    /// Nothing may stand on this face.
    None,
    /// The whole face.
    Full,
    /// Rectangles `(min u, min v, max u, max v)` of the face, at most [`game_voxel::MAX_BOXES_PER_SHAPE`].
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
    if rects.len() > game_voxel::MAX_BOXES_PER_SHAPE {
        return Err(format!(
            "an `area` has more than {} rectangles",
            game_voxel::MAX_BOXES_PER_SHAPE
        ));
    }
    let (axis, positive) = game_voxel::face_axis(face);
    let (u, v) = game_voxel::plane_axes(axis);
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
        | Component::Script { .. } => None,
        Component::Connected {
            post,
            arm,
            straight_post,
            ..
        } => connected_variants(post, arm, *straight_post).err(),
        Component::Tapered { base, middle, tip } => tapered_parts(base, middle, tip).err(),
        // Step B3-5a: the needed area, checked as a `support` face's.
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

/// The turn of a state from its reserved properties' values: `half=top` flips it, then
/// `facing`, `rotation` or `axis` orients it (the local frame's front is `north`, its up `y`).
pub(crate) fn turn_of(values: &BTreeMap<&str, &str>) -> CellTurn {
    let flip = if is_flipped(values) {
        CellTurn::FLIP_Y
    } else {
        CellTurn::IDENTITY
    };
    flip.then(orientation_of(values))
}

/// Whether a state is flipped top to bottom (`half=top`, `half_cell=top`).
pub(crate) fn is_flipped(values: &BTreeMap<&str, &str>) -> bool {
    values.get("half") == Some(&"top") || values.get("half_cell") == Some(&"top")
}

/// The rotation part of [`turn_of`]: a vertical half's side (step M1, before anything else),
/// else `facing`, `rotation` (its nearest quarter turn: [`fine_turn_of`] has the rest) or `axis`
/// (step B3-5c: an appearance turns its images by it alone, a flip having no image turn).
pub(crate) fn orientation_of(values: &BTreeMap<&str, &str>) -> CellTurn {
    // A vertical half (step M1, ADR 0036 amendment): its lower half turned so its bottom lies
    // against that side of the cell.
    match values.get("half_cell") {
        Some(&"north") => return CellTurn::FRONT_UP,
        Some(&"south") => return CellTurn::FRONT_DOWN,
        Some(&"west") => return CellTurn::UP_TO_X,
        Some(&"east") => return CellTurn::UP_TO_X.then(CellTurn::about_y(2)),
        _ => {}
    }
    if let Some((quarters, _)) = rotation_of(values) {
        return CellTurn::about_y(quarters);
    }
    match (values.get("facing"), values.get("axis")) {
        (Some(&"west"), _) => CellTurn::about_y(1),
        (Some(&"south"), _) => CellTurn::about_y(2),
        (Some(&"east"), _) => CellTurn::about_y(3),
        (Some(&"up"), _) => CellTurn::FRONT_UP,
        (Some(&"down"), _) => CellTurn::FRONT_DOWN,
        (_, Some(&"x")) => CellTurn::UP_TO_X,
        (_, Some(&"z")) => CellTurn::UP_TO_Z,
        _ => CellTurn::IDENTITY,
    }
}

/// The turn a state's `rotation` (sixteenths of a turn from north, clockwise seen from above)
/// makes, counted the other way as [`CellTurn::about_y`] is: its nearest quarter turn, and the
/// sixteenths left ([`game_voxel::FINE_TURNS`]). `None` without one.
fn rotation_of(values: &BTreeMap<&str, &str>) -> Option<(u8, i8)> {
    let clockwise = values.get("rotation")?.parse::<i8>().ok()?;
    if !(0..16).contains(&clockwise) {
        return None;
    }
    // Halfway between two quarter turns, the one before it.
    let quarters = (2 - clockwise).div_euclid(4);
    let left = -clockwise - 4 * quarters;
    Some((quarters.rem_euclid(4).unsigned_abs(), left))
}

/// What a state's look turns by past the quarter turn its shapes make, in sixteenths of a turn
/// (an appearance's `with_turns`): 0 for one that faces a side or no way.
pub(crate) fn fine_turn_of(values: &BTreeMap<&str, &str>) -> i8 {
    rotation_of(values).map_or(0, |(_, left)| left)
}

/// The `orientable` of `block` that turns by less than a quarter turn, if it has one.
fn turning_finely(block: &BlockEntry) -> Option<&Placed> {
    block.components.iter().find(|placed| {
        matches!(&placed.component, Component::Orientable { family } if family.turns_finely())
    })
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
    // Branching (forests stage B2): each state is its core; its arms are derived when read.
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
                ..
            } => Some((post, arm, *straight_post)),
            _ => None,
        });
    let variants = match connected {
        Some((post, arm, straight_post)) => Some(
            connected_variants(post, arm, straight_post).map_err(|message| {
                vec![ContentError::Component {
                    file: block.file.clone(),
                    line: 0,
                    col: 0,
                    at: "connected".to_owned(),
                    message,
                }]
            })?,
        ),
        None => None,
    };
    // A tapered stack (caves step C7): its three parts, turned per state.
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
        && shapes
            .iter()
            .any(|state| state.selection.is_full() || state.occludes != 0)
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

/// A type's compiled shapes: one set per state, and its corner variants (step B3-6a), both
/// empty when it declares none.
#[derive(Default)]
pub(super) struct Compiled {
    pub(super) shapes: Vec<StateShapes>,
    pub(super) corners: Vec<[CornerShapes; 4]>,
    pub(super) connections: Vec<[CornerShapes; game_voxel::CONNECTION_VARIANTS]>,
}

/// A connected block's 16 variants (ADR 0034 amendment of 2026-12-19), in mask order (bit `i`
/// for `game_voxel::CONNECTION_FACES[i]`: north, east, south, west): the post, and the arm
/// (authored toward the front, north) turned toward each side of the mask, **concatenated**
/// (never `Shape::union`, which would cut the rails apart); an arm and the arm across the
/// post merge into one rail through it when their sections match and the post spans the gap,
/// so a block of two rails per arm fits the box cap. Collision and selection alike; nothing may
/// rise past the cell (one block tall, the owner's choice).
pub(super) fn connected_variants(
    post: &[[u8; 6]],
    arm: &[[u8; 6]],
    straight_post: bool,
) -> Result<[CornerShapes; game_voxel::CONNECTION_VARIANTS], String> {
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
    let mut variants: [CornerShapes; game_voxel::CONNECTION_VARIANTS] =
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
            collision: shape(false)?,
            selection: shape(true)?,
        };
    }
    Ok(variants)
}

/// A tapered stack's three parts (caves step C7), each one box at least, inside the cell and
/// valid for both roles; `(base, middle, tip)`, authored standing on the floor.
pub(super) fn tapered_parts(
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
pub(super) fn tapered_variants(
    base: &[[u8; 6]],
    middle: &[[u8; 6]],
    tip: &[[u8; 6]],
    values: &BTreeMap<&str, &str>,
) -> Result<[CornerShapes; game_voxel::CONNECTION_VARIANTS], String> {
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
fn common_support(variants: &[CornerShapes; game_voxel::CONNECTION_VARIANTS]) -> [FaceSupport; 6] {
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

/// Step B3-6a: the corner variants of a state of a block with `corners`, in `Corner::ALL`'s
/// order, made in the local frame from its shapes (an outer corner on a side: the shape and
/// itself turned so its back is on that side, in common; an inner one: both together), then
/// turned as the state is. `state`'s occlusion and offered support are narrowed to what every
/// variant shares (the two outer corners' common part, which each other variant holds), so
/// what a neighbour reads never depends on the corner (no rule reads two cells away).
fn corner_variants(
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

/// A state's collision and selection in the local frame, before its turn: the `shape`
/// written (`collision` and `selection` specs) or the defaults, a `half_cell` block's checks
/// and its `double` state.
fn local_shapes(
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
fn state_shapes(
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
            | Component::Script { .. } => {}
        }
    }
    let (collision, selection) = local_shapes(block, collision, selection, values)?;
    let turn = turn_of(values);
    let collision = collision.turned(turn).ok_or_else(|| {
        "a collision box rising past the cell cannot turn with this state (only the vertical \
         may hold it: not `half=top`, a laid `axis` or a `facing` up or down)"
            .to_owned()
    })?;
    // Selection boxes stay inside the cell, which every turn keeps: never refused.
    let selection = selection
        .turned(turn)
        .ok_or_else(|| "a selection box cannot turn with this state".to_owned())?;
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
    // Step B3-5a: what it needs to stand, its local side and area turned like its shapes.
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

/// A branching state's own shapes (forests stage B2, ADR 0034 amendment of 2026-12-21): its
/// core alone, what a reader that knows no neighbour sees, every arm being derived when read
/// (`BlockRegistry::variant_at`). It collides from `solid_from` on, offers what its collision
/// covers on each face (only radius 8 reaches one) and, when `opaque`, hides the faces its
/// core covers whole (radius 8 only: a thinner branch hides nothing, like a connected block).
fn branch_core(radius: u8, solid_from: u8, opaque: bool) -> StateShapes {
    let collision =
        Shape::collision(game_voxel::branch_boxes(radius, [0; 6], solid_from)).unwrap_or_default();
    let selection =
        Shape::selection(game_voxel::branch_boxes(radius, [0; 6], 1)).unwrap_or_default();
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

#[cfg(test)]
mod scan_tests;
#[cfg(test)]
mod tests;
