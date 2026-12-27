//! Where a placement goes and what it writes (ADR 0035): [`resolve_place`], the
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
//!    neighbour across its needed face offers a support covering its needed area),
//!    never "the cell behind along the ray";
//! 4. that no player's box overlaps the **collision boxes of the state written** (a player
//!    standing on a bottom half keeps its top half free from beside; one inside it blocks it),
//!    read with the corner it forms there, nor those a horizontal neighbour forming corners
//!    takes once it is written (`writes::obstruction`).
//!
//! A block of several cells (ADR 0056) is placed whole: its type's `anchors` are the parts that
//! may take the destination, tried in order; each other cell must be free, each part held and
//! clear of players. The first that fits is written, else the first one's refusal is given.
//!
//! A refusal never writes elsewhere: a cell changed between the click and the decision is
//! refused as it now is, never redirected to a neighbour. The aim's hit point must lie on the
//! face named of one of the aimed state's selection boxes ([`EditError::TargetChanged`]
//! otherwise): a second click on a half completed meanwhile (its top no longer at half
//! height) is refused, never placed above it.

use game_protocol::PlaceAim;
use std::borrow::Cow;

use game_voxel::{
    Aabb, BlockFlags, BlockId, BlockPos, BlockRegistry, Cell, Face, SUB_BLOCK_UNITS,
    shape::{Ramp, Shape, face_axis},
    spatial::RayCell,
};

use super::trace::{Obstruction, PlaceBranch, PlaceObserver, PlaceStep, PlaceTrace};
use super::worked::{Actor, worked_by};
use super::writes::{
    all_stand, cell_after, change_whole, clear_the_rest, obstruction, writes_obstruct,
};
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
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Resolution {
    /// The cell written: the destination the aim chose.
    pub pos: BlockPos,
    /// The state written there: the block placed (or the `double` state it completes).
    pub state: BlockId,
    /// What the cell holds afterwards: `state` alone, or with the half of another block
    /// already there in the other half (ADR 0036 amendment: a mixed cell).
    pub cell: Cell,
    /// The other cells written with it (ADR 0056): the other parts of a block of several cells,
    /// then what is left, nothing, of one it takes a part of.
    pub others: Vec<(BlockPos, Cell)>,
}

impl Resolution {
    /// Every cell written, the destination first.
    #[must_use]
    pub fn writes(self) -> Vec<(BlockPos, Cell)> {
        let mut writes = vec![(self.pos, self.cell)];
        writes.extend(self.others);
        writes
    }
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

/// [`resolve_place`], telling `observer` each step it takes (the block inspector's explanation of a
/// placement). The result never depends on the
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
    if registry.is_part(state) {
        return place_whole(world, registry, pos, state, players, observer);
    }
    settle(world, registry, (pos, state, cell), &[], players, observer)
}

/// Places the block of several cells `state` is a part of (ADR 0056), one of its parts in `pos`:
/// the first of its type's anchors that fits, else the first one's refusal. `observer` is told the
/// steps of the one answered alone.
fn place_whole<O: PlaceObserver>(
    world: &VoxelWorld,
    registry: &BlockRegistry,
    pos: BlockPos,
    state: BlockId,
    players: &[Aabb],
    observer: &mut O,
) -> Result<Resolution, EditError> {
    let anchors = registry
        .block_type(state)
        .and_then(|block| registry.type_multi_cell(block))
        .map_or(&[][..], |multi_cell| multi_cell.anchors.as_slice());
    let mut answer = None;
    for &anchor in anchors {
        let Some(part) = registry.as_part(state, anchor) else {
            continue;
        };
        let rest: Vec<(BlockPos, BlockId)> = registry.other_parts(part, pos).collect();
        let mut trace = PlaceTrace::default();
        let first = (pos, part, Cell::single(part));
        let settled = settle(world, registry, first, &rest, players, &mut trace);
        let fits = settled.is_ok();
        if fits || answer.is_none() {
            answer = Some((settled, trace));
        }
        if fits {
            break;
        }
    }
    // The registry gives every such type an anchor.
    let (settled, trace) = answer.ok_or(EditError::NotPlaceable(state))?;
    for step in trace.steps {
        observer.step(step);
    }
    settled
}

/// Whether the blocks chosen may be written, together: `first`, the destination with the state
/// placed there and the cell it makes, and `rest`, the other parts of its block (ADR 0056). In
/// order: each cell of `rest` is free (the destination was chosen so), each block is held, no
/// player is in the way.
fn settle<O: PlaceObserver>(
    world: &VoxelWorld,
    registry: &BlockRegistry,
    first: (BlockPos, BlockId, Cell),
    rest: &[(BlockPos, BlockId)],
    players: &[Aabb],
    observer: &mut O,
) -> Result<Resolution, EditError> {
    let (pos, state, cell) = first;
    if !rest.is_empty() {
        let replaces = registry
            .block_type(state)
            .and_then(|block| registry.type_multi_cell(block))
            .is_some_and(|multi_cell| multi_cell.replaces);
        let mut taken = None;
        for &(at, _) in rest {
            let there = loaded_block(world, at)?;
            let free =
                there == BlockId::AIR || replaces && registry.is(there, BlockFlags::REPLACEABLE);
            if !free {
                let there = world.cell(at).ok_or(EditError::NotLoaded(at))?;
                taken = Some((at, there));
                break;
            }
        }
        observer.step(PlaceStep::Room {
            cells: rest.len(),
            taken,
        });
        if taken.is_some() {
            return Err(EditError::Occupied);
        }
    }
    let mut writes = vec![(pos, cell)];
    writes.extend(rest.iter().map(|&(at, part)| (at, Cell::single(part))));
    clear_the_rest(world, registry, &mut writes);
    let states = || std::iter::once((pos, state)).chain(rest.iter().copied());
    // A block that needs a support stands only on one: the neighbour across its
    // needed face offers a support covering its needed area (ADR 0034).
    // A mixed cell supports with its two parts together. Each part of a block of
    // several cells needs its own, but one that stands on another part (`required_support`).
    let mut held = None;
    for (at, part) in states() {
        let Some(need) = registry.required_support(part) else {
            continue;
        };
        let across = need.face.neighbor(at);
        loaded_block(world, across)?;
        let neighbour = cell_after(world, &writes, across).ok_or(EditError::NotLoaded(across))?;
        let stands = registry.stands_on_cell(part, neighbour);
        let step = PlaceStep::Support {
            needs: need.face,
            across,
            neighbour,
            stands,
        };
        if !stands {
            observer.step(step);
            return Err(EditError::NoSupport);
        }
        held = held.or(Some(step));
    }
    if let Some(step) = held {
        observer.step(step);
    }
    // The states written, with the corner each forms there.
    let obstruction = obstruction(world, registry, states(), &writes, players);
    observer.step(PlaceStep::Players(obstruction));
    if obstruction != Obstruction::Free {
        return Err(EditError::ObstructedByPlayer);
    }
    Ok(Resolution {
        pos,
        state,
        cell,
        others: writes.split_off(1),
    })
}

/// The cells an interact with `block` writes (ADR 0041), that one first, then the other parts of a
/// block of several cells changed alike (ADR 0056); pure, decided in order: the cell is
/// loaded and holds a single block; its state is `expected` (else [`EditError::Stale`]: another
/// change came first, or the request is a duplicate); the hit lies on that state's selection
/// (else `TargetChanged`); a transition changes it (`BlockRegistry::swung`: a closed swing
/// opens away from `actor`, an open one closes; else `BlockRegistry::pressed`, what its
/// `interact` writes from this state on this face; else [`worked_by`], what `actor` holds makes of
/// it, where that stands; else `NotInteractive`); the state written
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
    actor: Option<Actor<'_>>,
) -> Result<Vec<(BlockPos, Cell)>, EditError> {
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
        .is_some_and(|(actor, front)| actor_in_front(actor.body, block, front));
    let answered = (registry.swung(old, in_front)).or_else(|| registry.pressed(old, face));
    let writes = match answered {
        Some(new) => change_whole(world, registry, block, old, new)?,
        None => {
            let hand = actor.and_then(|actor| actor.hand);
            let (_, new) = (hand.and_then(|hand| worked_by(world, registry, block, face, hand)))
                .ok_or(EditError::NotInteractive)?;
            let writes = change_whole(world, registry, block, old, new)?;
            // What is worked must not go at once for want of what holds it up.
            if !all_stand(world, registry, &writes)? {
                return Err(EditError::NoSupport);
            }
            writes
        }
    };
    let new = (writes.first()).map_or(old, |(_, cell)| cell.first);
    // A press that changes nothing puts nothing where a player stands.
    if new != old && writes_obstruct(world, registry, &writes, players) {
        return Err(EditError::ObstructedByPlayer);
    }
    Ok(writes)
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
/// corner it forms), or a mixed cell's parts together.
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
/// and the mixed cell they make (ADR 0036 amendment: halves of two different blocks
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
/// of another block `there` holds, when they lie on opposite sides.
fn paired_with(registry: &BlockRegistry, there: BlockId, incoming: BlockId) -> Option<Cell> {
    if registry.block_type(there)? == registry.block_type(incoming)? {
        return None;
    }
    registry
        .normalize_cell(there, incoming)
        .filter(|cell| cell.is_mixed())
}

/// The part of `cell` a hit on `face` lands on: the part whose selection holds the
/// hit on that face exactly across it (the tolerance only on the face's depth), else the
/// first within [`HIT_TOLERANCE`] across too (a hit just past an edge); none when it lands on
/// no part. Exactly is half-open, `min <= hit < max` in 1/256: the client's hit is rounded
/// down (`hit_fraction`), so 128 is the band just above a seam at half height, the upper
/// half's (review of V4-4a). Exact first: with the tolerance alone, the lower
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

/// The cell left once the part `hit` lands on is broken: the other part alone, or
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

/// The selection shape of `block` in `cell`: the variant its neighbours choose (a
/// corner; a connected block's arms), as the client's aim reads it, else its own.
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

/// What an aim can select in `pos` (ADR 0034): its block's selection shape
/// (any block but air, solid or not: a block without collision is selectable; a half-cell
/// block only in its own half). The fluid layer is not read: one aims through a fluid at the
/// block behind (ADR 0047), and a block in a fluid is aimed at as itself.
/// `Unknown` in an unloaded chunk, so the ray stops there. A block forming corners is aimed at
/// as the corner its neighbours make ([`selection_in`]).
#[must_use]
pub fn ray_cell<'r>(world: &VoxelWorld, registry: &'r BlockRegistry, pos: BlockPos) -> RayCell<'r> {
    let Some(cell) = world.cell(pos) else {
        return RayCell::Unknown;
    };
    let block = cell.first;
    if block == BlockId::AIR {
        return RayCell::Empty;
    }
    // A mixed cell is hit as its whole cell; the hit point names the part ([`part_at`]).
    if cell.is_mixed() {
        return RayCell::Full;
    }
    let selection = selection_in(world, registry, block, pos);
    if selection.is_full() {
        RayCell::Full
    } else if selection.is_empty() {
        RayCell::Empty
    } else if let Some(ramp) = selection.ramp() {
        RayCell::Ramp(ramp)
    } else {
        RayCell::Boxes(match selection {
            Cow::Borrowed(shape) => Cow::Borrowed(shape.boxes()),
            Cow::Owned(shape) => Cow::Owned(shape.boxes().to_vec()),
        })
    }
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
    if let Some(ramp) = selection.ramp() {
        return hit_on_ramp(ramp, face, hit, across);
    }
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

/// [`hit_on`] for a ramp: its incline is its top, whatever height it is hit at.
fn hit_on_ramp(ramp: Ramp, face: Face, hit: [u8; 3], across: i32) -> bool {
    let (axis, positive) = face_axis(face);
    let (rise_axis, rises) = face_axis(ramp.toward());
    let [x, y, z] = hit.map(i32::from);
    let from_corner = if rise_axis == 0 { x } else { z };
    let along = if rises {
        from_corner
    } else {
        255 - from_corner
    };
    // The hit is rounded down along the ramp and up it: a unit of each.
    let top = ramp.height_at(along, 256) + 1;
    if axis == 1 && positive {
        return (y - top).abs() <= HIT_TOLERANCE + across;
    }
    let depth = i32::from(hit[axis]) - if positive { 255 } else { 0 };
    depth.abs() <= HIT_TOLERANCE && (axis == 1 || y <= top + across)
}

/// The value of `id`'s `half_cell` property, if its type has one.
fn half_cell_value(registry: &BlockRegistry, id: BlockId) -> Option<&str> {
    let block_type = registry.block_type(id)?;
    let property = registry.property_id(block_type, HALF_CELL)?;
    registry.value_name(id, property)
}

/// How many placements made `id`: two for the state whose two halves are of one block, else one.
#[must_use]
pub fn placements_in(registry: &BlockRegistry, id: BlockId) -> u32 {
    if half_cell_value(registry, id) == Some(DOUBLE) {
        2
    } else {
        1
    }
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

/// The side of the cell a half-cell block's half lies against (vertical halves too);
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
