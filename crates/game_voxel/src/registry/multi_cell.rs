//! Blocks of several cells (ADR 0056, the `multi_cell` component): each cell of one holds a state
//! of its type, told apart by the reserved property [`PART`], and the type knows where the cells
//! of its parts lie. Nothing else ties them: a part needs, across each face another part touches,
//! exactly that part ([`BlockRegistry::held_by`]), as a block needs its support, so whatever takes
//! one takes them all.

use crate::cell::Cell;
use crate::chunk::storage::BlockId;
use crate::spatial::coords::BlockPos;
use crate::spatial::raycast::Face;

use super::BlockRegistry;
use super::state::{BlockType, PropertyDef, PropertyId, TypeEntry};

/// The reserved property that tells the parts apart: `0`, the first, then one value per other
/// cell, in the order the type lists them.
pub const PART: &str = "part";

/// Most cells one block may have.
pub const MAX_PARTS: usize = 16;

/// How far a part may lie from the first one along each axis, in cells: a placement then never
/// reaches past the chunks around its own.
pub const MAX_PART_DISTANCE: u8 = 8;

/// The cells of a type's blocks (ADR 0056), as declared.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct MultiCell {
    /// Where the part each state is lies from the first part of its block, in the world's axes,
    /// in state index order.
    pub cells: Vec<[i8; 3]>,
    /// The parts that may take the cell a placement chose, in the order they are tried.
    pub anchors: Vec<u8>,
    /// Whether the other parts take the place of `REPLACEABLE` blocks, as the one placed does.
    pub replaces: bool,
}

/// A type's parts, checked and ready to be looked up.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) struct Parts {
    pub(super) declared: MultiCell,
    property: PropertyId,
    /// The state indexes between a part and the next.
    stride: usize,
    count: usize,
    /// By state index, the state index of the part that touches each face ([`Face::ALL`]'s order).
    beside: Vec<[Option<u16>; 6]>,
}

impl Parts {
    /// `declared` for a type of `states` states with these `properties` (and their `strides`), its
    /// default the state `default`; `None` when it does not fit them: no [`PART`] numbered from
    /// `0`, of [`MAX_PARTS`] values at most, not one cell a state, one too far, two parts in one
    /// cell, the first away from itself, a part that touches no other, an anchor that is no part
    /// or comes twice, or a default that is not a first part.
    pub(super) fn new(
        declared: MultiCell,
        properties: &[PropertyDef],
        strides: &[u16],
        states: usize,
        default: u16,
    ) -> Option<Self> {
        let slot = properties
            .iter()
            .position(|property| property.name == PART)?;
        let values = &properties.get(slot)?.values;
        let count = values.len();
        let numbered = values
            .iter()
            .enumerate()
            .all(|(number, value)| *value == number.to_string());
        let anchored = !declared.anchors.is_empty()
            && declared.anchors.iter().enumerate().all(|(at, anchor)| {
                usize::from(*anchor) < count
                    && !declared
                        .anchors
                        .iter()
                        .take(at)
                        .any(|before| before == anchor)
            });
        let near = declared
            .cells
            .iter()
            .flatten()
            .all(|along| along.unsigned_abs() <= MAX_PART_DISTANCE);
        if !(2..=MAX_PARTS).contains(&count)
            || !numbered
            || !anchored
            || !near
            || declared.cells.len() != states
        {
            return None;
        }
        let mut parts = Self {
            declared,
            property: PropertyId(u8::try_from(slot).ok()?),
            stride: usize::from(*strides.get(slot)?),
            count,
            beside: vec![[None; 6]; states],
        };
        if parts.part_of(usize::from(default)) != 0 {
            return None;
        }
        for first in 0..states {
            if parts.part_of(first) == 0 {
                parts.link(first)?;
            }
        }
        Some(parts)
    }

    /// Finds what each part of the block whose first part is the state `first` touches; `None`
    /// when one touches no other, or shares its cell with another.
    fn link(&mut self, first: usize) -> Option<()> {
        if *self.declared.cells.get(first)? != [0; 3] {
            return None;
        }
        let states = (0..self.count).map(|part| first + part * self.stride);
        let cells: Vec<(usize, [i32; 3])> = states
            .map(|state| Some((state, self.declared.cells.get(state)?.map(i32::from))))
            .collect::<Option<_>>()?;
        let mut reached = vec![false; self.count];
        let mut next = vec![0];
        *reached.first_mut()? = true;
        while let Some(part) = next.pop() {
            let &(state, [x, y, z]) = cells.get(part)?;
            for face in Face::ALL {
                let [dx, dy, dz] = face.offset();
                let across = [x + dx, y + dy, z + dz];
                // The first part there: one that shares its cell is never reached.
                let Some(other) = cells.iter().position(|&(_, cell)| cell == across) else {
                    continue;
                };
                let beside = self.beside.get_mut(state)?.get_mut(face as usize)?;
                *beside = u16::try_from(cells.get(other)?.0).ok();
                let reached = reached.get_mut(other)?;
                if !*reached {
                    *reached = true;
                    next.push(other);
                }
            }
        }
        reached.into_iter().all(|reached| reached).then_some(())
    }

    /// Which part the state `index` is.
    fn part_of(&self, index: usize) -> usize {
        index / self.stride % self.count
    }

    /// The other parts of the block the state `index` is a part of: each one's state index and
    /// where it lies from that state's cell.
    fn others(&self, index: usize) -> impl Iterator<Item = (usize, [i32; 3])> + '_ {
        let own = self.part_of(index);
        let first = index - own * self.stride;
        let cell = move |state: usize| Some(self.declared.cells.get(state)?.map(i32::from));
        (0..self.count)
            .filter(move |&part| part != own)
            .filter_map(move |part| {
                let state = first + part * self.stride;
                let ([x, y, z], [from_x, from_y, from_z]) = (cell(state)?, cell(index)?);
                Some((state, [x - from_x, y - from_y, z - from_z]))
            })
    }
}

impl BlockRegistry {
    /// The parts of `id`'s type, with its state index there.
    fn parts(&self, id: BlockId) -> Option<(&TypeEntry, &Parts, usize)> {
        let state = self.state_ref(id)?;
        let entry = self.entry(state.block)?;
        Some((entry, entry.parts.as_ref()?, usize::from(state.index)))
    }

    /// The cells of type `block`'s blocks, as declared; `None`: one.
    #[must_use]
    pub fn type_multi_cell(&self, block: BlockType) -> Option<&MultiCell> {
        Some(&self.entry(block)?.parts.as_ref()?.declared)
    }

    /// Whether `id` is a part of a block of several cells.
    #[must_use]
    pub fn is_part(&self, id: BlockId) -> bool {
        self.parts(id).is_some()
    }

    /// The other parts of the block whose part `id` stands at `pos`, each with its cell, in the
    /// parts' order; none for a block of one cell. Whether they are there is the caller's to look.
    pub fn other_parts(
        &self,
        id: BlockId,
        pos: BlockPos,
    ) -> impl Iterator<Item = (BlockPos, BlockId)> + '_ {
        self.parts(id)
            .into_iter()
            .flat_map(move |(entry, parts, index)| {
                parts.others(index).filter_map(move |(state, [x, y, z])| {
                    let at = BlockPos::new(
                        pos.x.wrapping_add(x),
                        pos.y.wrapping_add(y),
                        pos.z.wrapping_add(z),
                    );
                    Some((at, *entry.states.get(state)?))
                })
            })
    }

    /// Which part of its block `id` is, from 0; `None` for a block of one cell.
    #[must_use]
    pub fn part_of(&self, id: BlockId) -> Option<u8> {
        let (_, parts, index) = self.parts(id)?;
        u8::try_from(parts.part_of(index)).ok()
    }

    /// The part `part` of the block `id` is a part of; `None` for a block of one cell or a part it
    /// does not have.
    #[must_use]
    pub fn as_part(&self, id: BlockId, part: u8) -> Option<BlockId> {
        let (_, parts, _) = self.parts(id)?;
        self.with_property(id, parts.property, part.into())
    }

    /// The part `id` needs across `face`: the one of its block that touches it there.
    #[must_use]
    pub fn part_across(&self, id: BlockId, face: Face) -> Option<BlockId> {
        let (entry, parts, index) = self.parts(id)?;
        let across = (*parts.beside.get(index)?.get(face as usize)?)?;
        entry.states.get(usize::from(across)).copied()
    }

    /// The faces across which something holds `id` in its place, a bit each ([`Face::ALL`]'s
    /// order): its support ([`BlockRegistry::required_support`]) and the parts of its block.
    #[must_use]
    pub fn held_faces(&self, id: BlockId) -> u8 {
        let support = self
            .required_support(id)
            .map_or(0, |need| 1 << need.face as u8);
        if !self.is_part(id) {
            return support;
        }
        Face::ALL
            .into_iter()
            .filter(|&face| self.part_across(id, face).is_some())
            .fold(support, |faces, face| faces | 1 << face as u8)
    }

    /// Whether `id` holds in its place with `cell` across `face`: the part of its block that
    /// belongs there, or for its support what it may stand on
    /// ([`BlockRegistry::stands_on_cell`]). True across a face nothing holds it by. One rule for
    /// placing and for breaking.
    #[must_use]
    pub fn held_by(&self, id: BlockId, face: Face, cell: Cell) -> bool {
        if let Some(part) = self.part_across(id, face) {
            return !cell.is_mixed() && self.canonical(cell.first) == part;
        }
        self.required_support(id)
            .is_none_or(|need| need.face != face || self.stands_on_cell(id, cell))
    }
}

#[cfg(test)]
mod tests;
