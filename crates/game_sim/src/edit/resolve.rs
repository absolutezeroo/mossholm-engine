//! Where a placement goes and what it writes (step B3-2b, ADR 0035): [`resolve_place`], the
//! one function the client predicts with and the server decides with.
//!
//! A placement names the **aimed cell** (`against`: the cell whose selection shape the ray
//! hit, never rewritten by the client), the face hit and the aim. The resolver decides, in
//! order:
//!
//! 1. the **destination**: the aimed cell itself when the incoming block replaces it (a
//!    `REPLACEABLE` block) or completes it (the other half of the same half-cell block, clicked
//!    on its open face); else the neighbour across the face, which must be air, a replaceable
//!    block, or a half of the same block that the incoming half completes; placing beside a
//!    block needs that block `SOLID` (something to place against);
//! 2. the **state**: [`crate::placement_state`], or the `double` state of a completed cell;
//! 3. the **support** the incoming block needs, from its own rule (`requires_support`: the
//!    neighbour across its needed face offers a support covering its needed area, step B3-5a),
//!    never "the cell behind along the ray";
//! 4. that no player's box overlaps the **collision boxes of the state written** (a player
//!    standing on a bottom half keeps its top half free from beside; one inside it blocks it),
//!    read with the corner it forms there, nor those a horizontal neighbour forming corners
//!    takes once it is written ([`neighbours_obstruct`], step B3-6b).
//!
//! A refusal never writes elsewhere: a cell changed between the click and the decision is
//! refused as it now is, never redirected to a neighbour. The aim's hit point must lie on the
//! face named of one of the aimed state's selection boxes ([`EditError::TargetChanged`]
//! otherwise): a second click on a half completed meanwhile (its top no longer at half
//! height) is refused, never placed above it.

use game_protocol::PlaceAim;
use std::borrow::Cow;

use game_voxel::{
    Aabb, BlockFlags, BlockId, BlockPos, BlockRegistry, Cell, Face, Loss, SUB_BLOCK_UNITS, Shape,
    face_axis,
};

use crate::collision_in;

use super::trace::{Obstruction, PlaceBranch, PlaceObserver, PlaceStep};
use super::{EditError, loaded_block};
use crate::VoxelWorld;

/// The property a half-cell block's states are told apart by, and its values (the
/// `half_cell` trait's).
const HALF_CELL: &str = "half_cell";
const BOTTOM: &str = "bottom";
const TOP: &str = "top";
const DOUBLE: &str = "double";

/// How far the aim's hit may lie from the face it names, in 1/256 of a block: the client's
/// `f32` hit point near the world's edge (±32,768 blocks, an ulp of 1/256) is a few units off,
/// and faces on the 1/16 grid are 16 units apart, so 4 never mistakes one face for another.
const HIT_TOLERANCE: i32 = 4;

/// What a placement writes, and where.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Resolution {
    /// The cell written.
    pub pos: BlockPos,
    /// The state written there: the block placed (or the `double` state it completes).
    pub state: BlockId,
    /// What the cell holds afterwards: `state` alone, or with the half of another block
    /// already there in the other half (step M3, ADR 0036 amendment: a mixed cell).
    pub cell: Cell,
}

/// The cell and state a placement of `block` (a default state, as a placement names it)
/// aimed at `against` through `face` writes, if every rule passes (module doc). Pure: reads
/// `world` and `registry` only. `players` are the colliders of all players, the editor's
/// included.
pub fn resolve_place(
    world: &VoxelWorld,
    registry: &BlockRegistry,
    against: BlockPos,
    face: Face,
    block: BlockId,
    aim: &PlaceAim,
    players: &[Aabb],
) -> Result<Resolution, EditError> {
    resolve_place_traced(world, registry, against, face, block, aim, players, &mut ())
}

/// [`resolve_place`], telling `observer` each step it takes (owner's audit V3, D12 O02-a:
/// the block inspector's explanation of a placement). The result never depends on the
/// observer; with `()` this is [`resolve_place`] itself.
#[expect(
    clippy::too_many_arguments,
    reason = "resolve_place's arguments and the observer of its steps"
)]
pub fn resolve_place_traced<O: PlaceObserver>(
    world: &VoxelWorld,
    registry: &BlockRegistry,
    against: BlockPos,
    face: Face,
    block: BlockId,
    aim: &PlaceAim,
    players: &[Aabb],
    observer: &mut O,
) -> Result<Resolution, EditError> {
    if registry.name(block).is_none() {
        return Err(EditError::UnknownBlock(block));
    }
    // A fluid lives in the fluid layer (ADR 0047), never in a block's place, whatever its flags.
    if !registry.is(block, BlockFlags::PLACEABLE) || registry.is(block, BlockFlags::LIQUID) {
        return Err(EditError::NotPlaceable(block));
    }
    // In the world and loaded first (`loaded_block`), then its whole cell.
    let aimed = loaded_block(world, against)?;
    let aimed_cell = world.cell(against).ok_or(EditError::NotLoaded(against))?;
    observer.step(PlaceStep::Aimed {
        pos: against,
        cell: aimed_cell,
    });
    let on_selection = hit_on_selection(
        &aimed_selection(world, registry, aimed_cell, against),
        face,
        aim.hit,
    );
    observer.step(PlaceStep::Hit { on_selection });
    if !on_selection {
        return Err(EditError::TargetChanged);
    }
    let incoming = crate::placement_state(registry, block, face, aim);
    observer.step(PlaceStep::Incoming { state: incoming });
    // Only a single cell is completed or paired: a mixed one is full.
    let single = !aimed_cell.is_mixed();
    // The cell there before is the one already read (`aimed_cell`, `there_cell`): the trace
    // costs the untraced resolver no lookup.
    let (branch, pos, before, state, cell) = if registry.is(aimed, BlockFlags::REPLACEABLE) {
        (
            PlaceBranch::ReplaceAimed,
            against,
            aimed_cell,
            incoming,
            Cell::single(incoming),
        )
    } else if let Some(double) = completed_by_click(registry, aimed, block, face).filter(|_| single)
    {
        (
            PlaceBranch::CompleteAimed,
            against,
            aimed_cell,
            double,
            Cell::single(double),
        )
    } else if let Some((half, cell)) =
        paired_by_click(registry, aimed, block, face).filter(|_| single)
    {
        (PlaceBranch::PairAimed, against, aimed_cell, half, cell)
    } else {
        let solid = registry.is(aimed, BlockFlags::SOLID);
        observer.step(PlaceStep::Against { solid });
        if !solid {
            return Err(EditError::NoSupport);
        }
        let pos = face.neighbor(against);
        let there = loaded_block(world, pos)?;
        let there_cell = world.cell(pos).ok_or(EditError::NotLoaded(pos))?;
        observer.step(PlaceStep::Beside {
            pos,
            cell: there_cell,
        });
        if there == BlockId::AIR || registry.is(there, BlockFlags::REPLACEABLE) {
            (
                PlaceBranch::Beside,
                pos,
                there_cell,
                incoming,
                Cell::single(incoming),
            )
        } else if there_cell.is_mixed() {
            return Err(EditError::Occupied);
        } else if let Some(double) = completed_by(registry, there, incoming) {
            (
                PlaceBranch::CompleteBeside,
                pos,
                there_cell,
                double,
                Cell::single(double),
            )
        } else if let Some(cell) = paired_with(registry, there, incoming) {
            (PlaceBranch::PairBeside, pos, there_cell, incoming, cell)
        } else {
            return Err(EditError::Occupied);
        }
    };
    observer.step(PlaceStep::Destination {
        branch,
        pos,
        before,
    });
    // A block that needs a support stands only on one (step B1-10): the neighbour across its
    // needed face offers a support covering its needed area (step B3-5a, ADR 0034).
    // A mixed cell supports with its two parts together (step M6a).
    if let Some(need) = registry.required_support(state) {
        let across = need.face.neighbor(pos);
        loaded_block(world, across)?;
        let neighbour = world.cell(across).ok_or(EditError::NotLoaded(across))?;
        let stands = registry.stands_on_cell(state, neighbour);
        observer.step(PlaceStep::Support {
            needs: need.face,
            across,
            neighbour,
            stands,
        });
        if !stands {
            return Err(EditError::NoSupport);
        }
    }
    // The state written, with the corner it forms there (step B3-6b).
    let obstruction = if state_obstructs(world, registry, state, pos, players) {
        Obstruction::WrittenState
    } else if neighbours_obstruct(world, registry, pos, cell, players) {
        Obstruction::Neighbour
    } else {
        Obstruction::Free
    };
    observer.step(PlaceStep::Players(obstruction));
    if obstruction != Obstruction::Free {
        return Err(EditError::ObstructedByPlayer);
    }
    Ok(Resolution { pos, state, cell })
}

/// Whether `state` written at `pos` (with the shape it takes there: a corner, a connected
/// variant) would hold a player: one rule for placing and for interacting (ADR 0041).
fn state_obstructs(
    world: &VoxelWorld,
    registry: &BlockRegistry,
    state: BlockId,
    pos: BlockPos,
    players: &[Aabb],
) -> bool {
    collision_in(world, registry, state, pos)
        .boxes()
        .iter()
        .any(|one| {
            let body = one.aabb_in(pos);
            players.iter().any(|player| player.overlaps(body))
        })
}

/// The cell an interact with `block` writes (ADR 0041), pure, decided in order: the cell is
/// loaded and holds a single block; its state is `expected` (else [`EditError::Stale`]: another
/// change came first, or the request is a duplicate); the hit lies on that state's selection
/// (else `TargetChanged`); a transition changes it (`BlockRegistry::swung`: a closed swing
/// opens away from `actor`, an open one closes; else `BlockRegistry::pressed`, what its
/// `interact` writes from this state on this face; else `NotInteractive`); the state written
/// holds no player, the actor included, nor turns a neighbour around one (else
/// `ObstructedByPlayer`: a gate never closes on anyone).
#[expect(
    clippy::too_many_arguments,
    reason = "the interact's fields and the world they are judged against, one pure rule"
)]
pub fn resolve_interact(
    world: &VoxelWorld,
    registry: &BlockRegistry,
    block: BlockPos,
    face: Face,
    hit: [u8; 3],
    expected: BlockId,
    players: &[Aabb],
    actor: Option<&Aabb>,
) -> Result<Cell, EditError> {
    loaded_block(world, block)?;
    let cell = world.cell(block).ok_or(EditError::NotLoaded(block))?;
    if cell.is_mixed() {
        return Err(EditError::NotInteractive);
    }
    let old = cell.first;
    if old != expected {
        return Err(EditError::Stale);
    }
    if !hit_on_selection(&selection_in(world, registry, old, block), face, hit) {
        return Err(EditError::TargetChanged);
    }
    let in_front = actor
        .zip(registry.front_face(old))
        .is_some_and(|(actor, front)| actor_in_front(actor, block, front));
    let new = registry
        .swung(old, in_front)
        .or_else(|| registry.pressed(old, face))
        .ok_or(EditError::NotInteractive)?;
    let written = Cell::single(new);
    if state_obstructs(world, registry, new, block, players)
        || neighbours_obstruct(world, registry, block, written, players)
    {
        return Err(EditError::ObstructedByPlayer);
    }
    Ok(written)
}

/// Whether `actor`'s box centre lies on the side of `block` its `front` face looks to (integer
/// sub-block units: exact on both machines); exactly level with the block's centre is behind.
fn actor_in_front(actor: &Aabb, block: BlockPos, front: Face) -> bool {
    // Twice the centres, so no halving rounds: the box's min + max against the cell's.
    let cell_twice = |coord: i32| coord * 2 * SUB_BLOCK_UNITS + SUB_BLOCK_UNITS;
    let (actor_twice, cell) = match front {
        Face::PosX | Face::NegX => (actor.min.x + actor.max.x, cell_twice(block.x)),
        Face::PosZ | Face::NegZ => (actor.min.z + actor.max.z, cell_twice(block.z)),
        Face::PosY | Face::NegY => (actor.min.y + actor.max.y, cell_twice(block.y)),
    };
    match front {
        Face::PosX | Face::PosY | Face::PosZ => actor_twice > cell,
        Face::NegX | Face::NegY | Face::NegZ => actor_twice < cell,
    }
}

/// What the aim's hit is checked against in the aimed cell: its block's selection (with the
/// corner it forms), or a mixed cell's parts together (step M3).
fn aimed_selection<'r>(
    world: &VoxelWorld,
    registry: &'r BlockRegistry,
    cell: Cell,
    pos: BlockPos,
) -> Cow<'r, Shape> {
    if cell.is_mixed() {
        registry.cell_selection(cell)
    } else {
        selection_in(world, registry, cell.first, pos)
    }
}

/// The half of another half-cell block a click on `aimed`'s open face places into its cell,
/// and the mixed cell they make (step M3, ADR 0036 amendment: halves of two different blocks
/// in one cell); none when `aimed` is no half, the face is not its open one, or `block` is no
/// half-cell block, or the same one (then it completes: `completed_by_click`).
fn paired_by_click(
    registry: &BlockRegistry,
    aimed: BlockId,
    block: BlockId,
    face: Face,
) -> Option<(BlockId, Cell)> {
    let side = registry.half_cell_side(aimed)?;
    if face != side.opposite() || registry.block_type(aimed)? == registry.block_type(block)? {
        return None;
    }
    let half = registry.half_cell_with_side(block, side.opposite())?;
    Some((half, registry.normalize_cell(aimed, half)?))
}

/// The mixed cell `incoming` (a half placed as `placement_state` chose) makes with the half
/// of another block `there` holds, when they lie on opposite sides (step M3).
fn paired_with(registry: &BlockRegistry, there: BlockId, incoming: BlockId) -> Option<Cell> {
    if registry.block_type(there)? == registry.block_type(incoming)? {
        return None;
    }
    registry
        .normalize_cell(there, incoming)
        .filter(|cell| cell.is_mixed())
}

/// The part of `cell` a hit on `face` lands on (step M3): the part whose selection holds the
/// hit on that face exactly across it (the tolerance only on the face's depth), else the
/// first within [`HIT_TOLERANCE`] across too (a hit just past an edge); none when it lands on
/// no part. Exactly is half-open, `min <= hit < max` in 1/256: the client's hit is rounded
/// down (`hit_fraction`), so 128 is the band just above a seam at half height, the upper
/// half's (review of V4-4a). Exact first (audit V4-4a): with the tolerance alone, the lower
/// half also took hits up to 4/256 above the seam, aimed at the upper one.
#[must_use]
pub fn part_at(registry: &BlockRegistry, cell: Cell, face: Face, hit: [u8; 3]) -> Option<BlockId> {
    cell.parts()
        .find(|&part| hit_on(registry.selection(part), face, hit, 0))
        .or_else(|| {
            cell.parts()
                .find(|&part| hit_on_selection(registry.selection(part), face, hit))
        })
}

/// The cell left once the part `hit` lands on is broken (step M3): the other part alone, or
/// air for a single cell; `TargetChanged` when the hit lands on no part. Whether the part may
/// be broken is the caller's rule (`BREAKABLE`).
pub fn without_part(
    registry: &BlockRegistry,
    cell: Cell,
    face: Face,
    hit: [u8; 3],
) -> Result<(BlockId, Cell), EditError> {
    let part = part_at(registry, cell, face, hit).ok_or(EditError::TargetChanged)?;
    let left = if !cell.is_mixed() {
        Cell::single(BlockId::AIR)
    } else if part == cell.first {
        Cell::single(cell.second)
    } else {
        Cell::single(cell.first)
    };
    Ok((part, left))
}

/// Whether the block `state` would stand in `pos` (ADR 0034, its `requires_support`), as a
/// placement asks it: always, when it needs nothing. Nothing past the world's edge holds a block
/// up; [`EditError::NotLoaded`] names the cell that would, when it is not known.
pub fn stands_at(
    world: &VoxelWorld,
    registry: &BlockRegistry,
    state: BlockId,
    pos: BlockPos,
) -> Result<bool, EditError> {
    let Some(need) = registry.required_support(state) else {
        return Ok(true);
    };
    let across = need.face.neighbor(pos);
    if !across.is_in_world() {
        return Ok(false);
    }
    let neighbour = world.cell(across).ok_or(EditError::NotLoaded(across))?;
    Ok(registry.stands_on_cell(state, neighbour))
}

/// The cell a player's break of the whole block `old` in `pos` writes: empty, or what the block
/// leaves (ADR 0033, amendment of 2026-12-23), unless that would not stand there. Refused where
/// what is written, or a neighbour's shape beside it, would hold a player.
pub(super) fn resolve_break(
    world: &VoxelWorld,
    registry: &BlockRegistry,
    pos: BlockPos,
    old: BlockId,
    players: &[Aabb],
) -> Result<Cell, EditError> {
    let mut left = registry.left_by(old, Loss::Broken);
    if !stands_at(world, registry, left, pos)? {
        left = BlockId::AIR;
    }
    let cell = Cell::single(left);
    if obstructs_player(world, registry, pos, cell, players) {
        return Err(EditError::ObstructedByPlayer);
    }
    Ok(cell)
}

/// Whether the single block `written` in `pos` would hold a player inside a shape, its own or a
/// neighbour's: for a block the simulation writes by itself (a fluid's reaction, ADR 0047), as
/// a placement checks its own.
#[must_use]
pub fn obstructs_player(
    world: &VoxelWorld,
    registry: &BlockRegistry,
    pos: BlockPos,
    written: game_voxel::Cell,
    players: &[Aabb],
) -> bool {
    state_obstructs(world, registry, written.first, pos, players)
        || neighbours_obstruct(world, registry, pos, written, players)
}

/// Whether writing `written` in `pos` would turn a neighbour whose shape its
/// neighbours choose into a shape overlapping a player (step B3-6b, review of B3-6a; a
/// connected block's arm since the ADR 0034 amendment of 2026-12-19): an edit changes the
/// corner its neighbours form (a block forming corners behind one broken makes it straight
/// again, one placed in front makes it an inner corner) or the arms a connected block grows,
/// and the boxes they then have are checked against the players as the written block's are, so
/// no edit puts a box around a player; a neighbour above or below only when it reads those
/// cells (a tapered stack, caves step C7, review of C6 to C8). Only such blocks are looked at;
/// their variant is read as it will be once `written` is there: the whole cell written (review
/// of C1-C4: a half completing a mixed cell offers a full face it alone does not, and a
/// wall beside it grows an arm).
pub(crate) fn neighbours_obstruct(
    world: &VoxelWorld,
    registry: &BlockRegistry,
    pos: BlockPos,
    written: game_voxel::Cell,
    players: &[Aabb],
) -> bool {
    if players.is_empty() {
        return false;
    }
    Face::ALL.into_iter().any(|face| {
        let cell = face.neighbor(pos);
        // Above and below, only a block reading those cells (a tapered stack, caves step C7).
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
        let variant = registry.variant_at(block, |side| {
            let next = side.neighbor(cell);
            if next == pos {
                Some(written)
            } else {
                world.cell(next)
            }
        });
        registry
            .collision_at(block, variant)
            .boxes()
            .iter()
            .any(|one| {
                let body = one.aabb_in(cell);
                players.iter().any(|player| player.overlaps(body))
            })
    })
}

/// The selection shape of `block` in `cell`: the variant its neighbours choose (a
/// corner, step B3-6b; a connected block's arms), as the client's aim reads it, else its own.
#[must_use]
pub fn selection_in<'r>(
    world: &VoxelWorld,
    registry: &'r BlockRegistry,
    block: BlockId,
    cell: BlockPos,
) -> Cow<'r, Shape> {
    if !registry.derives_from_neighbours(block) {
        return Cow::Borrowed(registry.selection(block));
    }
    let variant = registry.variant_at(block, |face| world.cell(face.neighbor(cell)));
    registry.selection_at(block, variant)
}

/// Whether `hit` (1/256 of the aimed cell per axis, 255 its far side) lies on `face` of one of
/// the aimed cell's selection boxes (`selection`), within [`HIT_TOLERANCE`] (air has none:
/// never).
pub(super) fn hit_on_selection(selection: &Shape, face: Face, hit: [u8; 3]) -> bool {
    hit_on(selection, face, hit, HIT_TOLERANCE)
}

/// [`hit_on_selection`] with `across` as the tolerance across the face (its depth keeps
/// [`HIT_TOLERANCE`]).
fn hit_on(selection: &Shape, face: Face, hit: [u8; 3], across: i32) -> bool {
    if across == 0 {
        return hit_in(selection, face, hit);
    }
    let (axis, positive) = face_axis(face);
    // Sixteenths to 1/256, the cell's far side written 255.
    let units = |sixteenths: u8| (i32::from(sixteenths) * 16).min(255);
    let near = |value: u8, target: i32| (i32::from(value) - target).abs() <= HIT_TOLERANCE;
    selection.boxes().iter().any(|one| {
        let plane = units(if positive {
            one.max[axis]
        } else {
            one.min[axis]
        });
        let within = |other: usize| {
            let value = i32::from(hit[other]);
            units(one.min[other]) - across <= value && value <= units(one.max[other]) + across
        };
        near(hit[axis], plane) && (0..3).filter(|&other| other != axis).all(within)
    })
}

/// Whether `hit` lies on `face` of one of `selection`'s boxes (its depth within
/// [`HIT_TOLERANCE`]) and inside the box across it, half-open: `min <= hit < max` in 1/256,
/// as the client's rounded-down hit means.
fn hit_in(selection: &Shape, face: Face, hit: [u8; 3]) -> bool {
    let (axis, positive) = face_axis(face);
    let raw = |sixteenths: u8| i32::from(sixteenths) * 16;
    selection.boxes().iter().any(|one| {
        let plane = raw(if positive {
            one.max[axis]
        } else {
            one.min[axis]
        })
        .min(255);
        let depth = (i32::from(hit[axis]) - plane).abs() <= HIT_TOLERANCE;
        depth
            && (0..3).filter(|&other| other != axis).all(|other| {
                let value = i32::from(hit[other]);
                raw(one.min[other]) <= value && value < raw(one.max[other])
            })
    })
}

/// The value of `id`'s `half_cell` property, if its type has one.
fn half_cell_value(registry: &BlockRegistry, id: BlockId) -> Option<&str> {
    let block_type = registry.block_type(id)?;
    let property = registry.property_id(block_type, HALF_CELL)?;
    registry.value_name(id, property)
}

/// `id` with its `half_cell` property set to `double`.
fn doubled(registry: &BlockRegistry, id: BlockId) -> Option<BlockId> {
    let block_type = registry.block_type(id)?;
    let property = registry.property_id(block_type, HALF_CELL)?;
    let double = registry
        .properties(block_type)
        .iter()
        .find(|definition| definition.name == HALF_CELL)?
        .values
        .iter()
        .position(|value| value == DOUBLE)?;
    registry.with_property(id, property, u16::try_from(double).ok()?)
}

/// The `double` state of the aimed half when `block` is the same block and the click is on the
/// half's open face (a bottom half's top, a top half's bottom).
fn completed_by_click(
    registry: &BlockRegistry,
    aimed: BlockId,
    block: BlockId,
    face: Face,
) -> Option<BlockId> {
    if registry.block_type(aimed)? != registry.block_type(block)? {
        return None;
    }
    // The open face of a half looks into the empty half: away from the side it lies on.
    let open = side_of_value(half_cell_value(registry, aimed)?)?.opposite();
    if face == open {
        doubled(registry, aimed)
    } else {
        None
    }
}

/// The `double` state of `there` when `incoming` is the other half of the same block.
fn completed_by(registry: &BlockRegistry, there: BlockId, incoming: BlockId) -> Option<BlockId> {
    if registry.block_type(there)? != registry.block_type(incoming)? {
        return None;
    }
    let (one, other) = (
        side_of_value(half_cell_value(registry, there)?)?,
        side_of_value(half_cell_value(registry, incoming)?)?,
    );
    if one == other.opposite() {
        doubled(registry, there)
    } else {
        None
    }
}

/// The side of the cell a half-cell block's half lies against (step M1: vertical halves too);
/// none for `double`.
fn side_of_value(value: &str) -> Option<Face> {
    match value {
        BOTTOM => Some(Face::NegY),
        TOP => Some(Face::PosY),
        "north" => Some(Face::NegZ),
        "south" => Some(Face::PosZ),
        "west" => Some(Face::NegX),
        "east" => Some(Face::PosX),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
