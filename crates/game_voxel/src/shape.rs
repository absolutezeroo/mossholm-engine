//! Block shapes (ADR 0034): boxes on a 1/16 grid of a cell, and the four shapes a
//! state has, one per consumer: what stops a body (**collision**), what the aiming ray hits
//! (**selection**), what each face offers a neighbour to stand on (**support**), and which
//! faces fully hide a neighbour's face (**occlusion**).
//!
//! A box's corners are in sixteenths of a block, `min < max` on each axis, within the cell
//! (`0..=16`) except a collision box's top, which may reach [`MAX_COLLISION_TOP`] (a post
//! may stop a body 1.5 blocks up). One sixteenth is 256 simulation units (1/4096 of a block), so
//! every box converts to exact integers: prediction stays deterministic (INV-05).
//!
//! Shapes are authored in the block's **local frame** (front −Z, right +X, up +Y) and turned
//! by the state's orientation when the content is compiled (`game_content`); here they are
//! plain values. One shape is no box: a [`Ramp`]. The registry deduplicates them into shared tables
//! (`registry/shapes.rs`), so a shape costs its boxes once whatever the number of states.

mod ramp;

pub use ramp::Ramp;

use crate::spatial::fixed::{Aabb, SubBlockPos};
use crate::spatial::raycast::Face;
use crate::{BlockPos, spatial::SUB_BLOCK_SHIFT};

/// Sixteenths in a block: the grid of a box's corners.
pub const GRID: u8 = 16;
/// Highest top a collision box may have, in sixteenths (1.5 blocks: a tall post).
pub const MAX_COLLISION_TOP: u8 = 24;
/// Most boxes one shape may have (a format cap: the snapshot refuses more).
pub const MAX_BOXES_PER_SHAPE: usize = 8;

/// An axis-aligned box on the grid of a cell, corners in sixteenths (`x, y, z`).
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct Box16 {
    pub min: [u8; 3],
    pub max: [u8; 3],
}

impl Box16 {
    /// The common part of two boxes, if they overlap with some volume.
    #[must_use]
    pub fn intersection(self, other: Self) -> Option<Self> {
        let min = [0, 1, 2].map(|axis| self.min[axis].max(other.min[axis]));
        let max = [0, 1, 2].map(|axis| self.max[axis].min(other.max[axis]));
        min.iter()
            .zip(&max)
            .all(|(low, high)| low < high)
            .then_some(Self { min, max })
    }

    /// The parts of this box outside `other`: itself when they do not overlap, else at most
    /// six disjoint boxes (a union drawn without overlapping faces).
    #[must_use]
    pub fn minus(self, other: Self) -> Vec<Self> {
        if self.intersection(other).is_none() {
            return vec![self];
        }
        let mut parts = Vec::new();
        let mut core = self;
        for axis in 0..3 {
            if core.min[axis] < other.min[axis] {
                let mut part = core;
                part.max[axis] = other.min[axis];
                parts.push(part);
                core.min[axis] = other.min[axis];
            }
            if core.max[axis] > other.max[axis] {
                let mut part = core;
                part.min[axis] = other.max[axis];
                parts.push(part);
                core.max[axis] = other.max[axis];
            }
        }
        parts
    }

    /// The box placed in `block`'s cell, in simulation units (1/4096 of a block; a sixteenth is
    /// 256 of them, so the conversion is exact): what a player's box is tested against. `block` is
    /// inside the world (`is_in_world`): no overflow.
    #[must_use]
    pub fn aabb_in(self, block: BlockPos) -> Aabb {
        const SIXTEENTH: i32 = 1 << (SUB_BLOCK_SHIFT - 4);
        let corner = SubBlockPos::from_block(block);
        let at = |base: i32, sixteenths: u8| base + i32::from(sixteenths) * SIXTEENTH;
        Aabb {
            min: SubBlockPos::new(
                at(corner.x, self.min[0]),
                at(corner.y, self.min[1]),
                at(corner.z, self.min[2]),
            ),
            max: SubBlockPos::new(
                at(corner.x, self.max[0]),
                at(corner.y, self.max[1]),
                at(corner.z, self.max[2]),
            ),
        }
    }

    /// The whole cell.
    pub const FULL: Self = Self {
        min: [0; 3],
        max: [GRID; 3],
    };

    /// Whether the box is a valid **selection** box (inside the cell, non-empty): also the
    /// rule of a footprint's or an occlusion's shape.
    #[must_use]
    pub fn fits_cell(self) -> bool {
        self.fits(GRID)
    }

    /// Whether the box is a valid **collision** box (inside the cell, its top up to
    /// [`MAX_COLLISION_TOP`]; it starts inside the cell, never wholly above it).
    #[must_use]
    pub fn fits_collision(self) -> bool {
        self.fits(MAX_COLLISION_TOP) && self.min[1] < GRID
    }

    fn fits(self, top: u8) -> bool {
        let limits = [GRID, top, GRID];
        (0..3).all(|axis| self.min[axis] < self.max[axis] && self.max[axis] <= limits[axis])
    }
}

/// A shape: up to [`MAX_BOXES_PER_SHAPE`] boxes, kept sorted and without duplicates, so two
/// shapes covering the same boxes are equal (and share one table entry); or a [`Ramp`], cut from
/// its only box.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Default)]
pub struct Shape {
    boxes: Vec<Box16>,
    ramp: Option<Ramp>,
}

/// Why a shape or a footprint cannot be.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
pub enum ShapeError {
    #[error("a shape has more than {MAX_BOXES_PER_SHAPE} boxes")]
    TooManyBoxes,
    #[error("a box is empty or leaves its cell ({0:?})")]
    BadBox(Box16),
    #[error(
        "a ramp rises to a side of its cell, from 0 sixteenths at least to 16 at most (from {from} \
         to {to})"
    )]
    BadRamp { from: u8, to: u8 },
    #[error("a ramp is not put together with another shape")]
    RampAlone,
}

impl Shape {
    const fn of(boxes: Vec<Box16>) -> Self {
        Self { boxes, ramp: None }
    }

    /// No box: nothing stops, nothing is selected.
    pub const EMPTY: Self = Self::of(Vec::new());

    /// The full cell.
    #[must_use]
    pub fn full() -> Self {
        Self::of(vec![Box16::FULL])
    }

    /// A collision shape of `boxes` (sorted, duplicates dropped); its boxes may rise to
    /// [`MAX_COLLISION_TOP`].
    pub fn collision(boxes: Vec<Box16>) -> Result<Self, ShapeError> {
        Self::checked(boxes, Box16::fits_collision)
    }

    /// A selection shape of `boxes` (sorted, duplicates dropped), inside the cell.
    pub fn selection(boxes: Vec<Box16>) -> Result<Self, ShapeError> {
        Self::checked(boxes, Box16::fits_cell)
    }

    fn checked(mut boxes: Vec<Box16>, fits: fn(Box16) -> bool) -> Result<Self, ShapeError> {
        if boxes.len() > MAX_BOXES_PER_SHAPE {
            return Err(ShapeError::TooManyBoxes);
        }
        if let Some(&bad) = boxes.iter().find(|&&one| !fits(one)) {
            return Err(ShapeError::BadBox(bad));
        }
        boxes.sort_unstable();
        boxes.dedup();
        Ok(Self::of(boxes))
    }

    /// Its boxes: of a ramp, the one it is cut from.
    pub fn boxes(&self) -> &[Box16] {
        &self.boxes
    }

    pub fn is_empty(&self) -> bool {
        self.boxes.is_empty()
    }

    /// Whether the shape is exactly the full cell (the fast paths).
    #[must_use]
    pub fn is_full(&self) -> bool {
        self.ramp.is_none() && self.boxes == [Box16::FULL]
    }

    /// Whether the boxes fill the whole cell together, whatever their split (two halves of a
    /// `half_cell` block do): counted on the 16³ grid, a box rising past the cell counting its
    /// part inside.
    #[must_use]
    pub fn covers_cell(&self) -> bool {
        if self.ramp.is_some() {
            return false;
        }
        // One `u16` row of x bits per (y, z).
        let mut rows = [0_u16; 256];
        for one in &self.boxes {
            let (x0, x1) = (one.min[0], one.max[0].min(GRID));
            let mask = (((1_u32 << x1) - (1_u32 << x0)) & 0xFFFF) as u16;
            for y in one.min[1]..one.max[1].min(GRID) {
                for z in one.min[2]..one.max[2].min(GRID) {
                    if let Some(row) = rows.get_mut(usize::from(y) * 16 + usize::from(z)) {
                        *row |= mask;
                    }
                }
            }
        }
        rows.iter().all(|&row| row == u16::MAX)
    }

    /// The boxes of both shapes as one shape of the same role (both collision or both
    /// selection: their boxes are valid for it), the full cube when they fill the cell
    /// together (a block's two halves make one cube, with its fast path); `TooManyBoxes` past
    /// [`MAX_BOXES_PER_SHAPE`], and `RampAlone` with a ramp.
    pub fn union(&self, other: &Self) -> Result<Self, ShapeError> {
        if self.ramp.or(other.ramp).is_some() {
            return Err(ShapeError::RampAlone);
        }
        // Each of `other`'s boxes without what the union already covers (no two
        // boxes of it overlap when `self`'s do not, so no face is drawn twice; two halves
        // never overlapped). A box rising past the cell (collision only, never drawn) is kept
        // whole: a part cut from it could lie wholly above the cell, which no collision box
        // may (review of B3-6a).
        let mut boxes = self.boxes.clone();
        for &one in &other.boxes {
            if one.max[1] > GRID {
                boxes.push(one);
                continue;
            }
            let mut parts = vec![one];
            for &covered in &boxes {
                parts = parts
                    .into_iter()
                    .flat_map(|part| part.minus(covered))
                    .collect();
            }
            boxes.extend(parts);
        }
        boxes.sort_unstable();
        boxes.dedup();
        if boxes.len() > MAX_BOXES_PER_SHAPE {
            return Err(ShapeError::TooManyBoxes);
        }
        let union = Self::of(boxes);
        // A box rising past the cell keeps the union a collision shape, never a cube.
        if union.covers_cell() && union.boxes.iter().all(|one| one.max[1] <= GRID) {
            Ok(Self::full())
        } else {
            Ok(union)
        }
    }
}

impl Shape {
    /// The common part of two shapes of one role (an outer corner is the
    /// straight shape and the same turned a quarter); `TooManyBoxes` past
    /// [`MAX_BOXES_PER_SHAPE`], and `RampAlone` with a ramp.
    pub fn intersection(&self, other: &Self) -> Result<Self, ShapeError> {
        if self.ramp.or(other.ramp).is_some() {
            return Err(ShapeError::RampAlone);
        }
        let mut boxes: Vec<Box16> = self
            .boxes
            .iter()
            .flat_map(|&one| {
                other
                    .boxes
                    .iter()
                    .filter_map(move |&two| one.intersection(two))
            })
            .collect();
        boxes.sort_unstable();
        boxes.dedup();
        if boxes.len() > MAX_BOXES_PER_SHAPE {
            return Err(ShapeError::TooManyBoxes);
        }
        let common = Self::of(boxes);
        if common.covers_cell() && common.boxes.iter().all(|one| one.max[1] <= GRID) {
            Ok(Self::full())
        } else {
            Ok(common)
        }
    }
}

/// A corner a block forms with its neighbours (ADR 0034's connections, derived
/// when read, never stored): seen from its front, the side (`Left` −X, `Right` +X of the local
/// frame) where its back meets a perpendicular one. An outer corner keeps its high part only
/// in the back quarter of that side; an inner corner adds that side's half to its back.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub enum Corner {
    OuterLeft,
    OuterRight,
    InnerLeft,
    InnerRight,
}

impl Corner {
    /// Every corner, in the order a type's variants are stored.
    pub const ALL: [Self; 4] = [
        Self::OuterLeft,
        Self::OuterRight,
        Self::InnerLeft,
        Self::InnerRight,
    ];
}

/// The variant of a state's shape its neighbours choose when it is read, never stored (ADR
/// 0033 decision 4): the corner of a block forming corners, or a connected
/// block's mask (ADR 0034 amendment of 2026-12-19: bit `i` set when the side
/// [`CONNECTION_FACES`]`[i]` connects).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum ShapeVariant {
    Corner(Corner),
    Connected(u8),
    /// A branching block's arms (ADR 0034 amendment of 2026-12-21, option M): per face, in
    /// `Face as usize` order, the half-width of the arm toward it in sixteenths (0: no arm);
    /// with the state's own radius, everything its shape needs, computed on read, never
    /// tabulated ([`branch_boxes`]).
    Branch {
        arms: [u8; 6],
    },
}

/// A branching block's largest radius (half-width in sixteenths): the full cube.
pub const MAX_BRANCH_RADIUS: u8 = 8;

/// The boxes of a branching block (ADR 0034 amendment of 2026-12-21): a centred core of
/// half-width `radius`, and toward each face whose arm is non-zero a box of half-width
/// `arms[face]` from the core's face to the cell's face. When both arms along the core's axis
/// ([`branch_core_axis`]) are as wide as the core, the core runs through the cell along it in
/// place of those two arms (a straight stem or limb is one box, four faces
/// drawn instead of twelve). A part narrower than `min_radius` is left out (thin branches
/// without collision: the collision shape passes the type's `solid_from`, the selection 1).
/// At most seven boxes, each inside the cell; an arm whose half-width exceeds the core's is
/// clipped to it (a connection never widens a branch).
#[must_use]
pub fn branch_boxes(radius: u8, arms: [u8; 6], min_radius: u8) -> Vec<Box16> {
    let r = radius.clamp(1, MAX_BRANCH_RADIUS);
    let arms = arms.map(|a| a.min(r));
    let axis = branch_core_axis(arms);
    let through = arms[2 * axis] == r && arms[2 * axis + 1] == r;
    let mut boxes = Vec::with_capacity(7);
    if r >= min_radius {
        let mut core = Box16 {
            min: [8 - r; 3],
            max: [8 + r; 3],
        };
        if through {
            (core.min[axis], core.max[axis]) = (0, 16);
        }
        boxes.push(core);
    }
    for face in crate::Face::ALL {
        let a = arms[face as usize];
        let (arm_axis, positive) = face_axis(face);
        if a == 0 || a < min_radius || (through && arm_axis == axis) {
            continue;
        }
        let mut min = [8 - a; 3];
        let mut max = [8 + a; 3];
        if positive {
            (min[arm_axis], max[arm_axis]) = (8 + r, 16);
        } else {
            (min[arm_axis], max[arm_axis]) = (0, 8 - r);
        }
        if min[arm_axis] < max[arm_axis] {
            boxes.push(Box16 { min, max });
        }
    }
    boxes
}

/// Which part of a branching block of `radius` the box `one` is: `None`
/// for its core, else the face of the cell its arm reaches (an arm lies wholly beyond the
/// core along one axis). Read from the geometry, since a [`Shape`] keeps its boxes sorted.
#[must_use]
pub fn branch_arm_face(radius: u8, one: &Box16) -> Option<crate::Face> {
    let r = radius.clamp(1, MAX_BRANCH_RADIUS);
    (0..3).find_map(|axis| {
        if one.min[axis] >= 8 + r {
            Some(axis_face(axis, true))
        } else if one.max[axis] <= 8 - r {
            Some(axis_face(axis, false))
        } else {
            None
        }
    })
}

/// The axis (0 x, 1 y, 2 z) a branching block's core lies along, for its look (ADR 0022 amendment
/// of 2026-12-21): the axis of its thickest arm, so a horizontal limb's
/// cells lie along it; upright (y) on a tie or without arms, then x before z.
#[must_use]
pub fn branch_core_axis(arms: [u8; 6]) -> usize {
    let along = |axis: usize| arms[2 * axis].max(arms[2 * axis + 1]);
    let (x, y, z) = (along(0), along(1), along(2));
    if y >= x && y >= z {
        1
    } else if x >= z {
        0
    } else {
        2
    }
}

/// The sides a connected block joins, in the order of its mask's bits: north, east, south,
/// west (world faces: the mask is read after the state's turn, a connected block has none).
pub const CONNECTION_FACES: [crate::Face; 4] = [
    crate::Face::NegZ,
    crate::Face::PosX,
    crate::Face::PosZ,
    crate::Face::NegX,
];

/// The number of a connected block's variants: one per mask of [`CONNECTION_FACES`].
pub const CONNECTION_VARIANTS: usize = 16;

/// The shapes a corner changes: what collides and what is aimed at and drawn.
/// Occlusion and offered support stay the state's, shared by its corners (they never read a
/// neighbour's neighbours).
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Default)]
pub struct CornerShapes {
    pub collision: Shape,
    pub selection: Shape,
}

/// The area of a face a support covers or needs: 16 rows of 16 sixteenths, bit `u` of row
/// `v` set for the square `(u, v)` of the face, in **world axes** of the face's plane: ±X faces `u`
/// = z, `v` = y; ±Y faces `u` = x, `v` = z; ±Z faces `u` = x, `v` = y,
/// each from the cell's low corner. Two faces that touch (a block's top, the block above's
/// bottom) share one frame, so they compare without any mirroring.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct Footprint(pub [u16; 16]);

impl Footprint {
    /// The whole face.
    pub const FULL: Self = Self([u16::MAX; 16]);

    /// Whether every square `needed` asks is covered by this footprint.
    #[must_use]
    pub fn covers(&self, needed: &Self) -> bool {
        self.0
            .iter()
            .zip(&needed.0)
            .all(|(have, need)| have & need == *need)
    }

    pub fn is_empty(&self) -> bool {
        self.0.iter().all(|row| *row == 0)
    }
}

/// What one face of a state offers a neighbour to stand on.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Default)]
pub enum FaceSupport {
    /// Nothing.
    #[default]
    None,
    /// The whole face.
    Full,
    /// Part of the face.
    Footprint(Footprint),
}

impl FaceSupport {
    /// The support a footprint offers, in its one form: the whole face is [`FaceSupport::Full`],
    /// none of it [`FaceSupport::None`] (so two contents that mean the same are equal values,
    /// hash alike, and a fast path on `Full` never misses a full footprint).
    #[must_use]
    pub fn of_footprint(footprint: Footprint) -> Self {
        if footprint == Footprint::FULL {
            Self::Full
        } else if footprint.is_empty() {
            Self::None
        } else {
            Self::Footprint(footprint)
        }
    }

    /// This support in its one form (see [`FaceSupport::of_footprint`]).
    #[must_use]
    pub fn normalized(self) -> Self {
        match self {
            Self::Footprint(footprint) => Self::of_footprint(footprint),
            other => other,
        }
    }
}

/// The four shapes of one state (ADR 0034 decision 2), faces indexed by `Face as usize`
/// (`NegX`, `PosX`, `NegY`, `PosY`, `NegZ`, `PosZ`).
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Default)]
pub struct StateShapes {
    pub collision: Shape,
    pub selection: Shape,
    pub support: [FaceSupport; 6],
    /// Bit `f` set: face `f` fully hides the neighbour's face it touches.
    pub occludes: u8,
    /// What the state needs to stand, if anything: the `requires_support`
    /// component, turned with the state.
    pub needs: Option<Need>,
}

/// What a state needs to stand (ADR 0034 decision 2): the neighbour across its
/// `face` (world axes, after the state's turn) must offer, on the face touching it, a support
/// covering `area` (a footprint in the face plane's world axes, which touching faces share).
/// Checked when the block is placed (shared, predicted) and when that neighbour changes (the
/// server breaks it).
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct Need {
    pub face: Face,
    /// Never [`FaceSupport::None`] (that needs nothing: no `Need` at all).
    pub area: FaceSupport,
}

impl FaceSupport {
    /// Whether this offered support covers `needed`: a full face covers anything, a footprint
    /// covers the footprints inside it, nothing covers only nothing.
    #[must_use]
    pub fn covers(self, needed: Self) -> bool {
        match (self, needed) {
            (_, Self::None) | (Self::Full, _) => true,
            (Self::None, _) | (Self::Footprint(_), Self::Full) => false,
            (Self::Footprint(offered), Self::Footprint(area)) => {
                offered.0.iter().zip(area.0).all(|(o, a)| o & a == a)
            }
        }
    }
}

/// All six faces in [`StateShapes::occludes`].
pub const ALL_FACES: u8 = 0b11_1111;

/// The square grid of a face's plane, in world axes (see [`Footprint`]): the axes `(u, v)`
/// of the plane perpendicular to `axis` (0 x, 1 y, 2 z).
#[must_use]
pub const fn plane_axes(axis: usize) -> (usize, usize) {
    match axis {
        0 => (2, 1),
        1 => (0, 2),
        _ => (0, 1),
    }
}

/// A face's axis (0 x, 1 y, 2 z) and whether it is the positive side.
#[must_use]
pub const fn face_axis(face: Face) -> (usize, bool) {
    match face {
        Face::NegX => (0, false),
        Face::PosX => (0, true),
        Face::NegY => (1, false),
        Face::PosY => (1, true),
        Face::NegZ => (2, false),
        Face::PosZ => (2, true),
    }
}

/// The face of `axis` on the positive side or not.
#[must_use]
pub const fn axis_face(axis: usize, positive: bool) -> Face {
    match (axis, positive) {
        (0, false) => Face::NegX,
        (0, true) => Face::PosX,
        (1, false) => Face::NegY,
        (1, true) => Face::PosY,
        (2, false) => Face::NegZ,
        _ => Face::PosZ,
    }
}

impl Shape {
    /// The part of `face`'s square the shape's boxes cover where they touch it: a box touches
    /// the low face of its axis when it starts at 0, the high face when it reaches 16 (a
    /// collision box rising past the cell covers its top). In its one form
    /// ([`FaceSupport::of_footprint`]): the whole face is `Full`, none of it `None`.
    #[must_use]
    pub fn face_support(&self, face: Face) -> FaceSupport {
        if let Some(ramp) = self.ramp {
            return ramp.face_support(face);
        }
        let (axis, positive) = face_axis(face);
        let (u, v) = plane_axes(axis);
        let mut rows = [0_u16; 16];
        for one in &self.boxes {
            let touches = if positive {
                one.min[axis] < GRID && one.max[axis] >= GRID
            } else {
                one.min[axis] == 0
            };
            if !touches {
                continue;
            }
            let (u0, u1) = (one.min[u].min(GRID), one.max[u].min(GRID));
            let (v0, v1) = (one.min[v].min(GRID), one.max[v].min(GRID));
            // `u0 < u1 <= 16`: the bits from `u0` to `u1` (exclusive), as a u32 for 16.
            let mask = (((1_u32 << u1) - 1) & !((1_u32 << u0) - 1)) as u16;
            for row in rows.iter_mut().take(usize::from(v1)).skip(usize::from(v0)) {
                *row |= mask;
            }
        }
        FaceSupport::of_footprint(Footprint(rows))
    }

    /// The shape turned by `turn` (a box rising past the cell and a ramp may not leave the vertical:
    /// `None` then).
    #[must_use]
    pub fn turned(&self, turn: CellTurn) -> Option<Self> {
        if let Some(ramp) = self.ramp {
            let upright = turn.axes()[1] == (1, false);
            let (from, to) = ramp.heights();
            return Self::rising(turn.face(ramp.toward()), from, to)
                .ok()
                .filter(|_| upright);
        }
        let boxes = self
            .boxes
            .iter()
            .map(|one| turn.apply(*one))
            .collect::<Option<Vec<_>>>()?;
        let mut shape = Self::of(boxes);
        shape.boxes.sort_unstable();
        shape.boxes.dedup();
        Some(shape)
    }
}

/// A turn of a cell's contents about its centre: for each world axis, the local axis it takes
/// its coordinate from and whether that coordinate is mirrored (`16 - c`). Rotations by
/// quarter turns and a vertical flip (`half=top`) are such turns; composing them is
/// [`CellTurn::then`]. The local frame (ADR 0034): front −Z, right +X, up +Y.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct CellTurn {
    /// Per world axis: `(local axis, mirrored)`.
    axes: [(u8, bool); 3],
}

impl CellTurn {
    /// No turn.
    pub const IDENTITY: Self = Self {
        axes: [(0, false), (1, false), (2, false)],
    };

    /// A quarter turn about the vertical, counter-clockwise seen from above: the front (−Z)
    /// faces west (−X); `quarters` of them.
    #[must_use]
    pub fn about_y(quarters: u8) -> Self {
        // One quarter: world (x, z) = (z, 16 - x) of local, i.e. local −Z goes to world −X.
        let one = Self {
            axes: [(2, false), (1, false), (0, true)],
        };
        (0..quarters % 4).fold(Self::IDENTITY, |turn, _| turn.then(one))
    }

    /// Local up (+Y) laid along world +X (an `axis=x` log).
    pub const UP_TO_X: Self = Self {
        axes: [(1, false), (0, true), (2, false)],
    };

    /// Local up (+Y) laid along world +Z (an `axis=z` log).
    pub const UP_TO_Z: Self = Self {
        axes: [(0, false), (2, true), (1, false)],
    };

    /// The front (−Z) turned up (+Y), local up laid along +Z: a six-way `facing` of `up`.
    pub const FRONT_UP: Self = Self::UP_TO_Z;

    /// The front (−Z) turned down (−Y), local up laid along −Z: a six-way `facing` of `down`.
    pub const FRONT_DOWN: Self = Self {
        axes: [(0, false), (2, false), (1, true)],
    };

    /// Mirrored top to bottom (`half=top`).
    pub const FLIP_Y: Self = Self {
        axes: [(0, false), (1, true), (2, false)],
    };

    /// This turn, then `next`.
    #[must_use]
    pub fn then(self, next: Self) -> Self {
        let mut axes = [(0, false); 3];
        for (slot, (from, mirrored)) in axes.iter_mut().zip(next.axes) {
            let (local, inner) = self.axes[usize::from(from)];
            *slot = (local, inner != mirrored);
        }
        Self { axes }
    }

    /// `one` turned, or `None` if a box rising past the cell would leave the vertical.
    #[must_use]
    pub fn apply(self, one: Box16) -> Option<Box16> {
        let mut turned = Box16 {
            min: [0; 3],
            max: [0; 3],
        };
        for (axis, (from, mirrored)) in self.axes.iter().enumerate() {
            let from = usize::from(*from);
            let (lo, hi) = (one.min[from], one.max[from]);
            if (axis != 1 || *mirrored || from != 1) && hi > GRID {
                return None;
            }
            let (lo, hi) = if *mirrored {
                (GRID - hi, GRID - lo)
            } else {
                (lo, hi)
            };
            turned.min[axis] = lo;
            turned.max[axis] = hi;
        }
        Some(turned)
    }

    /// `[min, max]` turned, a box in a cell `cell` units wide that may lie out of it.
    #[must_use]
    pub fn spread(self, [min, max]: [[i16; 3]; 2], cell: i16) -> [[i16; 3]; 2] {
        let mut turned = [[0; 3]; 2];
        for (axis, (from, mirrored)) in self.axes.into_iter().enumerate() {
            let (lo, hi) = (min[usize::from(from)], max[usize::from(from)]);
            let (lo, hi) = if mirrored {
                (cell - hi, cell - lo)
            } else {
                (lo, hi)
            };
            turned[0][axis] = lo;
            turned[1][axis] = hi;
        }
        turned
    }

    /// Per world axis, the local axis it takes its coordinate from, and whether that coordinate
    /// is mirrored about the middle of the cell.
    #[must_use]
    pub const fn axes(self) -> [(u8, bool); 3] {
        self.axes
    }

    /// The world face a local face becomes.
    #[must_use]
    pub fn face(self, local: Face) -> Face {
        let (axis, positive) = face_axis(local);
        let (world, (_, mirrored)) = self
            .axes
            .iter()
            .enumerate()
            .find(|(_, (from, _))| usize::from(*from) == axis)
            .unwrap_or((axis, &(0, false)));
        axis_face(world, positive != *mirrored)
    }
}

impl StateShapes {
    /// These shapes with every face support in its one form ([`FaceSupport::normalized`]):
    /// what the registry keeps.
    #[must_use]
    pub fn normalized(mut self) -> Self {
        for support in &mut self.support {
            *support = support.normalized();
        }
        // An empty area needs nothing.
        self.needs = self
            .needs
            .map(|need| Need {
                area: need.area.normalized(),
                ..need
            })
            .filter(|need| need.area != FaceSupport::None);
        self
    }

    /// The shapes a block without declared shapes has: today's meaning of its flags (ADR 0034
    /// decision 3). A `solid` block collides and supports as a full cube; any block but air
    /// is selected as its full cell; an `opaque` one hides all six neighbour faces.
    #[must_use]
    pub fn of_flags(solid: bool, opaque: bool, air: bool) -> Self {
        Self {
            collision: if solid { Shape::full() } else { Shape::EMPTY },
            selection: if air { Shape::EMPTY } else { Shape::full() },
            support: [if solid {
                FaceSupport::Full
            } else {
                FaceSupport::None
            }; 6],
            occludes: if opaque { ALL_FACES } else { 0 },
            needs: None,
        }
    }
}

#[cfg(test)]
mod tests;
