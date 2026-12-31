//! What a body touches and what it falls from (ADR 0086): the blocks against it ([`touched`]), those
//! under it as it lands ([`landed_on`]), and how high it was when it began to fall ([`Fall`]).
//!
//! Integers only (INV-05). An unloaded cell touches nothing: the body is frozen there.

use game_voxel::{Aabb, BlockId, BlockRegistry, SubBlockPos};

use super::collision::{collision_in, rising_cells, shape_meets};
use crate::VoxelWorld;

/// Calls `visit` with each block the body `aabb` touches: one whose collision box is against it or
/// under it, and one that collides with nothing and whose cell it is in. A block touched by several
/// of its cells is visited once for each.
pub fn touched(
    world: &VoxelWorld,
    registry: &BlockRegistry,
    aabb: Aabb,
    mut visit: impl FnMut(BlockId),
) {
    let around = Aabb {
        min: SubBlockPos::new(aabb.min.x - 1, aabb.min.y - 1, aabb.min.z - 1),
        max: SubBlockPos::new(aabb.max.x + 1, aabb.max.y + 1, aabb.max.z + 1),
    };
    meets(world, registry, around, Some(aabb), &mut visit);
}

/// Calls `visit` with each block the body `aabb` stands on.
pub fn landed_on(
    world: &VoxelWorld,
    registry: &BlockRegistry,
    aabb: Aabb,
    mut visit: impl FnMut(BlockId),
) {
    let under = Aabb {
        min: SubBlockPos::new(aabb.min.x, aabb.min.y - 1, aabb.min.z),
        max: SubBlockPos::new(aabb.max.x, aabb.min.y, aabb.max.z),
    };
    meets(world, registry, under, None, &mut visit);
}

/// The blocks whose collision box meets `solid`, and those without one whose cell meets `open`.
fn meets(
    world: &VoxelWorld,
    registry: &BlockRegistry,
    solid: Aabb,
    open: Option<Aabb>,
    visit: &mut impl FnMut(BlockId),
) {
    for cell in solid.cells().filter(|cell| cell.is_in_world()) {
        let Some(held) = world.cell(cell) else {
            continue;
        };
        for part in held.parts() {
            let shape = collision_in(world, registry, part, cell);
            let meets = if shape.is_empty() {
                open.is_some_and(|open| Aabb::block(cell).overlaps(open))
            } else {
                shape_meets(&shape, cell, solid)
            };
            if meets {
                visit(part);
            }
        }
    }
    for cell in rising_cells(solid) {
        let Some(held) = world.cell(cell) else {
            continue;
        };
        for part in held.parts() {
            if shape_meets(&collision_in(world, registry, part, cell), cell, solid) {
                visit(part);
            }
        }
    }
}

/// How high a body was when it began to fall.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Fall {
    /// The highest its feet were since they left the ground, or since they last rose.
    from: Option<i32>,
    /// Where the last tick left it.
    last: Option<SubBlockPos>,
}

impl Fall {
    /// Whether it is under way.
    #[must_use]
    pub fn is_on(&self) -> bool {
        self.from.is_some()
    }

    /// A tick that brought the feet from `before` to `feet`. `ends`: what it is in, or how it goes,
    /// ends a fall without harm. How far it fell, in units, when it lands.
    ///
    /// A body put elsewhere (`before` is not where the last tick left it) falls from there, and one that
    /// rises falls from where it gets.
    pub fn step(
        &mut self,
        (before, feet): (SubBlockPos, SubBlockPos),
        on_ground: bool,
        ends: bool,
    ) -> Option<i32> {
        if self.last.replace(feet) != Some(before) {
            self.from = None;
        }
        if ends {
            self.from = None;
            return None;
        }
        if on_ground {
            let fell = self.from.take()?.saturating_sub(feet.y);
            return (fell > 0).then_some(fell);
        }
        self.from = Some(match self.from {
            Some(from) if feet.y <= before.y => from,
            _ => before.y.max(feet.y),
        });
        None
    }
}

#[cfg(test)]
mod tests {
    use game_voxel::SUB_BLOCK_UNITS;

    use super::*;

    const U: i32 = SUB_BLOCK_UNITS;

    /// Runs a body through the heights of `path`, in blocks, on the ground at the end.
    fn fell(path: &[i32]) -> Option<i32> {
        let mut fall = Fall::default();
        let at = |y: &i32| SubBlockPos::new(0, y * U, 0);
        let last = path.len() - 2;
        let mut landed = None;
        for (index, step) in path.windows(2).enumerate() {
            let [before, feet] = step else { unreachable!() };
            let now = fall.step((at(before), at(feet)), index == last, false);
            assert!(now.is_none() || index == last);
            landed = now;
        }
        landed.map(|fell| fell / U)
    }

    #[test]
    fn a_fall_is_measured_from_the_highest_point_to_the_ground() {
        assert_eq!(fell(&[10, 9, 6, 2]), Some(8));
        // A jump first.
        assert_eq!(fell(&[10, 11, 11, 9, 4]), Some(7));
        // Up again half way: only what comes after counts.
        assert_eq!(fell(&[10, 4, 5, 3]), Some(2));
        // On the level, or up a step.
        assert_eq!(fell(&[3, 3]), None);
        assert_eq!(fell(&[3, 4, 4]), None);
    }

    #[test]
    fn a_body_put_elsewhere_or_caught_falls_from_there() {
        let at = |y: i32| SubBlockPos::new(0, y * U, 0);
        let mut fall = Fall::default();
        assert_eq!(fall.step((at(90), at(80)), false, false), None);
        // Put at 20, it falls to 18.
        assert_eq!(fall.step((at(20), at(19)), false, false), None);
        assert_eq!(fall.step((at(19), at(18)), true, false), Some(2 * U));
        // Caught at 10 on its way to 8.
        assert_eq!(fall.step((at(18), at(12)), false, false), None);
        assert_eq!(fall.step((at(12), at(10)), false, true), None);
        assert_eq!(fall.step((at(10), at(9)), false, false), None);
        assert_eq!(fall.step((at(9), at(8)), true, false), Some(2 * U));
        // Landed: nothing is left of it.
        assert_eq!(fall.step((at(8), at(8)), true, false), None);
    }
}
