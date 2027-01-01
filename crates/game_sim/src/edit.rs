//! Block edit rules (break / place), shared by client prediction and the authoritative server.
//!
//! [`try_edit`] is pure and deterministic: same world, registry, edit, players and tick give
//! the same result. Block properties (breakable, placeable, solid) come from the registry.
//!
//! It does **not** check reach or line of sight: those need the eye position and a raycast,
//! so the client checks them while aiming and the server re-checks them from its own eye
//! position before calling this function.

mod pours;
mod resolve;
mod trace;
mod worked;
mod writes;

use game_content::recipes::{InHand, WorkedTable};
pub use game_protocol::Edit;
use game_voxel::{Aabb, BlockFlags, BlockId, BlockPos, BlockRegistry, Cell};
pub use pours::{Poured, exchanged, resolve_poured};
pub use resolve::{
    Resolution, part_at, placements_in, ray_cell, resolve_interact, resolve_place,
    resolve_place_traced, selection_in, without_part,
};
pub use trace::{MAX_PLACE_STEPS, Obstruction, PlaceBranch, PlaceObserver, PlaceStep, PlaceTrace};
pub use worked::{Actor, worked_by};
pub use writes::{
    all_stand, change_whole, obstructs_player, resolve_break, standing_parts, stands_at,
    writes_obstruct,
};

use crate::{Tick, VoxelWorld};

/// Minimum number of ticks between two accepted edits of one player (200 ms at 30 Hz).
pub const EDIT_COOLDOWN_TICKS: u32 = 6;

/// Per-player edit cooldown. Only accepted edits arm it.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct EditCooldown {
    last_edit: Option<Tick>,
}

impl EditCooldown {
    /// Whether an edit is allowed at `now`. `wrapping_sub` keeps it correct across the tick
    /// wrap-around.
    pub fn is_ready(self, now: Tick) -> bool {
        self.last_edit
            .is_none_or(|last| now.0.wrapping_sub(last.0) >= EDIT_COOLDOWN_TICKS)
    }

    /// The cooldown after an edit accepted at `tick`.
    pub fn armed_at(tick: Tick) -> Self {
        Self {
            last_edit: Some(tick),
        }
    }

    /// The tick of the last accepted edit.
    pub fn last_edit(self) -> Option<Tick> {
        self.last_edit
    }
}

/// An accepted edit: callers remesh `pos.chunks_to_remesh()` of each of its
/// [`cells`](Self::cells). The cell it names before and after
/// (ADR 0036 amendment: a cell may hold the halves of two blocks), then the others.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Applied {
    pub pos: BlockPos,
    pub old: Cell,
    pub new: Cell,
    /// The cell's fluid before and after (ADR 0047), air for none: the same, or displaced by a
    /// new cell that cannot hold it.
    pub old_fluid: BlockId,
    pub new_fluid: BlockId,
    /// The other cells it changed (ADR 0056): a block of several cells is placed, pressed and
    /// broken whole. None for most edits.
    pub others: Vec<CellChange>,
}

/// One cell an edit changed, before and after, with its fluid (air for none).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct CellChange {
    pub pos: BlockPos,
    pub old: Cell,
    pub new: Cell,
    pub old_fluid: BlockId,
    pub new_fluid: BlockId,
}

impl Applied {
    /// Every cell it changed, the one it names first.
    pub fn cells(&self) -> impl Iterator<Item = CellChange> + '_ {
        let named = CellChange {
            pos: self.pos,
            old: self.old,
            new: self.new,
            old_fluid: self.old_fluid,
            new_fluid: self.new_fluid,
        };
        std::iter::once(named).chain(self.others.iter().copied())
    }
}

/// Why an edit was rejected. The world and the cooldown are left unchanged.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
pub enum EditError {
    #[error("edit cooldown not elapsed")]
    Cooldown,
    #[error("block {0:?} is outside the world")]
    OutOfWorld(BlockPos),
    #[error("chunk of block {0:?} is not loaded")]
    NotLoaded(BlockPos),
    #[error("cannot break air")]
    BreakAir,
    #[error("block is unbreakable")]
    Unbreakable,
    #[error("block {0:?} is not in the block registry")]
    UnknownBlock(BlockId),
    #[error("block {0:?} cannot be placed")]
    NotPlaceable(BlockId),
    #[error("no solid block to place against")]
    NoSupport,
    #[error("target cell is occupied")]
    Occupied,
    /// A player's box overlaps the collision boxes of the state the placement writes (with
    /// the corner it forms there), or those a neighbour forming corners would take after the
    /// edit, a placement's or a break's.
    #[error("a player is in the way of the block placed")]
    ObstructedByPlayer,
    /// The aimed surface is not on the aimed block any more (it changed since the click, or
    /// the aim names no face of its selection shape): refused as it is, never redirected
    /// (ADR 0035).
    #[error("the aimed surface is not on the aimed block")]
    TargetChanged,
    /// An interact on a block no transition changes (ADR 0041).
    #[error("nothing happens when interacting with this block")]
    NotInteractive,
    /// An interact whose expected state is not the cell's (ADR 0041): another change came
    /// first, or the request is a duplicate.
    #[error("the block changed since the interaction was asked")]
    Stale,
    /// A fluid that what is in hand neither takes nor holds (ADR 0047).
    #[error("what is in hand takes or pours no such fluid")]
    NotCarried,
}

/// Applies `edit` at tick `now` if every rule passes.
///
/// Rules, from `registry`: only [`BlockFlags::BREAKABLE`] blocks break, each leaving what its
/// type names in its place where that stands ([`BlockRegistry::left_by`]); a placement goes where
/// [`resolve_place`] decides (ADR 0035: the aimed cell when the block replaces or
/// completes it, else its neighbour; the state from [`crate::placement_state`] or the `double`
/// state of a completed cell; the incoming block's support; no player inside the collision
/// boxes of the state written); neither a placement nor a break may turn a neighbour forming
/// corners into a shape around a player (`writes::obstruction`). Ids
/// missing from the registry behave as [`BlockFlags::UNKNOWN_BLOCK`]: solid, never broken.
///
/// A block of several cells (ADR 0056) is placed, pressed and broken whole: every cell is judged
/// before the first is written.
///
/// `players` are the colliders of **all** players, the editor included. Standing exactly on
/// a box's boundary is allowed ([`Aabb::overlaps`] is strict).
pub fn try_edit(
    world: &mut VoxelWorld,
    registry: &BlockRegistry,
    edit: Edit,
    players: &[Aabb],
    cooldown: &mut EditCooldown,
    now: Tick,
) -> Result<Applied, EditError> {
    try_edit_by(world, registry, edit, players, None, cooldown, now)
}

/// [`try_edit`] knowing who edits (`actor`, whose box is also among `players`): an interact opens a
/// `swing` away from it (ADR 0041), and what it holds may work the block; without one a swing opens
/// toward the front, and nothing is worked.
pub fn try_edit_by(
    world: &mut VoxelWorld,
    registry: &BlockRegistry,
    edit: Edit,
    players: &[Aabb],
    actor: Option<Actor<'_>>,
    cooldown: &mut EditCooldown,
    now: Tick,
) -> Result<Applied, EditError> {
    try_edit_traced(
        world,
        registry,
        edit,
        players,
        actor,
        cooldown,
        now,
        &mut (),
    )
}

/// [`try_edit_by`], telling `observer` the steps a placement's resolver takes
/// ([`resolve_place_traced`]). The result never depends on the
/// observer: the client's block inspector traces its own prediction with it.
#[expect(
    clippy::too_many_arguments,
    reason = "try_edit_by's arguments and the observer of a placement's steps"
)]
pub fn try_edit_traced<O: PlaceObserver>(
    world: &mut VoxelWorld,
    registry: &BlockRegistry,
    edit: Edit,
    players: &[Aabb],
    actor: Option<Actor<'_>>,
    cooldown: &mut EditCooldown,
    now: Tick,
    observer: &mut O,
) -> Result<Applied, EditError> {
    if !cooldown.is_ready(now) {
        return Err(EditError::Cooldown);
    }
    let writes = match edit {
        Edit::Break { block } => {
            let old = loaded_block(world, block)?;
            if old == BlockId::AIR {
                return Err(EditError::BreakAir);
            }
            // A mixed cell is broken a part at a time (`BreakPart`): a plain break
            // names no part.
            if world.second(block).is_some() {
                return Err(EditError::TargetChanged);
            }
            if !registry.is(old, BlockFlags::BREAKABLE) {
                return Err(EditError::Unbreakable);
            }
            // A neighbour forming corners may become straight again around a player.
            resolve_break(world, registry, block, old, players)?
        }
        Edit::BreakPart { block, face, hit } => {
            if loaded_block(world, block)? == BlockId::AIR {
                return Err(EditError::BreakAir);
            }
            let cell = world.cell(block).ok_or(EditError::NotLoaded(block))?;
            let (part, left) = if cell.is_mixed() {
                let (part, left) = without_part(registry, cell, face, hit)?;
                (part, Some(left))
            } else {
                // A single block: the whole of it, its hit read on the corner it forms
                // (`selection_in`, as a placement's aim; review of M4).
                let selection = selection_in(world, registry, cell.first, block);
                if !resolve::hit_on_selection(&selection, face, hit) {
                    return Err(EditError::TargetChanged);
                }
                (cell.first, None)
            };
            if !registry.is(part, BlockFlags::BREAKABLE) {
                return Err(EditError::Unbreakable);
            }
            match left {
                Some(left)
                    if writes::neighbours_obstruct(world, registry, block, left, players) =>
                {
                    return Err(EditError::ObstructedByPlayer);
                }
                Some(left) => vec![(block, left)],
                None => resolve_break(world, registry, block, part, players)?,
            }
        }
        Edit::Place {
            against,
            face,
            block,
            aim,
        } => {
            // The cell written: a mixed one too (the wire, the disk and the
            // client carry them).
            resolve_place_traced(
                world, registry, against, face, block, &aim, players, observer,
            )?
            .writes()
        }
        Edit::Interact {
            block,
            face,
            hit,
            expected,
        } => resolve_interact(world, registry, block, face, hit, expected, players, actor)?,
        Edit::Scoop { .. } | Edit::Pour { .. } => {
            let hand = actor.and_then(|actor| actor.hand);
            let poured = resolve_poured(world, registry, edit, players, hand)?;
            let mut applied = write_whole(world, registry, &[(poured.pos, poured.cell)])?;
            world.set_fluid(poured.pos, poured.fluid);
            applied.new_fluid = poured.fluid;
            *cooldown = EditCooldown::armed_at(now);
            return Ok(applied);
        }
    };
    let applied = write_whole(world, registry, &writes)?;
    *cooldown = EditCooldown::armed_at(now);
    Ok(applied)
}

/// Makes `writes`, whole or not at all: the first is the cell the edit names.
fn write_whole(
    world: &mut VoxelWorld,
    registry: &BlockRegistry,
    writes: &[(BlockPos, Cell)],
) -> Result<Applied, EditError> {
    if let Some(&(pos, _)) = writes.iter().find(|(pos, _)| world.block(*pos).is_none()) {
        return Err(EditError::NotLoaded(pos));
    }
    let mut changes = Vec::with_capacity(writes.len());
    for &(pos, new) in writes {
        let (old, [old_fluid, new_fluid]) = world
            .write_cell(registry, pos, new)
            .ok_or(EditError::NotLoaded(pos))?;
        changes.push(CellChange {
            pos,
            old,
            new,
            old_fluid,
            new_fluid,
        });
    }
    // An edit always writes the cell it names.
    let (named, others) = changes.split_first().ok_or(EditError::TargetChanged)?;
    Ok(Applied {
        pos: named.pos,
        old: named.old,
        new: named.new,
        old_fluid: named.old_fluid,
        new_fluid: named.new_fluid,
        others: others.to_vec(),
    })
}

/// The cells `edit` would change in `world` if its rules pass, the one it names first (the broken
/// block, or the placement's destination, [`resolve_place`]), then those of a block of several
/// cells (ADR 0056): what the server caps by chunk, the first what it names in a
/// refusal (ADR 0035: `Edit::Place`'s `against` is the aimed cell, not its neighbour). Pure;
/// the cooldown is not looked at. `hand`: what its player uses, which says where a fluid may be poured.
pub fn edit_cells(
    world: &VoxelWorld,
    registry: &BlockRegistry,
    edit: Edit,
    players: &[Aabb],
    hand: Option<(&WorkedTable, InHand)>,
) -> Result<Vec<BlockPos>, EditError> {
    match edit {
        Edit::Break { block } | Edit::BreakPart { block, .. } | Edit::Interact { block, .. } => {
            let mut cells = vec![block];
            // A mixed cell holds no such block: its first part has no other.
            if let Some(there) = world.block(block) {
                let others = standing_parts(world, registry, there, block);
                cells.extend(others.into_iter().map(|(at, _)| at));
            }
            Ok(cells)
        }
        Edit::Scoop { .. } | Edit::Pour { .. } => {
            let poured = resolve_poured(world, registry, edit, players, hand)?;
            Ok(vec![poured.pos])
        }
        Edit::Place {
            against,
            face,
            block,
            aim,
        } => {
            resolve_place(world, registry, against, face, block, &aim, players).map(|resolution| {
                resolution
                    .writes()
                    .into_iter()
                    .map(|(pos, _)| pos)
                    .collect()
            })
        }
    }
}

/// Whether the block that `edit`, a placement, puts down stands against one of `on`, type names in order: none, any. That is
/// the block aimed at, or the one behind it when the new one takes its place or completes it. A placement that the rules
/// refuse for something else is not judged here: they say why.
#[must_use]
pub fn goes_on(
    world: &VoxelWorld,
    registry: &BlockRegistry,
    edit: Edit,
    players: &[Aabb],
    on: &[String],
) -> bool {
    let Edit::Place { against, face, .. } = edit else {
        return true;
    };
    if on.is_empty() {
        return true;
    }
    let Ok(cells) = edit_cells(world, registry, edit, players, None) else {
        return true;
    };
    let behind = if cells.first() == Some(&against) {
        face.opposite().neighbor(against)
    } else {
        against
    };
    let named = |block: BlockId| {
        // A block without a type goes by its own name.
        let of_type = registry
            .block_type(block)
            .and_then(|of| registry.type_name(of));
        let name = of_type.or_else(|| registry.name(block))?;
        on.binary_search_by(|one| one.as_str().cmp(name)).ok()
    };
    let cell = world.cell(behind);
    cell.is_some_and(|cell| cell.parts().any(|part| named(part).is_some()))
}

/// Block at `pos`, which must be in the world and loaded.
fn loaded_block(world: &VoxelWorld, pos: BlockPos) -> Result<BlockId, EditError> {
    if !pos.is_in_world() {
        return Err(EditError::OutOfWorld(pos));
    }
    world.block(pos).ok_or(EditError::NotLoaded(pos))
}

#[cfg(test)]
mod tests;
