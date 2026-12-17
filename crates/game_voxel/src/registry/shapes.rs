//! The registry's shape tables (ADR 0034, step B3-1a): every state's [`StateShapes`],
//! deduplicated. Shapes, footprints and whole shape sets are each stored once; an id holds
//! the index of its set. A type that declares shapes gives one set per state (its aliases
//! share their canonical state's, as they share its type); any other id, a placeholder or a
//! block without declared shapes, gets the set its flags mean ([`StateShapes::of_flags`]).
//!
//! The order is deterministic, so a registry rebuilt from the same definitions (a client's,
//! from the snapshot) has the same tables: [`Shape::EMPTY`] and the full cube first (indexes
//! [`EMPTY_SHAPE`] and [`FULL_SHAPE`], the fast paths), then type by type its declared sets
//! in state order followed by its corner variants' shapes (step B3-6a: per state, per corner,
//! collision then selection), then the flags' sets in id order.

use std::collections::BTreeMap;

use crate::shape::{FaceSupport, Footprint, Need, Shape, StateShapes};
use crate::spatial::raycast::Face;

/// Index of the empty shape in every registry.
pub const EMPTY_SHAPE: u16 = 0;
/// Index of the full cube in every registry.
pub const FULL_SHAPE: u16 = 1;

/// A face's offered support in a set: [`SUPPORT_NONE`], [`SUPPORT_FULL`], or 2 plus a
/// footprint's index.
pub const SUPPORT_NONE: u16 = 0;
pub const SUPPORT_FULL: u16 = 1;

/// One deduplicated shape set: indexes into the tables.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct ShapeSet {
    pub collision: u16,
    pub selection: u16,
    /// Per face: [`SUPPORT_NONE`], [`SUPPORT_FULL`] or 2 + a footprint index.
    pub support: [u16; 6],
    pub occludes: u8,
    /// What the state needs to stand (step B3-5a): 0 nothing, else 1 + the `Face` index.
    pub needs: u8,
    /// The needed area as a support reference ([`SUPPORT_FULL`] or 2 + a footprint index);
    /// [`SUPPORT_NONE`] when `needs` is 0.
    pub needs_area: u16,
}

/// The tables, and the index of each value already in them.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ShapeTables {
    shapes: Vec<Shape>,
    footprints: Vec<Footprint>,
    sets: Vec<ShapeSet>,
    shape_index: BTreeMap<Shape, u16>,
    footprint_index: BTreeMap<Footprint, u16>,
    set_index: BTreeMap<ShapeSet, u16>,
}

/// Every table holds at most `u16` indexes.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
#[error("more than 65536 distinct shapes, footprints or shape sets")]
pub struct TooManyShapes;

impl Default for ShapeTables {
    fn default() -> Self {
        let mut tables = Self {
            shapes: Vec::new(),
            footprints: Vec::new(),
            sets: Vec::new(),
            shape_index: BTreeMap::new(),
            footprint_index: BTreeMap::new(),
            set_index: BTreeMap::new(),
        };
        // Two entries in an empty table: the indexes are 0 and 1, never an overflow.
        let _ = tables.intern_shape(&Shape::EMPTY);
        let _ = tables.intern_shape(&Shape::full());
        tables
    }
}

impl ShapeTables {
    pub(super) fn intern_shape(&mut self, shape: &Shape) -> Result<u16, TooManyShapes> {
        intern(&mut self.shapes, &mut self.shape_index, shape)
    }

    fn intern_support(&mut self, support: &FaceSupport) -> Result<u16, TooManyShapes> {
        match support {
            FaceSupport::None => Ok(SUPPORT_NONE),
            FaceSupport::Full => Ok(SUPPORT_FULL),
            FaceSupport::Footprint(footprint) => {
                let index = intern(&mut self.footprints, &mut self.footprint_index, footprint)?;
                index.checked_add(2).ok_or(TooManyShapes)
            }
        }
    }

    /// The index of `shapes`' set, added if new.
    pub(super) fn intern(&mut self, shapes: &StateShapes) -> Result<u16, TooManyShapes> {
        let mut support = [SUPPORT_NONE; 6];
        for (slot, face) in support.iter_mut().zip(&shapes.support) {
            *slot = self.intern_support(face)?;
        }
        let (needs, needs_area) = match shapes.needs {
            Some(need) => (need.face as u8 + 1, self.intern_support(&need.area)?),
            None => (0, SUPPORT_NONE),
        };
        let set = ShapeSet {
            collision: self.intern_shape(&shapes.collision)?,
            selection: self.intern_shape(&shapes.selection)?,
            support,
            occludes: shapes.occludes,
            needs,
            needs_area,
        };
        intern(&mut self.sets, &mut self.set_index, &set)
    }

    pub fn shapes(&self) -> &[Shape] {
        &self.shapes
    }

    pub fn footprints(&self) -> &[Footprint] {
        &self.footprints
    }

    pub fn sets(&self) -> &[ShapeSet] {
        &self.sets
    }

    /// The shape at `index`, the full cube past the end (never: indexes come from here).
    pub fn shape(&self, index: u16) -> &Shape {
        self.shapes
            .get(usize::from(index))
            .or_else(|| self.shapes.get(usize::from(FULL_SHAPE)))
            .unwrap_or(&FULL)
    }

    /// The support a set's face reference names.
    pub fn support(&self, reference: u16) -> FaceSupport {
        match reference {
            SUPPORT_NONE => FaceSupport::None,
            SUPPORT_FULL => FaceSupport::Full,
            other => self
                .footprints
                .get(usize::from(other - 2))
                .map_or(FaceSupport::Full, |footprint| {
                    FaceSupport::Footprint(*footprint)
                }),
        }
    }

    /// The values set `index` stands for.
    pub fn state_shapes(&self, set: ShapeSet) -> StateShapes {
        StateShapes {
            collision: self.shape(set.collision).clone(),
            selection: self.shape(set.selection).clone(),
            support: set.support.map(|reference| self.support(reference)),
            occludes: set.occludes,
            needs: self.need(set),
        }
    }

    /// What set `set` needs to stand.
    pub fn need(&self, set: ShapeSet) -> Option<Need> {
        let face = *Face::ALL.get(usize::from(set.needs.checked_sub(1)?))?;
        Some(Need {
            face,
            area: self.support(set.needs_area),
        })
    }
}

/// The full cube, for a lookup that never misses.
static FULL: std::sync::LazyLock<Shape> = std::sync::LazyLock::new(Shape::full);

fn intern<T: Clone + Ord>(
    table: &mut Vec<T>,
    index: &mut BTreeMap<T, u16>,
    value: &T,
) -> Result<u16, TooManyShapes> {
    if let Some(&found) = index.get(value) {
        return Ok(found);
    }
    let next = u16::try_from(table.len()).map_err(|_| TooManyShapes)?;
    table.push(value.clone());
    index.insert(value.clone(), next);
    Ok(next)
}

#[cfg(test)]
mod tests;
