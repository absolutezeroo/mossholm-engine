//! A cell of the world as bodies hit it and as the aim meets it.

use game_sim::VoxelWorld;
use game_voxel::{BlockId, BlockPos, BlockRegistry, spatial::RayCell};

/// Unloaded chunks read as air: only for chunks outside the world (meshing waits for loaded
/// neighbours), never for collision or aiming. The tests' reference for the meshing paths.
#[cfg(test)]
pub fn block_or_air(world: &VoxelWorld, pos: BlockPos) -> BlockId {
    world.block(pos).unwrap_or(BlockId::AIR)
}

/// What stops the camera in `pos` (ADR 0034): its block's collision shape, so the
/// camera sees past a half-cell block's empty half or a block without collision and stops at a
/// wall. `Unknown` in an unloaded chunk (the camera's ray stops there without a hit). A box
/// rising past its cell (a connected block's post) counts only within its own cell. A block forming corners stops it as the
/// corner its neighbours make (the simulation's `collision_in`).
pub fn collision_cell<'r>(
    world: &VoxelWorld,
    registry: &'r BlockRegistry,
    pos: BlockPos,
) -> RayCell<'r> {
    let Some(cell) = world.cell(pos) else {
        return RayCell::Unknown;
    };
    // A mixed cell: its halves fill it (a `half_cell` block's lower half doubled
    // fills the cell, a content rule), so it stops the camera as a whole cell.
    if cell.is_mixed() {
        return RayCell::Full;
    }
    let block = cell.first;
    let collision = game_sim::collision_in(world, registry, block, pos);
    if collision.is_full() {
        RayCell::Full
    } else if collision.is_empty() {
        RayCell::Empty
    } else if let Some(ramp) = collision.ramp() {
        RayCell::Ramp(ramp)
    } else {
        RayCell::Boxes(boxes_of(collision))
    }
}

/// A shape's boxes for a [`RayCell`]: borrowed from the registry's tables, or owned when the
/// shape was computed on read (a branching block, ADR 0034 amendment of 2026-12-21).
fn boxes_of(
    shape: std::borrow::Cow<'_, game_voxel::shape::Shape>,
) -> std::borrow::Cow<'_, [game_voxel::shape::Box16]> {
    match shape {
        std::borrow::Cow::Borrowed(shape) => std::borrow::Cow::Borrowed(shape.boxes()),
        std::borrow::Cow::Owned(shape) => std::borrow::Cow::Owned(shape.boxes().to_vec()),
    }
}

/// What the crosshair can select in `pos` (ADR 0034): its block's selection shape
/// (any block but air, solid or not: a block without collision is selectable; a half-cell
/// block only in its own half). The fluid layer is not read: one aims through a fluid at the
/// block behind (ADR 0047), and a block in a fluid is aimed at as itself.
/// `Unknown` in an unloaded chunk, so the ray stops there. A block forming corners is aimed at
/// as the corner its neighbours make (the resolver's `selection_in`).
pub fn ray_cell<'r>(world: &VoxelWorld, registry: &'r BlockRegistry, pos: BlockPos) -> RayCell<'r> {
    let Some(cell) = world.cell(pos) else {
        return RayCell::Unknown;
    };
    let block = cell.first;
    if block == BlockId::AIR {
        return RayCell::Empty;
    }
    // A mixed cell is hit as its whole cell; the hit point names the part
    // (`game_sim::part_at`, read by the outline and a part's break).
    if cell.is_mixed() {
        return RayCell::Full;
    }
    let selection = game_sim::selection_in(world, registry, block, pos);
    if selection.is_full() {
        RayCell::Full
    } else if selection.is_empty() {
        RayCell::Empty
    } else if let Some(ramp) = selection.ramp() {
        RayCell::Ramp(ramp)
    } else {
        RayCell::Boxes(boxes_of(selection))
    }
}
