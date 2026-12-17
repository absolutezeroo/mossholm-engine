//! Block shapes (ADR 0034, step B3-1a): boxes on a 1/16 grid of a cell, and the four shapes a
//! state has, one per consumer: what stops a body (**collision**), what the aiming ray hits
//! (**selection**), what each face offers a neighbour to stand on (**support**), and which
//! faces fully hide a neighbour's face (**occlusion**).
//!
//! A box's corners are in sixteenths of a block, `min < max` on each axis, within the cell
//! (`0..=16`) except a collision box's top, which may reach [`MAX_COLLISION_TOP`] (a fence
//! stops a body 1.5 blocks up). One sixteenth is 256 simulation units (1/4096 of a block), so
//! every box converts to exact integers: prediction stays deterministic (INV-05).
//!
//! Shapes are authored in the block's **local frame** (front −Z, right +X, up +Y) and turned
//! by the state's orientation when the content is compiled (`game_content`); here they are
//! plain values. The registry deduplicates them into shared tables
//! (`registry/shapes.rs`), so a shape costs its boxes once whatever the number of states.

/// Sixteenths in a block: the grid of a box's corners.
pub const GRID: u8 = 16;
/// Highest top a collision box may have, in sixteenths (1.5 blocks: a fence).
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
    /// [`MAX_COLLISION_TOP`]).
    #[must_use]
    pub fn fits_collision(self) -> bool {
        self.fits(MAX_COLLISION_TOP)
    }

    fn fits(self, top: u8) -> bool {
        let limits = [GRID, top, GRID];
        (0..3).all(|axis| self.min[axis] < self.max[axis] && self.max[axis] <= limits[axis])
    }
}

/// A shape: up to [`MAX_BOXES_PER_SHAPE`] boxes, kept sorted and without duplicates, so two
/// shapes covering the same boxes are equal (and share one table entry).
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Default)]
pub struct Shape(Vec<Box16>);

/// Why a shape or a footprint cannot be.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
pub enum ShapeError {
    #[error("a shape has more than {MAX_BOXES_PER_SHAPE} boxes")]
    TooManyBoxes,
    #[error("a box is empty or leaves its cell ({0:?})")]
    BadBox(Box16),
}

impl Shape {
    /// No box: nothing stops, nothing is selected.
    pub const EMPTY: Self = Self(Vec::new());

    /// The full cell.
    #[must_use]
    pub fn full() -> Self {
        Self(vec![Box16::FULL])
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
        Ok(Self(boxes))
    }

    pub fn boxes(&self) -> &[Box16] {
        &self.0
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Whether the shape is exactly the full cell (the fast paths).
    #[must_use]
    pub fn is_full(&self) -> bool {
        self.0 == [Box16::FULL]
    }
}

/// The area of a face a support covers or needs: 16 rows of 16 sixteenths, bit `u` of row
/// `v` set for the square `(u, v)` of the face, in the face's own frame (`u` and `v` as the
/// face's texture: right and down, looking at the face from outside).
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
}

/// All six faces in [`StateShapes::occludes`].
pub const ALL_FACES: u8 = 0b11_1111;

impl StateShapes {
    /// These shapes with every face support in its one form ([`FaceSupport::normalized`]):
    /// what the registry keeps.
    #[must_use]
    pub fn normalized(mut self) -> Self {
        for support in &mut self.support {
            *support = support.normalized();
        }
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
        }
    }
}

#[cfg(test)]
mod tests;
