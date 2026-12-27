//! What one edit writes, whole or not at all: usually one cell, and every part of a block of
//! several ones (ADR 0056), placed, pressed and broken together.
//!
//! The rules read the world **as it will be** once every cell is written ([`cell_after`]), so the
//! order of the cells never matters: a part finds the others beside it, what a part replaces no
//! longer holds anything up. An edit's writes start with the cell it names.

use game_voxel::{
    Aabb, BlockId, BlockPos, BlockRegistry, Cell, Face, registry::Loss, shape::ShapeVariant,
};

use super::trace::Obstruction;
use super::{EditError, loaded_block};
use crate::VoxelWorld;
use crate::physics::collision::shape_meets;

/// The cell `pos` once `writes` are made; `None` where it is not known.
pub(super) fn cell_after(
    world: &VoxelWorld,
    writes: &[(BlockPos, Cell)],
    pos: BlockPos,
) -> Option<Cell> {
    writes
        .iter()
        .find(|&&(at, _)| at == pos)
        .map_or_else(|| world.cell(pos), |&(_, cell)| Some(cell))
}

/// The shape its neighbours give `block` in `pos` once `writes` are made.
fn variant_after(
    world: &VoxelWorld,
    registry: &BlockRegistry,
    block: BlockId,
    pos: BlockPos,
    writes: &[(BlockPos, Cell)],
) -> Option<ShapeVariant> {
    registry.variant_at(block, |face| cell_after(world, writes, face.neighbor(pos)))
}

/// Whether `cell` holds the block `part` and nothing else.
fn holds(registry: &BlockRegistry, cell: Cell, part: BlockId) -> bool {
    !cell.is_mixed() && registry.canonical(cell.first) == part
}

/// The other parts of the block `id` in `pos` that stand where they belong (ADR 0056), each with
/// its cell; none for a block of one cell. One in a chunk that is not loaded is left out: that
/// chunk's load judges it.
#[must_use]
pub fn standing_parts(
    world: &VoxelWorld,
    registry: &BlockRegistry,
    id: BlockId,
    pos: BlockPos,
) -> Vec<(BlockPos, BlockId)> {
    registry
        .other_parts(id, pos)
        .filter(|&(at, part)| {
            world
                .cell(at)
                .is_some_and(|cell| holds(registry, cell, part))
        })
        .collect()
}

/// The cells that take the block of `pos` from the state `old` to `new`: that cell, then each other
/// part of a block of several cells (ADR 0056), changed alike. [`EditError::Stale`] when a part is
/// missing (it is on its way out), [`EditError::NotLoaded`] when one is not known, and
/// [`EditError::NotInteractive`] for a change that would move the parts.
pub fn change_whole(
    world: &VoxelWorld,
    registry: &BlockRegistry,
    pos: BlockPos,
    old: BlockId,
    new: BlockId,
) -> Result<Vec<(BlockPos, Cell)>, EditError> {
    let mut writes = vec![(pos, Cell::single(new))];
    let mut after = registry.other_parts(new, pos);
    for (at, part) in registry.other_parts(old, pos) {
        let Some((_, next)) = after.next().filter(|&(to, _)| to == at) else {
            return Err(EditError::NotInteractive);
        };
        loaded_block(world, at)?;
        let there = world.cell(at).ok_or(EditError::NotLoaded(at))?;
        if !holds(registry, there, part) {
            return Err(EditError::Stale);
        }
        writes.push((at, Cell::single(next)));
    }
    if after.next().is_some() {
        return Err(EditError::NotInteractive);
    }
    Ok(writes)
}

/// Adds to `writes`, which replace what their cells hold, the rest of each block of several cells
/// they take a part of: it goes with that part, and leaves nothing.
pub(super) fn clear_the_rest(
    world: &VoxelWorld,
    registry: &BlockRegistry,
    writes: &mut Vec<(BlockPos, Cell)>,
) {
    let mut rest: Vec<(BlockPos, Cell)> = Vec::new();
    for &(pos, _) in writes.iter() {
        let Some(there) = world.cell(pos) else {
            continue;
        };
        for (at, _) in standing_parts(world, registry, there.first, pos) {
            if !writes.iter().chain(&rest).any(|&(known, _)| known == at) {
                rest.push((at, Cell::single(BlockId::AIR)));
            }
        }
    }
    writes.append(&mut rest);
}

/// Whether the block `state` would stand in `pos` (ADR 0034, its `requires_support`; ADR 0056, the
/// other parts of its block) as the world is: always, when nothing needs to hold it. Nothing past
/// the world's edge holds a block; [`EditError::NotLoaded`] names a cell that would decide, when
/// it is not known.
pub fn stands_at(
    world: &VoxelWorld,
    registry: &BlockRegistry,
    state: BlockId,
    pos: BlockPos,
) -> Result<bool, EditError> {
    stands_after(world, registry, state, pos, &[])
}

/// Whether all that `writes` put in their cells would stand there once every one of them is made, as
/// [`stands_at`] says it of one.
pub fn all_stand(
    world: &VoxelWorld,
    registry: &BlockRegistry,
    writes: &[(BlockPos, Cell)],
) -> Result<bool, EditError> {
    for &(pos, cell) in writes {
        for state in cell.parts() {
            if !stands_after(world, registry, state, pos, writes)? {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

/// [`stands_at`] once `writes` are made.
pub(super) fn stands_after(
    world: &VoxelWorld,
    registry: &BlockRegistry,
    state: BlockId,
    pos: BlockPos,
    writes: &[(BlockPos, Cell)],
) -> Result<bool, EditError> {
    let held = registry.held_faces(state);
    let mut unknown = None;
    for face in Face::ALL {
        if held & (1 << face as u8) == 0 {
            continue;
        }
        let across = face.neighbor(pos);
        if !across.is_in_world() {
            return Ok(false);
        }
        match cell_after(world, writes, across) {
            Some(cell) if registry.held_by(state, face, cell) => {}
            Some(_) => return Ok(false),
            None => unknown = unknown.or(Some(across)),
        }
    }
    unknown.map_or(Ok(true), |across| Err(EditError::NotLoaded(across)))
}

/// What a player's break of the whole block `old` in `pos` writes: in each cell of the block that
/// stands, nothing, or what that part leaves (ADR 0033, amendment of 2026-12-23) unless it would
/// not stand there. Refused where what is written, or a neighbour's shape beside it, would hold a
/// player.
pub(super) fn resolve_break(
    world: &VoxelWorld,
    registry: &BlockRegistry,
    pos: BlockPos,
    old: BlockId,
    players: &[Aabb],
) -> Result<Vec<(BlockPos, Cell)>, EditError> {
    let others = standing_parts(world, registry, old, pos);
    let whole = others.len() == registry.other_parts(old, pos).count();
    let left = |part: BlockId| {
        let left = registry.left_by(part, Loss::Broken);
        // Of a block that is not all there, or not all known, what is left would not be either.
        let stays = whole || !registry.is_part(left);
        Cell::single(if stays { left } else { BlockId::AIR })
    };
    let mut writes = vec![(pos, left(old))];
    writes.extend(others.into_iter().map(|(at, part)| (at, left(part))));
    // What does not stand may have held another up: until all that is left stands. Each turn
    // empties one cell at least.
    while let Some(falls) = first_that_falls(world, registry, &writes)? {
        if let Some((_, cell)) = writes.get_mut(falls) {
            *cell = Cell::single(BlockId::AIR);
        }
    }
    if writes_obstruct(world, registry, &writes, players) {
        return Err(EditError::ObstructedByPlayer);
    }
    Ok(writes)
}

/// The index of the first of `writes` whose block would not stand once they are made.
fn first_that_falls(
    world: &VoxelWorld,
    registry: &BlockRegistry,
    writes: &[(BlockPos, Cell)],
) -> Result<Option<usize>, EditError> {
    for (index, &(at, cell)) in writes.iter().enumerate() {
        if cell.first != BlockId::AIR && !stands_after(world, registry, cell.first, at, writes)? {
            return Ok(Some(index));
        }
    }
    Ok(None)
}

/// Whether the single block `written` in `pos` would hold a player inside a shape, its own or a
/// neighbour's: for a block the simulation writes by itself (a fluid's reaction, ADR 0047), as
/// a placement checks its own.
#[must_use]
pub fn obstructs_player(
    world: &VoxelWorld,
    registry: &BlockRegistry,
    pos: BlockPos,
    written: Cell,
    players: &[Aabb],
) -> bool {
    writes_obstruct(world, registry, &[(pos, written)], players)
}

/// [`obstructs_player`] for every cell of `writes`, made together, both its parts where it holds
/// two.
#[must_use]
pub fn writes_obstruct(
    world: &VoxelWorld,
    registry: &BlockRegistry,
    writes: &[(BlockPos, Cell)],
    players: &[Aabb],
) -> bool {
    let states = writes
        .iter()
        .flat_map(|&(pos, cell)| cell.parts().map(move |part| (pos, part)));
    obstruction(world, registry, states, writes, players) != Obstruction::Free
}

/// What stops `writes` for a player: one of the `states` written (with the shape each takes there:
/// a corner, a connected variant), else a neighbour's shape beside them. One rule for placing,
/// breaking and interacting (ADR 0041).
pub(super) fn obstruction(
    world: &VoxelWorld,
    registry: &BlockRegistry,
    states: impl IntoIterator<Item = (BlockPos, BlockId)>,
    writes: &[(BlockPos, Cell)],
    players: &[Aabb],
) -> Obstruction {
    if players.is_empty() {
        return Obstruction::Free;
    }
    let inside = |(pos, state): (BlockPos, BlockId)| {
        let variant = variant_after(world, registry, state, pos, writes);
        shape_holds(registry, state, variant, pos, players)
    };
    if states.into_iter().any(inside) {
        Obstruction::WrittenState
    } else if neighbours_obstruct_after(world, registry, writes, players) {
        Obstruction::Neighbour
    } else {
        Obstruction::Free
    }
}

/// Whether a player is inside the collision boxes `block` has in `pos` as `variant`.
fn shape_holds(
    registry: &BlockRegistry,
    block: BlockId,
    variant: Option<ShapeVariant>,
    pos: BlockPos,
    players: &[Aabb],
) -> bool {
    let shape = registry.collision_at(block, variant);
    let mut players = players.iter();
    players.any(|&player| shape_meets(&shape, pos, player))
}

/// [`neighbours_obstruct_after`] for one cell.
pub(super) fn neighbours_obstruct(
    world: &VoxelWorld,
    registry: &BlockRegistry,
    pos: BlockPos,
    written: Cell,
    players: &[Aabb],
) -> bool {
    neighbours_obstruct_after(world, registry, &[(pos, written)], players)
}

/// Whether making `writes` would turn a neighbour whose shape its
/// neighbours choose into a shape overlapping a player (review of B3-6a; a
/// connected block's arm since the ADR 0034 amendment of 2026-12-19): an edit changes the
/// corner its neighbours form (a block forming corners behind one broken makes it straight
/// again, one placed in front makes it an inner corner) or the arms a connected block grows,
/// and the boxes they then have are checked against the players as the written block's are, so
/// no edit puts a box around a player; a neighbour above or below only when it reads those
/// cells (a tapered stack, review of C6 to C8). Only such blocks are looked at;
/// their variant is read as it will be once every cell is written, whole (review
/// of C1-C4: a half completing a mixed cell offers a full face it alone does not, and a
/// wall beside it grows an arm).
fn neighbours_obstruct_after(
    world: &VoxelWorld,
    registry: &BlockRegistry,
    writes: &[(BlockPos, Cell)],
    players: &[Aabb],
) -> bool {
    if players.is_empty() {
        return false;
    }
    let reshaped = |face: Face, pos: BlockPos| {
        let cell = face.neighbor(pos);
        // A cell written too is judged as what is written there.
        if writes.iter().any(|&(at, _)| at == cell) {
            return false;
        }
        // Above and below, only a block reading those cells (a tapered stack).
        let reads = |block: BlockId| {
            registry.derives_from_neighbours(block)
                && (!matches!(face, Face::PosY | Face::NegY)
                    || registry
                        .block_type(block)
                        .is_some_and(|t| registry.type_connects_vertically(t)))
        };
        let Some(block) = world.block(cell).filter(|&block| reads(block)) else {
            return false;
        };
        let variant = variant_after(world, registry, block, cell, writes);
        shape_holds(registry, block, variant, cell, players)
    };
    writes
        .iter()
        .any(|&(pos, _)| Face::ALL.into_iter().any(|face| reshaped(face, pos)))
}

#[cfg(test)]
mod tests;
