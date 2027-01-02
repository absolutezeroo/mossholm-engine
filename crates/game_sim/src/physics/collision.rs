//! Axis-by-axis sweep of a box through the voxel world (ADR 0008, Minecraft method).
//!
//! Pure functions, no Bevy: the client prediction and the server run exactly this code.

use game_voxel::{
    Aabb, BlockId, BlockPos, BlockRegistry, SUB_BLOCK_UNITS, SubBlockPos,
    shape::{GRID, MAX_COLLISION_TOP, Shape},
};

use crate::VoxelWorld;

mod climb;
mod incline;

pub use climb::{climb, grade};
use incline::Incline;

/// Which cells stop a box moved by [`move_aabb`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Collide {
    /// Solid blocks and cells outside the world (the normal rule).
    Blocks,
    /// Cells outside the world only: noclip (ADR 0031). Unloaded chunks still freeze the box,
    /// so a noclipping player never outruns generation.
    BorderOnly,
}

/// Outcome of [`move_aabb`].
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct MoveResult {
    /// Displacement actually applied (the requested delta, clamped by the solid blocks).
    pub moved: SubBlockPos,
    /// `true` on an axis where a block stopped the movement (that velocity component must be
    /// zeroed by the caller).
    pub hit_x: bool,
    pub hit_y: bool,
    pub hit_z: bool,
    /// A cell needed for the sweep is in an unloaded chunk: nothing moved, nothing was hit.
    pub frozen: bool,
    /// There is a ramp in the swept region: [`climb`] may bring the body farther, and it may have to
    /// be set down on it.
    pub ramp: bool,
}

/// What may stop a move.
#[derive(Default)]
struct Solids {
    boxes: Vec<Aabb>,
    /// Empty nearly everywhere.
    ramps: Vec<Incline>,
}

/// Moves `aabb` by `delta` through `world`, one axis at a time: Y first, then the horizontal
/// axis with the largest movement (X on a tie), then the other one.
///
/// Every axis is clamped against every solid block of the region swept by the whole move, so
/// nothing can tunnel through a block, whatever the speed. Only the blocked component stops,
/// so the box slides along walls. A box already overlapping a block (e.g. a block placed on it)
/// ignores that block and can walk out of it.
///
/// Each block collides as the boxes of its state's collision shape (ADR 0034: a
/// half-cell block as its half, a passable block not at all, a full cube with the cube's fast
/// path, a ramp as high as it is under the box, [`Incline`]; ids missing from `registry` are full
/// cubes). A box rising past its cell (a connected
/// block, up to [`MAX_COLLISION_TOP`]) is found from the cells just under the swept region,
/// within its reach ([`RISE`]). Cells outside the world (`BlockPos::is_in_world`: the ceiling at
/// `WORLD_MAX_Y`, the floor at `WORLD_MIN_Y`, the horizontal border) are solid too: a wall,
/// since their chunks never exist (ADR 0026 amendment), and so are those past the edge of a land that ends before the
/// world does ([`VoxelWorld::edge`]). If any other cell of the swept region
/// is unknown (chunk not loaded), the box does not move at all (`frozen`): an unloaded chunk
/// is never read as air. With [`Collide::BorderOnly`] (noclip) blocks stop nothing; the border
/// and the freeze stay.
///
/// Cost grows with the swept volume: callers bound `delta` (terminal velocity).
pub fn move_aabb(
    world: &VoxelWorld,
    registry: &BlockRegistry,
    aabb: Aabb,
    delta: SubBlockPos,
    collide: Collide,
) -> MoveResult {
    let swept = Aabb {
        min: SubBlockPos::new(
            aabb.min.x + delta.x.min(0),
            aabb.min.y + delta.y.min(0),
            aabb.min.z + delta.z.min(0),
        ),
        max: SubBlockPos::new(
            aabb.max.x + delta.x.max(0),
            aabb.max.y + delta.y.max(0),
            aabb.max.z + delta.z.max(0),
        ),
    };

    // A box rising from below can only stop a move going down or sideways: straight up, its
    // cells need not even be loaded.
    let reaches_below = delta.y < 0 || delta.x != 0 || delta.z != 0;
    let mut solids = Solids::default();
    if !collect(
        world,
        registry,
        swept,
        reaches_below,
        collide,
        &mut solids,
        None,
    ) {
        return MoveResult {
            frozen: true,
            ..MoveResult::default()
        };
    }

    let mut result = MoveResult {
        ramp: !solids.ramps.is_empty(),
        ..MoveResult::default()
    };
    let mut current = aabb;
    let [first, second] = horizontal_order(delta);
    for axis in [Axis::Y, first, second] {
        sweep_axis(&solids, &mut current, axis, delta, &mut result);
    }
    result
}

/// Y first, then the dominant horizontal axis (Minecraft since 1.14): moving diagonally into a
/// corner keeps the larger component; X on a tie.
fn horizontal_order(delta: SubBlockPos) -> [Axis; 2] {
    if delta.x.abs() >= delta.z.abs() {
        [Axis::X, Axis::Z]
    } else {
        [Axis::Z, Axis::X]
    }
}

/// Collects into `solids` the collision boxes and the ramps of `region`'s cells (cells outside the world as
/// cubes) and, when `reaches_below`, those rising into it from the row under it; with
/// `connected`, the boxes of connected blocks also go there. `false` when a cell is not
/// loaded: nothing may be decided then. `cells()` has a fixed order, so the lists are
/// deterministic (clamping takes a minimum, which does not depend on the order anyway).
fn collect(
    world: &VoxelWorld,
    registry: &BlockRegistry,
    region: Aabb,
    reaches_below: bool,
    collide: Collide,
    solids: &mut Solids,
    mut connected: Option<&mut Vec<Aabb>>,
) -> bool {
    for cell in region.cells() {
        // Outside the world first: its chunks are never loaded, so it would freeze forever.
        if !world.holds(cell) {
            solids.boxes.push(Aabb::block(cell));
            continue;
        }
        match world.block(cell) {
            None => return false,
            Some(block) if collide == Collide::Blocks => {
                push_boxes(
                    world,
                    registry,
                    block,
                    cell,
                    false,
                    solids,
                    connected.as_deref_mut(),
                );
            }
            Some(_) => {}
        }
    }
    if collide == Collide::Blocks && reaches_below {
        for cell in rising_reach(region) {
            match world.block(cell) {
                None => return false,
                Some(block) => {
                    push_boxes(
                        world,
                        registry,
                        block,
                        cell,
                        true,
                        solids,
                        connected.as_deref_mut(),
                    );
                }
            }
        }
    }
    true
}

/// The step-up (ADR 0008 amendment of 2026-12-19) of a walker whose move `delta` from `aabb`
/// was stopped on X or Z (`plain`, [`move_aabb`]'s result): the move rerun from each top of a
/// collision box between the feet (excluded) and `step_height` above them, lowest first, with
/// the same sweep (Y, then the dominant horizontal axis, then the other). The first that goes
/// strictly farther horizontally than `plain` is returned, its feet exactly on that top
/// (`moved.y`); a candidate is refused when a ceiling shortens its rise, when nothing supports
/// its feet at the end, or when it passes over a connected or branching block (neither is
/// ever a step).
/// `None`: no step, or a cell the step reads is not loaded (the plain move stands: unknown is
/// never air). Integers only; candidates in a fixed order. Beside a ramp, [`climb`] is asked
/// instead.
pub fn step_up(
    world: &VoxelWorld,
    registry: &BlockRegistry,
    aabb: Aabb,
    delta: SubBlockPos,
    plain: &MoveResult,
    step_height: i32,
) -> Option<MoveResult> {
    if step_height <= 0 || !(plain.hit_x || plain.hit_z) {
        return None;
    }
    let feet = aabb.min.y;
    // The horizontal move's region, from the feet up to the head raised by a step.
    let region = Aabb {
        min: SubBlockPos::new(
            aabb.min.x + delta.x.min(0),
            feet,
            aabb.min.z + delta.z.min(0),
        ),
        max: SubBlockPos::new(
            aabb.max.x + delta.x.max(0),
            aabb.max.y + step_height,
            aabb.max.z + delta.z.max(0),
        ),
    };
    let mut solids = Solids::default();
    let mut connected = Vec::new();
    if !collect(
        world,
        registry,
        region,
        true,
        Collide::Blocks,
        &mut solids,
        Some(&mut connected),
    ) {
        return None;
    }
    let mut rises: Vec<i32> = solids
        .boxes
        .iter()
        .map(|solid| solid.max.y - feet)
        .filter(|rise| (1..=step_height).contains(rise))
        .collect();
    rises.sort_unstable();
    rises.dedup();
    let horizontal = |moved: SubBlockPos| {
        i64::from(moved.x) * i64::from(moved.x) + i64::from(moved.z) * i64::from(moved.z)
    };
    let [first, second] = horizontal_order(delta);
    let flat = SubBlockPos::new(delta.x, 0, delta.z);
    for rise in rises {
        let mut result = MoveResult::default();
        let mut current = aabb;
        sweep_axis(
            &solids,
            &mut current,
            Axis::Y,
            SubBlockPos::new(0, rise, 0),
            &mut result,
        );
        // A ceiling, then nothing under the feet: for a rise a ceiling shortens to more than
        // nothing, each is also caught by the other (and by the lowest-first order, which
        // tries an obstacle's own top before any higher one), so no test breaks with only one
        // of them; a rise shortened to nothing (a ceiling touching the head) is the ceiling
        // check's alone. Both kept, as the rule the amendment states.
        if result.hit_y {
            continue;
        }
        let raised = current;
        sweep_axis(&solids, &mut current, first, flat, &mut result);
        let turned = current;
        sweep_axis(&solids, &mut current, second, flat, &mut result);
        if horizontal(result.moved) <= horizontal(plain.moved) {
            continue;
        }
        // Over a connected block: never (the owner's choice of 2026-12-19). Read on the two
        // legs the box really swept, never the whole region (review of S1: a connected block in the
        // corner the move never crosses refused a step).
        let path = [hull(&raised, &turned), hull(&turned, &current)];
        let over_connected = connected.iter().any(|one| {
            one.max.y > feet && one.max.y - feet <= rise && path.iter().any(|leg| beside(one, leg))
        });
        if over_connected {
            continue;
        }
        let supported = solids
            .boxes
            .iter()
            .any(|one| one.max.y == current.min.y && beside(one, &current));
        if supported {
            return Some(result);
        }
    }
    None
}

/// Whether one of two boxes is over some of the other.
fn beside(a: &Aabb, b: &Aabb) -> bool {
    a.min.x < b.max.x && b.min.x < a.max.x && a.min.z < b.max.z && b.min.z < a.max.z
}

/// The hull of two boxes: what a box moving straight from one to the other sweeps.
fn hull(a: &Aabb, b: &Aabb) -> Aabb {
    Aabb {
        min: SubBlockPos::new(
            a.min.x.min(b.min.x),
            a.min.y.min(b.min.y),
            a.min.z.min(b.min.z),
        ),
        max: SubBlockPos::new(
            a.max.x.max(b.max.x),
            a.max.y.max(b.max.y),
            a.max.z.max(b.max.z),
        ),
    }
}

/// Whether `aabb` overlaps a block's collision box (strictly), a cell outside the world or an
/// unloaded one (read as occupied: unknown is never air); a box rising from the cell under it
/// counts. Used by noclip's "stay inside" rule (ADR 0031) and by a posture that needs
/// more room (ADR 0055).
pub fn overlaps_solid(world: &VoxelWorld, registry: &BlockRegistry, aabb: Aabb) -> bool {
    aabb.cells().any(|cell| {
        !world.holds(cell)
            || world
                .block(cell)
                .is_none_or(|block| block_collides(world, registry, block, cell, aabb))
    }) || rising_reach(aabb).any(|cell| {
        world
            .block(cell)
            .is_none_or(|block| block_collides(world, registry, block, cell, aabb))
    })
}

/// Whether `block` in `cell` has a collision box strictly overlapping `aabb` (a box rising past
/// the cell included): the one rule every "is this box free" check uses. A cell
/// under `aabb` matters only through a rising box: check the cells of [`rising_cells`] too.
#[must_use]
pub fn block_collides(
    world: &VoxelWorld,
    registry: &BlockRegistry,
    block: BlockId,
    cell: BlockPos,
    aabb: Aabb,
) -> bool {
    // No allocation: called per cell, every tick for a noclipper and per candidate height.
    // A mixed cell collides with both its parts' boxes.
    std::iter::once(block)
        .chain(world.second(cell))
        .any(|part| shape_meets(&collision_in(world, registry, part, cell), cell, aabb))
}

/// Whether something of `shape`, in `cell`, overlaps `aabb` strictly.
#[must_use]
pub fn shape_meets(shape: &Shape, cell: BlockPos, aabb: Aabb) -> bool {
    if shape.is_full() {
        return Aabb::block(cell).overlaps(aabb);
    }
    if let Some(ramp) = shape.ramp() {
        return Incline::new(ramp, ramp.hull().aabb_in(cell)).holds(aabb);
    }
    let mut boxes = shape.boxes().iter();
    boxes.any(|one| one.aabb_in(cell).overlaps(aabb))
}

/// The collision shape of `block` in `cell`: the corner it forms with its front and back
/// neighbours when it forms corners (ADR 0034: derived when read, as the client
/// reads it; an unloaded neighbour counts as none), else its own. One lookup for a block
/// forming none.
#[must_use]
pub fn collision_in<'r>(
    world: &VoxelWorld,
    registry: &'r BlockRegistry,
    block: BlockId,
    cell: BlockPos,
) -> std::borrow::Cow<'r, Shape> {
    if !registry.derives_from_neighbours(block) {
        return std::borrow::Cow::Borrowed(registry.collision(block));
    }
    let variant = registry.variant_at(block, |face| world.cell(face.neighbor(cell)));
    registry.collision_at(block, variant)
}

/// The cells under `region` whose box rising past their cell may reach into it (see
/// [`block_collides`]); inside the world only.
pub fn rising_cells(region: Aabb) -> impl Iterator<Item = BlockPos> {
    rising_reach(region)
}

/// How far a collision box may rise into the cell above its own, in simulation units: half a
/// block ([`MAX_COLLISION_TOP`] is 24 sixteenths, a sixteenth is 256 units).
pub const RISE: i32 = (MAX_COLLISION_TOP as i32 - GRID as i32) * (SUB_BLOCK_UNITS / GRID as i32);

/// The cells under `region` whose boxes rising past their cell may reach it: those of the row
/// just below, when `region` starts within [`RISE`] of that row's top; inside the world only
/// (outside, the border is a plain cube). None when `region` starts higher in its cell.
fn rising_reach(region: Aabb) -> impl Iterator<Item = BlockPos> {
    let probe = Aabb {
        min: SubBlockPos::new(region.min.x, region.min.y - RISE, region.min.z),
        max: SubBlockPos::new(region.max.x, region.min.y, region.max.z),
    };
    let first_row = region.min.block().y;
    probe
        .cells()
        .filter(move |cell| cell.y < first_row && cell.is_in_world())
}

/// Pushes the collision boxes of `block` in `cell` (simulation units) onto `out`, or its ramp: the cell for
/// a full cube, nothing without collision, only the boxes rising past the cell when
/// `rising_only`.
fn push_boxes(
    world: &VoxelWorld,
    registry: &BlockRegistry,
    block: BlockId,
    cell: BlockPos,
    rising_only: bool,
    out: &mut Solids,
    mut connected: Option<&mut Vec<Aabb>>,
) {
    // A mixed cell: both its parts' boxes.
    for part in std::iter::once(block).chain(world.second(cell)) {
        let shape = collision_in(world, registry, part, cell);
        if shape.is_full() {
            if !rising_only {
                out.boxes.push(Aabb::block(cell));
            }
            continue;
        }
        if let Some(ramp) = shape.ramp() {
            // Never past its cell.
            if !rising_only {
                let hull = ramp.hull().aabb_in(cell);
                out.ramps.push(Incline::new(ramp, hull));
            }
            continue;
        }
        let boxes = shape
            .boxes()
            .iter()
            .filter(|one| !rising_only || one.max[1] > GRID)
            .map(|one| one.aabb_in(cell));
        match connected.as_deref_mut() {
            // Never a step (ADR 0034 amendments): a connected block, a branching one.
            Some(list) if registry.connects_shapes(part) || registry.branch(part).is_some() => {
                for one in boxes {
                    out.boxes.push(one);
                    list.push(one);
                }
            }
            _ => out.boxes.extend(boxes),
        }
    }
}

/// Moves `current` along `axis` by `delta`'s component on it, clamped by `solids`, and
/// records the move in `result`: the distance moved, and whether a block stopped it.
fn sweep_axis(
    solids: &Solids,
    current: &mut Aabb,
    axis: Axis,
    delta: SubBlockPos,
    result: &mut MoveResult,
) {
    let wanted = axis.of(delta);
    let past_boxes = clamp_axis(&solids.boxes, *current, axis, wanted);
    let ramps = solids.ramps.iter();
    let moved = ramps.fold(past_boxes, |d, ramp| ramp.clamp(*current, axis, d));
    *current = current.translated(axis.vector(moved));
    let (component, hit) = match axis {
        Axis::X => (&mut result.moved.x, &mut result.hit_x),
        Axis::Y => (&mut result.moved.y, &mut result.hit_y),
        Axis::Z => (&mut result.moved.z, &mut result.hit_z),
    };
    *component = moved;
    *hit = moved != wanted;
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Axis {
    X,
    Y,
    Z,
}

impl Axis {
    /// The component of `v` on this axis.
    fn of(self, v: SubBlockPos) -> i32 {
        match self {
            Self::X => v.x,
            Self::Y => v.y,
            Self::Z => v.z,
        }
    }

    /// The vector of length `d` along this axis.
    fn vector(self, d: i32) -> SubBlockPos {
        match self {
            Self::X => SubBlockPos::new(d, 0, 0),
            Self::Y => SubBlockPos::new(0, d, 0),
            Self::Z => SubBlockPos::new(0, 0, d),
        }
    }
}

/// `(min, max)` of `b` on `axis`.
fn span(b: Aabb, axis: Axis) -> (i32, i32) {
    match axis {
        Axis::X => (b.min.x, b.max.x),
        Axis::Y => (b.min.y, b.max.y),
        Axis::Z => (b.min.z, b.max.z),
    }
}

/// Shortens `d` (movement of `moving` along `axis`) so that `moving` does not enter any of
/// `solids`. Only blocks that strictly overlap `moving` on the two other axes can block it.
fn clamp_axis(solids: &[Aabb], moving: Aabb, axis: Axis, mut d: i32) -> i32 {
    let others: [Axis; 2] = match axis {
        Axis::X => [Axis::Y, Axis::Z],
        Axis::Y => [Axis::X, Axis::Z],
        Axis::Z => [Axis::X, Axis::Y],
    };
    for &solid in solids {
        let overlaps_others = others.iter().all(|&o| {
            let (a_min, a_max) = span(moving, o);
            let (b_min, b_max) = span(solid, o);
            a_min < b_max && b_min < a_max
        });
        if !overlaps_others {
            continue;
        }
        let (m_min, m_max) = span(moving, axis);
        let (s_min, s_max) = span(solid, axis);
        if d > 0 && m_max <= s_min {
            d = d.min(s_min - m_max);
        } else if d < 0 && m_min >= s_max {
            d = d.max(s_max - m_min);
        }
    }
    d
}

#[cfg(test)]
mod tests;
