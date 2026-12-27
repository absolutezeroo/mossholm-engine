//! Fluids taken with what is in hand, and poured from it (ADR 0047, amendment of 2026-12-27): the packs' `pours`,
//! read the same by the client that predicts it and by the server that decides it.

use game_content::recipes::{InHand, PouredFluid, WorkedTable};
use game_voxel::{
    Aabb, BlockFlags, BlockId, BlockPos, BlockRegistry, Cell, ItemTypeId, registry::Loss,
};

use super::writes::{neighbours_obstruct, obstructs_player, stands_at};
use super::{Edit, EditError, loaded_block};
use crate::VoxelWorld;

/// What a fluid taken or poured makes of a cell.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Poured {
    pub pos: BlockPos,
    /// What the cell holds then: as before, unless the fluid washed it away.
    pub cell: Cell,
    /// The fluid it holds then, air for none.
    pub fluid: BlockId,
}

/// What `edit`, a [`Edit::Scoop`] or a [`Edit::Pour`], makes of the world with `hand`; pure, and
/// [`EditError::NotCarried`] for any other edit.
///
/// A scoop takes a source, never a flow, and only the one its player saw. What is poured goes into the aimed cell
/// where the fluid may lie there, one that is replaced or that it washes away included, else into the one across
/// the face; in place of a flow, or of another fluid, whose neighbours then react to it by themselves. A source of
/// the same is already there: nothing is poured into it.
pub fn resolve_poured(
    world: &VoxelWorld,
    registry: &BlockRegistry,
    edit: Edit,
    players: &[Aabb],
    hand: Option<(&WorkedTable, InHand)>,
) -> Result<Poured, EditError> {
    let (table, hand) = hand
        .filter(|(_, hand)| hand.count != Some(0))
        .ok_or(EditError::NotCarried)?;
    match edit {
        Edit::Scoop {
            cell: pos,
            expected,
        } => {
            loaded_block(world, pos)?;
            if world.fluid(pos) != Some(expected) {
                return Err(EditError::Stale);
            }
            let filled = table.pours().filled(registry, hand.item, expected);
            filled.ok_or(EditError::NotCarried)?;
            Ok(Poured {
                pos,
                cell: world.cell(pos).ok_or(EditError::NotLoaded(pos))?,
                fluid: BlockId::AIR,
            })
        }
        Edit::Pour {
            against,
            face,
            fluid,
        } => {
            let (poured, _) = (table.pours().poured_by(hand.item)).ok_or(EditError::NotCarried)?;
            if poured.source(registry) != Some(fluid) {
                return Err(EditError::NotCarried);
            }
            // What was aimed at is gone: it would not go where its player sees it go.
            if loaded_block(world, against)? == BlockId::AIR {
                return Err(EditError::TargetChanged);
            }
            for pos in [against, face.neighbor(against)] {
                let Some(cell) = entered(world, registry, pos, (poured, fluid), players)? else {
                    continue;
                };
                let changes = world.cell(pos) != Some(cell);
                if changes && neighbours_obstruct(world, registry, pos, cell, players) {
                    return Err(EditError::ObstructedByPlayer);
                }
                return Ok(Poured { pos, cell, fluid });
            }
            Err(EditError::Occupied)
        }
        Edit::Break { .. }
        | Edit::BreakPart { .. }
        | Edit::Place { .. }
        | Edit::Interact { .. } => Err(EditError::NotCarried),
    }
}

/// What the cell `pos` holds once the source `fluid` is in it; `None` where it may not lie.
fn entered(
    world: &VoxelWorld,
    registry: &BlockRegistry,
    pos: BlockPos,
    (poured, fluid): (&PouredFluid, BlockId),
    players: &[Aabb],
) -> Result<Option<Cell>, EditError> {
    loaded_block(world, pos)?;
    let cell = world.cell(pos).ok_or(EditError::NotLoaded(pos))?;
    if world.fluid(pos) == Some(fluid) {
        return Ok(None);
    }
    if registry.fits_fluid(cell, fluid) {
        return Ok(Some(cell));
    }
    // One of several cells goes whole, or not at all: only the flow that comes next takes it.
    let goes = |part: BlockId| {
        !registry.is_part(part)
            && (registry.is(part, BlockFlags::REPLACEABLE) || poured.washes(registry, part))
    };
    if !cell.parts().all(goes) {
        return Ok(None);
    }
    // As a flow washes it away: what it leaves, where that stands and holds nobody.
    let mut left = BlockId::AIR;
    if !cell.is_mixed() {
        let leaves = registry.left_by(cell.first, Loss::Washed);
        if leaves != BlockId::AIR
            && stands_at(world, registry, leaves, pos)?
            && !obstructs_player(world, registry, pos, Cell::single(leaves), players)
        {
            left = leaves;
        }
    }
    let left = Cell::single(left);
    Ok(registry.fits_fluid(left, fluid).then_some(left))
}

/// What the item in `hand` becomes by `edit`, and what is heard then; `None` for an edit that takes and pours
/// nothing, or that this hand cannot make.
#[must_use]
pub fn exchanged<'a>(
    registry: &BlockRegistry,
    edit: Edit,
    (table, hand): (&'a WorkedTable, InHand),
) -> Option<(ItemTypeId, Option<&'a str>)> {
    match edit {
        Edit::Scoop { expected, .. } => {
            let vessel = table.pours().filled(registry, hand.item, expected)?;
            Some((vessel.full, vessel.taken_sound.as_deref()))
        }
        Edit::Pour { .. } => {
            let (_, vessel) = table.pours().poured_by(hand.item)?;
            Some((vessel.empty, vessel.poured_sound.as_deref()))
        }
        Edit::Break { .. }
        | Edit::BreakPart { .. }
        | Edit::Place { .. }
        | Edit::Interact { .. } => None,
    }
}

#[cfg(test)]
mod tests;
