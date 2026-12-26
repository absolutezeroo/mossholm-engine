//! Walking up a ramp (ADR 0008, amendment of 2026-12-25): what [`step_up`](super::step_up) is for
//! boxes. A ramp is climbed for as far as the body moves sideways, whatever the height of its
//! steps: the steepest one rises a block in a block.

use std::collections::BTreeMap;

use game_voxel::{Aabb, BlockRegistry, SubBlockPos};

use super::{Axis, Collide, MoveResult, Solids, collect, horizontal_order, hull, sweep_axis};
use crate::VoxelWorld;

/// How much higher or lower a ramp may bring a body that moves by `delta` sideways: the steepest
/// rises as much as one walks along it, and two may meet in a corner.
pub fn grade(delta: SubBlockPos) -> i32 {
    delta.x.abs().saturating_add(delta.z.abs())
}

/// The move of a body stopped on X or Z beside a ramp (`plain`, [`move_aabb`](super::move_aabb)'s
/// result for the move `delta` from `aabb`): made again from the height of each ramp on its way, as
/// much higher as it goes up that ramp, and from each top of a box or a ramp within `step_height` of
/// its feet. The farthest is returned, the lowest of those that go as far; its feet are set down on
/// what is under it, and `hit_y` says whether there is something.
///
/// A ceiling refuses a step but only shortens a climb: the body stops where its head does. With
/// nothing behind a ridge or beside a flank the body is where its fall had brought it, to fall on;
/// `keeps_ground` refuses such a move.
///
/// `None`: nothing brings it farther, or a cell it reads is not loaded (the plain move stands).
pub fn climb(
    world: &VoxelWorld,
    registry: &BlockRegistry,
    aabb: Aabb,
    delta: SubBlockPos,
    plain: &MoveResult,
    step_height: i32,
    keeps_ground: bool,
) -> Option<MoveResult> {
    if !(plain.hit_x || plain.hit_z) {
        return None;
    }
    // Where the fall of this tick has brought it, its sideways move still to make.
    let base = aabb.translated(SubBlockPos::new(0, plain.moved.y, 0));
    let flat = SubBlockPos::new(delta.x, 0, delta.z);
    let slope = grade(delta);
    let swept = hull(&base, &base.translated(flat));
    let steps = step_height - plain.moved.y;
    let most = slope.max(steps);
    let region = Aabb {
        min: SubBlockPos::new(swept.min.x, swept.min.y - slope, swept.min.z),
        max: SubBlockPos::new(swept.max.x, swept.max.y + most, swept.max.z),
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

    // Each height to try, and whether a ramp gives it.
    let feet = base.min.y;
    let mut rises = BTreeMap::new();
    for top in solids.boxes.iter().map(|solid| solid.max.y) {
        if top > feet && (1..=step_height).contains(&(top - aabb.min.y)) {
            rises.insert(top - feet, false);
        }
    }
    for ramp in &solids.ramps {
        let most = steps.max(ramp.uphill(flat));
        let rise = ramp.crest(swept).map(|crest| crest - feet);
        if let Some(rise) = rise.filter(|rise| (1..=most).contains(rise)) {
            rises.insert(rise, true);
        }
    }

    let [first, second] = horizontal_order(delta);
    let mut best = None;
    let mut farthest = sideways(plain.moved);
    for (rise, ramp) in rises {
        let mut result = MoveResult::default();
        let mut current = base;
        let up = SubBlockPos::new(0, rise, 0);
        sweep_axis(&solids, &mut current, Axis::Y, up, &mut result);
        let risen = result.moved.y;
        if result.hit_y && (!ramp || risen == 0) {
            continue;
        }
        let raised = current;
        sweep_axis(&solids, &mut current, first, flat, &mut result);
        let turned = current;
        sweep_axis(&solids, &mut current, second, flat, &mut result);
        if sideways(result.moved) <= farthest {
            continue;
        }
        // Never over a connected block, as for a step.
        let path = [hull(&raised, &turned), hull(&turned, &current)];
        let over_connected = connected.iter().any(|one| {
            one.max.y > feet
                && one.max.y - feet <= risen
                && path.iter().any(|leg| super::beside(one, leg))
        });
        if over_connected {
            continue;
        }
        // One going up is not brought lower than it was.
        let mut landing = MoveResult::default();
        let mut landed = current;
        let below = if delta.y > 0 { 0 } else { slope };
        let down = SubBlockPos::new(0, -(risen + below), 0);
        sweep_axis(&solids, &mut landed, Axis::Y, down, &mut landing);
        if landing.hit_y {
            current = landed;
        } else if ramp && !keeps_ground {
            // Free all the way down.
            current = current.translated(SubBlockPos::new(0, -risen, 0));
        } else {
            continue;
        }
        farthest = sideways(result.moved);
        result.moved.y = current.min.y - aabb.min.y;
        result.hit_y = landing.hit_y;
        result.ramp = true;
        best = Some(result);
    }
    best
}

/// How far a move goes sideways, squared.
fn sideways(moved: SubBlockPos) -> i64 {
    let (x, z) = (i64::from(moved.x), i64::from(moved.z));
    x * x + z * z
}
