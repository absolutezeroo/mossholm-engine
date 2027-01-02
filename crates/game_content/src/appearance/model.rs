//! `model` in an appearance file (ADR 0076): a look drawn from thin sheets and boxes turned by any
//! angle, each face with its own part of an image, where a `shape` has only upright boxes. Checked
//! here like the rest of the file, then resolved for each state into the plain numbers of
//! [`game_voxel::appearance::ModelLooks`]. Nothing of it is known to the server: what a block collides with
//! and is aimed at stays its `shape`.

mod check;
mod placed;

use std::collections::BTreeMap;

use game_voxel::{
    Face,
    registry::{Link, LinkSet, Links, ways_along},
    shape::CellTurn,
};
use serde::Deserialize;

use super::FaceName;
use super::moving::PART_RANGE;
use crate::blocks::Condition;

pub(super) use check::{check, check_block};
pub(super) use placed::{Placed, placed};

/// Most elements of a model, a sheet of a [`Model::Cross`] being one.
pub const MAX_MODEL_ELEMENTS: usize = 32;
/// Most sheets of a [`Model::Cross`].
pub const MAX_CROSS_PLANES: u8 = 4;
/// Where the corners of a model may be once its elements are turned, in sixteenths of a block.
pub const MODEL_RANGE: std::ops::RangeInclusive<f64> = -8.0..=24.0;
/// The farthest a model may say it stops being drawn, in chunks.
pub const MAX_MODEL_UNTIL: u16 = 64;
// The validation messages spell them out (`&'static str`).
const _: () = assert!(MAX_MODEL_ELEMENTS == 32 && MAX_CROSS_PLANES == 4 && MAX_MODEL_UNTIL == 64);

/// What a block's look is drawn from beside its `shape` (or in place of it, with `body: false`),
/// see [`AppearanceEntry::model`](super::AppearanceEntry::model). Lengths and places are in
/// sixteenths of a block from the lowest corner of the block's cell, in the block's own frame (its
/// front to the north, ADR 0034), and may have decimals. Its textures have holes where their alpha
/// says so; it is never blended.
///
/// ```ron
/// model: cross(planes: 2),
///
/// model: elements([
///     (
///         from: (0, 0, 8), to: (16, 16, 8),
///         turn: (22.5, 45, 0), about: (8, 0, 8),
///         both_sides: true, shaded: false,
///         faces: { front: (texture: "sheet", uv: (0, 0, 16, 16)) },
///     ),
/// ]),
/// ```
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Model {
    /// `cross()`: upright sheets through the middle of the cell, evenly turned from each other,
    /// the first an eighth of a turn from the cell's sides. Each shows the whole image of the
    /// block's front, from both sides, and is lit as the ground under it.
    Cross {
        /// How many sheets, 1 to 4.
        #[serde(default = "two")]
        planes: u8,
        /// How long each sheet is, 1 to 32 sixteenths of a block.
        #[serde(default = "across")]
        width: f64,
        /// How high each sheet is from the bottom of the cell, 1 to 24 sixteenths of a block.
        #[serde(default = "whole")]
        height: f64,
    },
    Elements(Vec<ModelElement>),
}

/// A box of a [`Model::Elements`], or a sheet when it is flat along one axis.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelElement {
    /// The states that have it (as a permutation's condition); every one, without it.
    #[serde(default)]
    pub when: BTreeMap<String, Condition>,
    /// What is around the block when this is drawn, as any of these says; without it, always. Each names
    /// some of the four sides around the one it `lies` on (`front`, `back`, `left` and `right`, on the
    /// ground), and what is so there. Of a block whose signal `points` (ADR 0075), where it goes: `none`,
    /// `level` (along what it lies on), `up` (then up the block beside it) or `any` (`level` or `up`). Of
    /// one that `carries` (ADR 0051), whether a block there, of any pack, carries into it: `level` or `none`;
    /// one that stops says `carries(speed: 0)`, for its states must all carry.
    #[serde(default)]
    pub linked: Vec<BTreeMap<FaceName, LinkedSide>>,
    /// Its lowest corner, before it is turned.
    pub from: [f64; 3],
    /// Its highest corner, before it is turned; level with `from` on one axis, it is a flat sheet.
    pub to: [f64; 3],
    /// Degrees about the block's own x (to its right), y (up) and z (to its back), each
    /// counter-clockwise seen from where the axis points to: about z first, then x, then y.
    #[serde(default)]
    pub turn: [f64; 3],
    /// What it turns about: the middle of the cell, without it.
    #[serde(default = "middle")]
    pub about: [f64; 3],
    /// The texture of the faces that write none; the block's own of that face in that state,
    /// without it.
    #[serde(default)]
    pub texture: Option<String>,
    /// The faces drawn, named as they are before it is turned. Without it, all those that are more
    /// than a line; of a sheet seen from `both_sides`, one.
    #[serde(default)]
    pub faces: Option<BTreeMap<FaceName, ElementFace>>,
    /// Each face is seen from behind too: what a sheet needs that has one image.
    #[serde(default)]
    pub both_sides: bool,
    /// `false`: lit as the ground under it whichever way it is turned. For thin sheets, which no
    /// light falls on more from one side than from the other.
    #[serde(default = "yes")]
    pub shaded: bool,
}

/// How a block goes to one of its sides, or is gone into by it, as [`ModelElement::linked`] asks.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LinkedSide {
    /// Not at all.
    None,
    /// Along what it lies on, no farther.
    Level,
    /// Along what it lies on, then up the block beside it.
    Up,
    /// `level` or `up`.
    Any,
}

impl LinkedSide {
    fn is(self, link: Link) -> bool {
        match self {
            Self::None => link == Link::None,
            Self::Level => link == Link::Level,
            Self::Up => link == Link::Up,
            Self::Any => link != Link::None,
        }
    }
}

/// A face of a [`ModelElement`]; each value is optional.
#[derive(Clone, PartialEq, Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ElementFace {
    /// The texture of this face; the element's, without it.
    pub texture: Option<String>,
    /// The part of its image it shows: left, top, right and bottom, in sixteenths of the image
    /// from its upper left; a right before its left, or a bottom before its top, mirrors it.
    /// Without it, what lies over the face were the image filling the cell, as on a block.
    pub uv: Option<[f64; 4]>,
    /// Whether it takes the colour of the block's `tint`. Without it, a face with the block's own
    /// texture does as the block's, one with a texture of its own does not.
    pub tinted: Option<bool>,
}

// Compared as the files wrote them; a NaN is refused before anything compares it.
impl Eq for Model {}
impl Eq for ModelElement {}
impl Eq for ElementFace {}

fn two() -> u8 {
    2
}

/// From one corner of the cell nearly to the other.
fn across() -> f64 {
    20.0
}

fn whole() -> f64 {
    16.0
}

fn middle() -> [f64; 3] {
    [8.0; 3]
}

fn yes() -> bool {
    true
}

impl Model {
    /// Its elements, those of a cross written out.
    fn elements(&self) -> Vec<ModelElement> {
        match self {
            Self::Elements(elements) => elements.clone(),
            &Self::Cross {
                planes,
                width,
                height,
            } => {
                let [left, right] = [8.0 - width / 2.0, 8.0 + width / 2.0];
                let apart = 180.0 / f64::from(planes.max(1));
                let image = ElementFace {
                    uv: Some([0.0, 0.0, 16.0, 16.0]),
                    ..ElementFace::default()
                };
                (0..planes)
                    .map(|plane| ModelElement {
                        when: BTreeMap::new(),
                        linked: Vec::new(),
                        from: [left, 0.0, 8.0],
                        to: [right, height, 8.0],
                        turn: [0.0, 45.0 + apart * f64::from(plane), 0.0],
                        about: middle(),
                        texture: None,
                        faces: Some(BTreeMap::from([(FaceName::North, image.clone())])),
                        both_sides: true,
                        shaded: false,
                    })
                    .collect()
            }
        }
    }

    /// Every texture name it writes.
    pub(super) fn written(&self) -> impl Iterator<Item = &String> {
        let elements = match self {
            Self::Elements(elements) => elements.as_slice(),
            Self::Cross { .. } => &[],
        };
        elements.iter().flat_map(|element| {
            let faces = element.faces.iter().flat_map(BTreeMap::values);
            element
                .texture
                .iter()
                .chain(faces.filter_map(|face| face.texture.as_ref()))
        })
    }

    pub(super) fn written_mut(&mut self) -> impl Iterator<Item = &mut String> {
        let elements = match self {
            Self::Elements(elements) => elements.as_mut_slice(),
            Self::Cross { .. } => &mut [],
        };
        elements.iter_mut().flat_map(|element| {
            let faces = element.faces.iter_mut().flat_map(BTreeMap::values_mut);
            element
                .texture
                .iter_mut()
                .chain(faces.filter_map(|face| face.texture.as_mut()))
        })
    }

    /// Whether a face of it shows the block's own textures.
    fn shows_the_blocks(&self) -> bool {
        self.elements().iter().any(|element| {
            let faces = element.shown();
            element.texture.is_none() && faces.iter().any(|(_, face)| face.texture.is_none())
        })
    }

    /// The conditions of its elements, each with its field.
    pub(super) fn conditions(
        &self,
    ) -> impl Iterator<Item = (String, &BTreeMap<String, Condition>)> {
        let elements = match self {
            Self::Elements(elements) => elements.as_slice(),
            Self::Cross { .. } => &[],
        };
        let named = elements.iter().enumerate();
        named.map(|(i, element)| (format!("model[{i}].when"), &element.when))
    }
}

/// A corner of a face, turned, and the point of the image it shows; in sixteenths.
type Corner = ([f64; 3], [f64; 2]);

/// The corners of a face, counter-clockwise from its front, from its image's lower left: whether
/// each is at the right of the image and at its bottom.
const CORNERS: [(bool, bool); 4] = [(false, true), (true, true), (true, false), (false, false)];

/// Where that corner of `face` is, of the box between the corners `[from, to]`.
fn box_corner([from, to]: [[f64; 3]; 2], face: Face, (right, bottom): (bool, bool)) -> [f64; 3] {
    let (to_right, down) = game_voxel::appearance::texture_axes(face);
    let mut at = [0.0; 3];
    for (towards, is_there) in [(face, true), (to_right, right), (down, bottom)] {
        let (axis, positive) = game_voxel::shape::face_axis(towards);
        at[axis] = if positive == is_there { to } else { from }[axis];
    }
    at
}

/// How a block turned by `turn`, which then lies on `surface`, goes to its sides when what is `linked` so is drawn.
fn links_of(linked: &[BTreeMap<FaceName, LinkedSide>], turn: CellTurn, surface: Face) -> LinkSet {
    if linked.is_empty() {
        return LinkSet::EVERY;
    }
    let ways = ways_along(surface);
    let is = |links: Links, side: FaceName, asked: LinkedSide| {
        let side = turn.face(side.face());
        let mut ways = ways.iter().zip(links.0);
        ways.any(|(&way, link)| way == side && asked.is(link))
    };
    LinkSet::of(|links| {
        let mut any = linked.iter();
        any.any(|all| all.iter().all(|(&side, &asked)| is(links, side, asked)))
    })
}

/// The place of the image of `face` that is seen at `at`, the image filling the cell.
fn image_place(face: Face, at: [f64; 3]) -> [f64; 2] {
    let (right, down) = game_voxel::appearance::texture_axes(face);
    [right, down].map(|towards| {
        let (axis, positive) = game_voxel::shape::face_axis(towards);
        if positive { at[axis] } else { 16.0 - at[axis] }
    })
}

impl ModelElement {
    /// The axis it is flat along, if it is.
    fn flat(&self) -> Option<usize> {
        (0..3).find(|&axis| self.from[axis] == self.to[axis])
    }

    /// The faces it draws.
    fn shown(&self) -> Vec<(FaceName, ElementFace)> {
        if let Some(faces) = &self.faces {
            let faces = faces.iter();
            return faces.map(|(&name, face)| (name, face.clone())).collect();
        }
        let most = if self.both_sides && self.flat().is_some() {
            1
        } else {
            FaceName::ALL.len()
        };
        FaceName::ALL
            .into_iter()
            .filter(|&name| self.has_area(name))
            .take(most)
            .map(|name| (name, ElementFace::default()))
            .collect()
    }

    /// Whether that face of it is more than a line.
    fn has_area(&self, name: FaceName) -> bool {
        let (along, _) = game_voxel::shape::face_axis(name.face());
        self.flat().is_none_or(|flat| flat == along)
    }

    /// The corners of `face`, counter-clockwise from its front, starting where its image's lower
    /// left is.
    fn corners(&self, face: Face, uv: Option<[f64; 4]>) -> [Corner; 4] {
        CORNERS.map(|(to_right, to_bottom)| {
            let at = box_corner([self.from, self.to], face, (to_right, to_bottom));
            let uv = match uv {
                Some([left, top, end, bottom]) => [
                    if to_right { end } else { left },
                    if to_bottom { bottom } else { top },
                ],
                None => image_place(face, at),
            };
            (self.turned(at), uv)
        })
    }

    /// Where `at` is once it is turned.
    fn turned(&self, at: [f64; 3]) -> [f64; 3] {
        let from: [f64; 3] = std::array::from_fn(|axis| at[axis] - self.about[axis]);
        let turned = self.direction(from);
        std::array::from_fn(|axis| self.about[axis] + turned[axis])
    }

    /// `direction`, turned with it.
    fn direction(&self, [x, y, z]: [f64; 3]) -> [f64; 3] {
        let [(sin_x, cos_x), (sin_y, cos_y), (sin_z, cos_z)] =
            self.turn.map(|degrees| degrees.to_radians().sin_cos());
        let (x, y) = (x * cos_z - y * sin_z, x * sin_z + y * cos_z);
        let (y, z) = (y * cos_x - z * sin_x, y * sin_x + z * cos_x);
        [x * cos_y + z * sin_y, y, z * cos_y - x * sin_y]
    }

    /// What is wrong with where it is, if anything.
    fn problem(&self) -> Option<&'static str> {
        let written = self.from.iter().chain(&self.to).chain(&self.about);
        // Never true of a NaN.
        if !written.copied().all(|at| PART_RANGE.contains(&at))
            || !self.turn.iter().all(|turn| turn.abs() <= 360.0)
        {
            return Some(
                "places from -48 to 64 sixteenths of a block, turns of at most 360 degrees",
            );
        }
        if (0..3).any(|axis| self.from[axis] > self.to[axis]) {
            return Some("`from` before `to` along each axis");
        }
        if (0..3)
            .filter(|&axis| self.from[axis] == self.to[axis])
            .count()
            > 1
        {
            return Some("a box, or a sheet flat along one axis: the rest is a line");
        }
        let ends = [self.from, self.to];
        let mut corners = (0..8_usize)
            .map(|corner| self.turned(std::array::from_fn(|axis| ends[corner >> axis & 1][axis])));
        // The corners are rounded to a sixteenth of a sixteenth: so is what they may pass by.
        let near = |at: f64| (at * 16.0).round() / 16.0;
        (!corners.all(|corner| corner.iter().all(|&at| MODEL_RANGE.contains(&near(at))))).then_some(
            "never farther than half a block out of its cell, once turned (-8 to 24 sixteenths)",
        )
    }
}
