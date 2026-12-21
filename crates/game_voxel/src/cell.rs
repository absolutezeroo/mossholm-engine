//! Cells of two parts (ADR 0036 and its amendment of 2026-12-18, step M2): a cell holds one
//! block, or two halves of different materials on opposite sides of it (one material's half
//! below, another's above), each breakable on its own. The second part lives in a second
//! layer of the chunk, absent where no cell is mixed.
//!
//! One pure rule says which pairs exist ([`BlockRegistry::normalize_cell`]), so a client and the
//! server agree on every cell: a second part only with a first, both halves of a `half_cell`
//! block (the reserved `half_cell` property) lying against opposite sides, of different types
//! (two halves of one block are its `double` state, never a pair), in a fixed order (the half
//! against the low side, −X, −Y or −Z, first). Everything else is no cell.
//!
//! What a mixed cell is to its readers comes from its parts: it collides, hides and supports as
//! the union of their shapes ([`BlockRegistry::cell_collision`],
//! [`BlockRegistry::cell_occluded_faces`], [`BlockRegistry::cell_support_offered`]).

use std::borrow::Cow;

use crate::registry::BlockRegistry;
use crate::shape::{ALL_FACES, FaceSupport, Shape};
use crate::{BlockFlags, BlockId, Face, face_axis};

/// What a cell holds: its first part, and a second one (air when there is none).
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Default)]
pub struct Cell {
    pub first: BlockId,
    pub second: BlockId,
}

impl Cell {
    /// A cell of one block.
    #[must_use]
    pub const fn single(block: BlockId) -> Self {
        Self {
            first: block,
            second: BlockId::AIR,
        }
    }

    /// Whether it holds two parts.
    #[must_use]
    pub fn is_mixed(self) -> bool {
        self.second != BlockId::AIR
    }

    /// Its parts, the second only when there is one.
    pub fn parts(self) -> impl Iterator<Item = BlockId> {
        std::iter::once(self.first).chain(self.is_mixed().then_some(self.second))
    }
}

impl BlockRegistry {
    /// The side of its cell a half lies against (the reserved `half_cell` property, ADR 0035
    /// and ADR 0036's amendment: `bottom` −Y, `top` +Y, `north` −Z, `south` +Z, `west` −X,
    /// `east` +X); none for a `double` state or any other block.
    #[must_use]
    pub fn half_cell_side(&self, id: BlockId) -> Option<Face> {
        let block = self.block_type(id)?;
        let property = self.property_id(block, "half_cell")?;
        Some(match self.value_name(id, property)? {
            "bottom" => Face::NegY,
            "top" => Face::PosY,
            "north" => Face::NegZ,
            "south" => Face::PosZ,
            "west" => Face::NegX,
            "east" => Face::PosX,
            _ => return None,
        })
    }

    /// `id`'s block as the half lying against `side` (`half_cell_side`'s names), if it is a
    /// `half_cell` block.
    #[must_use]
    pub fn half_cell_with_side(&self, id: BlockId, side: Face) -> Option<BlockId> {
        let block = self.block_type(id)?;
        let property = self.property_id(block, "half_cell")?;
        let name = match side {
            Face::NegY => "bottom",
            Face::PosY => "top",
            Face::NegZ => "north",
            Face::PosZ => "south",
            Face::NegX => "west",
            Face::PosX => "east",
        };
        let value = self
            .properties(block)
            .iter()
            .find(|definition| definition.name == "half_cell")?
            .values
            .iter()
            .position(|value| value == name)?;
        self.with_property(id, property, u16::try_from(value).ok()?)
    }

    /// `id`'s block with its `half_cell` property set to `double`.
    #[must_use]
    pub fn half_cell_double(&self, id: BlockId) -> Option<BlockId> {
        let block = self.block_type(id)?;
        let property = self.property_id(block, "half_cell")?;
        let double = self
            .properties(block)
            .iter()
            .find(|definition| definition.name == "half_cell")?
            .values
            .iter()
            .position(|value| value == "double")?;
        self.with_property(id, property, u16::try_from(double).ok()?)
    }

    /// The cell `first` and `second` make, in its one form, or `None` when they make none
    /// (module doc): a second part alone moves first; two halves of one block on opposite sides
    /// are its double state; two of different blocks are ordered low side first.
    #[must_use]
    pub fn normalize_cell(&self, first: BlockId, second: BlockId) -> Option<Cell> {
        if second == BlockId::AIR {
            return Some(Cell::single(first));
        }
        if first == BlockId::AIR {
            return Some(Cell::single(second));
        }
        let (one, other) = (self.half_cell_side(first)?, self.half_cell_side(second)?);
        if one != other.opposite() {
            return None;
        }
        if self.block_type(first)? == self.block_type(second)? {
            return self.half_cell_double(first).map(Cell::single);
        }
        // The half against the low side first: one order per pair.
        let (_, positive) = face_axis(one);
        Some(if positive {
            Cell {
                first: second,
                second: first,
            }
        } else {
            Cell { first, second }
        })
    }

    /// Whether `cell` is in its one form (`normalize_cell` gives it back unchanged): what a
    /// receiver checks a cell from the network against (step M4).
    #[must_use]
    pub fn is_normal_cell(&self, cell: Cell) -> bool {
        self.normalize_cell(cell.first, cell.second) == Some(cell)
    }

    /// What `cell` collides with: its block's collision, or its two parts' together.
    #[must_use]
    pub fn cell_collision(&self, cell: Cell) -> Cow<'_, Shape> {
        if !cell.is_mixed() {
            return Cow::Borrowed(self.collision(cell.first));
        }
        Cow::Owned(
            self.collision(cell.first)
                .union(self.collision(cell.second))
                // Two halves of at most eight boxes each: past the cap, the cell is a cube.
                .unwrap_or_else(|_| Shape::full()),
        )
    }

    /// What the aiming ray hits in `cell`: its block's selection, or its parts' together.
    #[must_use]
    pub fn cell_selection(&self, cell: Cell) -> Cow<'_, Shape> {
        if !cell.is_mixed() {
            return Cow::Borrowed(self.selection(cell.first));
        }
        Cow::Owned(
            self.selection(cell.first)
                .union(self.selection(cell.second))
                .unwrap_or_else(|_| Shape::full()),
        )
    }

    /// The faces of `cell` that fully hide the neighbour face they touch: its block's, or for
    /// a mixed cell each face its opaque parts' selections cover together.
    #[must_use]
    pub fn cell_occluded_faces(&self, cell: Cell) -> u8 {
        if !cell.is_mixed() {
            return self.occluded_faces(cell.first);
        }
        let mut opaque = Shape::EMPTY;
        for part in cell.parts() {
            if self.is(part, BlockFlags::OPAQUE)
                && let Ok(more) = opaque.union(self.selection(part))
            {
                opaque = more;
            }
        }
        Face::ALL
            .into_iter()
            .filter(|&face| opaque.face_support(face) == FaceSupport::Full)
            .fold(0, |bits, face| bits | 1 << face as u8)
            & ALL_FACES
    }

    /// What `face` of `cell` offers a neighbour to stand on: its block's, or for a mixed cell
    /// what its parts' collisions cover together on that face.
    #[must_use]
    pub fn cell_support_offered(&self, cell: Cell, face: Face) -> FaceSupport {
        if !cell.is_mixed() {
            return self.support_offered(cell.first, face);
        }
        self.cell_collision(cell).face_support(face)
    }

    /// [`BlockRegistry::stands_on`] against a whole cell (step M6a, review of M4): the support
    /// `cell` offers on the face touching `id` (its parts' together) covers the needed area,
    /// and every part offering a support on that face is a block `id` may stand on. A single
    /// cell is exactly `stands_on` its block.
    #[must_use]
    pub fn stands_on_cell(&self, id: BlockId, cell: Cell) -> bool {
        if !cell.is_mixed() {
            return self.stands_on(id, cell.first);
        }
        self.required_support(id).is_none_or(|need| {
            let face = need.face.opposite();
            self.cell_support_offered(cell, face).covers(need.area)
                && cell
                    .parts()
                    .filter(|&part| self.support_offered(part, face) != FaceSupport::None)
                    .all(|part| self.may_stand_on(id, part))
        })
    }
}

#[cfg(test)]
mod tests;
