//! The blocks of the loaded chunks that have a field (ADR 0093), kept by chunk with every change of a
//! block: who asks what draws a body looks in the few chunks a field may reach it from, never at the cells
//! around it (a ball of 6 blocks has 900 of them).
//!
//! It is worked out from the chunks and the registry alone, so two worlds that hold the same blocks are the
//! same whatever is kept here. Nothing is kept before a registry is followed, nor where no block has a field.

use std::collections::BTreeMap;

use game_voxel::{
    BlockId, BlockPos, BlockRegistry, ChunkPos, ChunkStorage, LocalPos, SUB_BLOCK_UNITS,
    SubBlockPos, motion::Field,
};

use super::VoxelWorld;

/// The most fields of one chunk that act: those of its lowest cells, in the order of [`BlockPos`].
pub const MOST_FIELDS: usize = 64;

/// See the module's doc.
#[derive(Clone, Default, Debug)]
pub(super) struct FieldCells {
    /// What each block that has one does; `None` until a registry is followed.
    kinds: Option<BTreeMap<BlockId, Field>>,
    /// Never an empty entry.
    chunks: BTreeMap<ChunkPos, BTreeMap<BlockPos, Field>>,
}

impl PartialEq for FieldCells {
    /// Always: it says nothing that the blocks do not.
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Eq for FieldCells {}

impl FieldCells {
    /// `chunk` holds `blocks` from now on.
    pub fn loaded(&mut self, chunk: ChunkPos, blocks: &ChunkStorage) {
        self.unloaded(chunk);
        let Some(kinds) = self.kinds.as_ref().filter(|kinds| !kinds.is_empty()) else {
            return;
        };
        let holds_none = |palette: &[BlockId]| !palette.iter().any(|id| kinds.contains_key(id));
        if blocks.palette().is_some_and(holds_none) {
            return;
        }
        let cells: BTreeMap<_, _> = LocalPos::all()
            .filter_map(|local| Some((chunk.block(local), *kinds.get(&blocks.get(local))?)))
            .collect();
        if !cells.is_empty() {
            self.chunks.insert(chunk, cells);
        }
    }

    pub fn unloaded(&mut self, chunk: ChunkPos) {
        self.chunks.remove(&chunk);
    }

    /// `block` is in `pos` from now on.
    pub fn written(&mut self, pos: BlockPos, block: BlockId) {
        let Some(kinds) = self.kinds.as_ref().filter(|kinds| !kinds.is_empty()) else {
            return;
        };
        let chunk = pos.chunk();
        if let Some(&field) = kinds.get(&block) {
            self.chunks.entry(chunk).or_default().insert(pos, field);
        } else if let Some(cells) = self.chunks.get_mut(&chunk) {
            cells.remove(&pos);
            if cells.is_empty() {
                self.chunks.remove(&chunk);
            }
        }
    }
}

impl VoxelWorld {
    /// From now on the fields are those `registry` gives its blocks: every loaded chunk is looked at once.
    pub fn follow_fields(&mut self, registry: &BlockRegistry) {
        let kinds = registry
            .ids()
            .filter_map(|id| Some((id, registry.motion(id).field?)))
            .collect();
        self.fields = FieldCells {
            kinds: Some(kinds),
            chunks: BTreeMap::new(),
        };
        for (pos, chunk) in self.chunks.sorted() {
            self.fields.loaded(pos, &chunk.blocks);
        }
    }

    /// Whether [`Self::follow_fields`] was called.
    pub const fn follows_fields(&self) -> bool {
        self.fields.kinds.is_some()
    }

    /// Whether any loaded chunk holds a field.
    pub fn has_fields(&self) -> bool {
        !self.fields.chunks.is_empty()
    }

    /// How many fields `chunk` holds: past [`MOST_FIELDS`], the others do nothing.
    pub fn fields_in(&self, chunk: ChunkPos) -> usize {
        self.fields.chunks.get(&chunk).map_or(0, BTreeMap::len)
    }

    /// The fields of `chunk` that act, [`MOST_FIELDS`] at most, and the cell of each.
    pub fn acting_fields(&self, chunk: ChunkPos) -> impl Iterator<Item = (BlockPos, Field)> + '_ {
        let cells = self.fields.chunks.get(&chunk).into_iter().flatten();
        cells.take(MOST_FIELDS).map(|(&cell, &field)| (cell, field))
    }
}

/// From `point` to the middle of `cell`, and the square of that distance, in units, when the field that
/// `cell` has goes as far.
pub fn within_field(
    cell: BlockPos,
    field: &Field,
    point: SubBlockPos,
) -> Option<(SubBlockPos, i64)> {
    let corner = SubBlockPos::from_block(cell);
    let toward = |corner: i32, point: i32| {
        corner
            .saturating_add(SUB_BLOCK_UNITS / 2)
            .saturating_sub(point)
    };
    let to = SubBlockPos::new(
        toward(corner.x, point.x),
        toward(corner.y, point.y),
        toward(corner.z, point.z),
    );
    let reach = i64::from(field.reach) * i64::from(SUB_BLOCK_UNITS);
    // Each axis first: the squares of what is that near add up far below the most an `i64` holds.
    let near = |along: i32| i64::from(along).abs() <= reach;
    if !(near(to.x) && near(to.y) && near(to.z)) {
        return None;
    }
    let square = |along: i32| i64::from(along) * i64::from(along);
    let distance = square(to.x) + square(to.y) + square(to.z);
    (distance <= reach * reach).then_some((to, distance))
}

#[cfg(test)]
mod tests;
