//! Where a placement goes and what it writes (step B3-2b, ADR 0035): [`resolve_place`], the
//! one function the client predicts with and the server decides with.
//!
//! A placement names the **aimed cell** (`against`: the cell whose selection shape the ray
//! hit, never rewritten by the client), the face hit and the aim. The resolver decides, in
//! order:
//!
//! 1. the **destination**: the aimed cell itself when the incoming block replaces it (a
//!    `REPLACEABLE` block: grass, a flower) or completes it (the other half of the same slab,
//!    clicked on its open face); else the neighbour across the face, which must be air, a
//!    replaceable block, or a half of the same slab that the incoming half completes; placing
//!    beside a block needs that block `SOLID` (something to place against);
//! 2. the **state**: [`crate::placement_state`], or the `double` state of a completed slab;
//! 3. the **support** the incoming block needs, from its own rule (`requires_support`: the
//!    neighbour across its needed face offers a support covering its needed area, step B3-5a),
//!    never "the cell behind along the ray";
//! 4. that no player's box overlaps the **collision boxes of the state written** (a player
//!    standing on a bottom slab keeps its top half free from beside; one inside it blocks it),
//!    read with the corner it forms there, nor those a horizontal neighbour forming corners
//!    takes once it is written ([`neighbours_obstruct`], step B3-6b).
//!
//! A refusal never writes elsewhere: a cell changed between the click and the decision is
//! refused as it now is, never redirected to a neighbour. The aim's hit point must lie on the
//! face named of one of the aimed state's selection boxes ([`EditError::TargetChanged`]
//! otherwise): a second click on a slab completed meanwhile (its top no longer at half
//! height) is refused, never placed above it.

use game_protocol::PlaceAim;
use game_voxel::{Aabb, BlockFlags, BlockId, BlockPos, BlockRegistry, Face, Shape, face_axis};

use crate::collision_in;

use super::{EditError, loaded_block};
use crate::VoxelWorld;

/// The property a slab's states are told apart by, and its values (the `slab` trait's).
const SLAB: &str = "slab";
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
    /// The state written there.
    pub state: BlockId,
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
    if registry.name(block).is_none() {
        return Err(EditError::UnknownBlock(block));
    }
    if !registry.is(block, BlockFlags::PLACEABLE) {
        return Err(EditError::NotPlaceable(block));
    }
    let aimed = loaded_block(world, against)?;
    if !hit_on_selection(selection_in(world, registry, aimed, against), face, aim.hit) {
        return Err(EditError::TargetChanged);
    }
    let incoming = crate::placement_state(registry, block, face, aim);
    let (pos, state) = if registry.is(aimed, BlockFlags::REPLACEABLE) {
        (against, incoming)
    } else if let Some(double) = completed_by_click(registry, aimed, block, face) {
        (against, double)
    } else {
        if !registry.is(aimed, BlockFlags::SOLID) {
            return Err(EditError::NoSupport);
        }
        let pos = face.neighbor(against);
        let there = loaded_block(world, pos)?;
        if there == BlockId::AIR || registry.is(there, BlockFlags::REPLACEABLE) {
            (pos, incoming)
        } else if let Some(double) = completed_by(registry, there, incoming) {
            (pos, double)
        } else {
            return Err(EditError::Occupied);
        }
    };
    // A block that needs a support stands only on one (step B1-10): the neighbour across its
    // needed face offers a support covering its needed area (step B3-5a, ADR 0034).
    if let Some(need) = registry.required_support(state) {
        let neighbour = loaded_block(world, need.face.neighbor(pos))?;
        if !registry.stands_on(state, neighbour) {
            return Err(EditError::NoSupport);
        }
    }
    // The state written, with the corner it forms there (step B3-6b).
    let obstructed = collision_in(world, registry, state, pos)
        .boxes()
        .iter()
        .any(|one| {
            let body = one.aabb_in(pos);
            players.iter().any(|player| player.overlaps(body))
        });
    if obstructed || neighbours_obstruct(world, registry, pos, state, players) {
        return Err(EditError::ObstructedByPlayer);
    }
    Ok(Resolution { pos, state })
}

/// Whether writing `written` in `pos` would turn a horizontal neighbour forming corners into
/// a shape overlapping a player (step B3-6b, review of B3-6a): an edit changes the corner its
/// neighbours form (a stair behind one broken makes it straight again, one placed in front
/// makes it an inner corner), and the boxes they then have are checked against the players
/// as the written block's are, so no edit puts a box around a player. Only blocks forming
/// corners are looked at; the corner is read as it will be once `written` is there.
pub(crate) fn neighbours_obstruct(
    world: &VoxelWorld,
    registry: &BlockRegistry,
    pos: BlockPos,
    written: BlockId,
    players: &[Aabb],
) -> bool {
    if players.is_empty() {
        return false;
    }
    [Face::NegX, Face::PosX, Face::NegZ, Face::PosZ]
        .into_iter()
        .any(|face| {
            let cell = face.neighbor(pos);
            let Some(block) = world
                .block(cell)
                .filter(|&block| registry.forms_corners(block))
            else {
                return false;
            };
            let corner = registry.corner_at(block, |side| {
                let next = side.neighbor(cell);
                if next == pos {
                    Some(written)
                } else {
                    world.block(next)
                }
            });
            registry
                .collision_at(block, corner)
                .boxes()
                .iter()
                .any(|one| {
                    let body = one.aabb_in(cell);
                    players.iter().any(|player| player.overlaps(body))
                })
        })
}

/// The selection shape of `block` in `cell`: the corner it forms with its neighbours when it
/// forms corners (step B3-6b, as the client's aim reads it), else its own.
#[must_use]
pub fn selection_in<'r>(
    world: &VoxelWorld,
    registry: &'r BlockRegistry,
    block: BlockId,
    cell: BlockPos,
) -> &'r Shape {
    if !registry.forms_corners(block) {
        return registry.selection(block);
    }
    let corner = registry.corner_at(block, |face| world.block(face.neighbor(cell)));
    registry.selection_at(block, corner)
}

/// Whether `hit` (1/256 of the aimed cell per axis, 255 its far side) lies on `face` of one of
/// the aimed cell's selection boxes (`selection`), within [`HIT_TOLERANCE`] (air has none:
/// never).
fn hit_on_selection(selection: &Shape, face: Face, hit: [u8; 3]) -> bool {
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
            units(one.min[other]) - HIT_TOLERANCE <= value
                && value <= units(one.max[other]) + HIT_TOLERANCE
        };
        near(hit[axis], plane) && (0..3).filter(|&other| other != axis).all(within)
    })
}

/// The value of `id`'s `slab` property, if its type has one.
fn slab_value(registry: &BlockRegistry, id: BlockId) -> Option<&str> {
    let block_type = registry.block_type(id)?;
    let property = registry.property_id(block_type, SLAB)?;
    registry.value_name(id, property)
}

/// `id` with its `slab` property set to `double`.
fn doubled(registry: &BlockRegistry, id: BlockId) -> Option<BlockId> {
    let block_type = registry.block_type(id)?;
    let property = registry.property_id(block_type, SLAB)?;
    let double = registry
        .properties(block_type)
        .iter()
        .find(|definition| definition.name == SLAB)?
        .values
        .iter()
        .position(|value| value == DOUBLE)?;
    registry.with_property(id, property, u16::try_from(double).ok()?)
}

/// The double state of the aimed half when `block` is the same slab and the click is on the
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
    let open = slab_side(slab_value(registry, aimed)?)?.opposite();
    if face == open {
        doubled(registry, aimed)
    } else {
        None
    }
}

/// The double state of `there` when `incoming` is the other half of the same slab.
fn completed_by(registry: &BlockRegistry, there: BlockId, incoming: BlockId) -> Option<BlockId> {
    if registry.block_type(there)? != registry.block_type(incoming)? {
        return None;
    }
    let (one, other) = (
        slab_side(slab_value(registry, there)?)?,
        slab_side(slab_value(registry, incoming)?)?,
    );
    if one == other.opposite() {
        doubled(registry, there)
    } else {
        None
    }
}

/// The side of the cell a slab's half lies against (step M1: vertical halves too); none for
/// `double`.
fn slab_side(value: &str) -> Option<Face> {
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
