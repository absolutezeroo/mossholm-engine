//! What a creature sees of the way before it: open, to be jumped, or shut. It looks no farther than a few of
//! its steps, with its own box: no path is worked out.

use std::collections::BTreeSet;

use game_content::creatures::Pace;
use game_sim::{
    BodyMotion, Collide, Modes, PlayerState, VoxelWorld, cos_q16, fluid_contact, move_aabb, sin_q16,
};
use game_voxel::registry::BlockType;
use game_voxel::{BlockFlags, BlockId, BlockPos, BlockRegistry, SUB_BLOCK_UNITS, SubBlockPos};

use super::mind::{LOOKS_EVERY, pace_of};

/// How far under its feet the floor a body stands on is looked for, in units: under a thin cover too.
const UNDER_FEET: i32 = SUB_BLOCK_UNITS / 8;
/// How many jumps deep a drop may be that it goes down.
const JUMPS_DOWN: i32 = 2;

/// How much of it is in a fluid.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Wet {
    Dry,
    /// It has its feet on the floor.
    Wades,
    Swims,
}

/// The way before it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Way {
    Open,
    /// Over something it does not step onto.
    Jump,
    /// Something stands there, a fluid it is not in, a drop, or what is not loaded.
    Shut,
}

/// The world as a mind reads it, and the body it has.
#[derive(Clone, Copy)]
pub(super) struct Around<'a> {
    pub world: &'a VoxelWorld,
    pub blocks: &'a BlockRegistry,
    /// As it is held.
    pub body: &'a BodyMotion,
}

impl Around<'_> {
    /// `None` beside a chunk that is not loaded.
    pub fn wet(&self, feet: SubBlockPos) -> Option<Wet> {
        let contact = fluid_contact(self.world, self.blocks, self.body.aabb(feet))?;
        Some(match contact {
            None => Wet::Dry,
            Some(contact) if contact.height <= self.body.swim.wade_depth => Wet::Wades,
            Some(_) => Wet::Swims,
        })
    }

    /// Whether a body whose feet are at `feet` stands on, or in, a block of one of `kinds`.
    pub fn stands_on(&self, feet: SubBlockPos, kinds: &BTreeSet<BlockType>) -> bool {
        let under = SubBlockPos {
            y: feet.y.saturating_sub(UNDER_FEET),
            ..feet
        };
        [feet, under]
            .into_iter()
            .any(|at| self.is_of(at.block(), kinds).is_some())
    }

    /// The block of `kinds` at `at`, if it is one.
    fn is_of(&self, at: BlockPos, kinds: &BTreeSet<BlockType>) -> Option<BlockId> {
        let cell = self.world.cell(at)?;
        [cell.first, cell.second].into_iter().find(|&id| {
            id != BlockId::AIR
                && (self.blocks.block_type(id)).is_some_and(|kind| kinds.contains(&kind))
        })
    }

    /// Where a body's feet would be on, or in, a block of `kinds` in the column of `near`, `aside` blocks up and
    /// down at most, the nearest first: the middle of its cell.
    pub fn floor_of(
        &self,
        near: BlockPos,
        kinds: &BTreeSet<BlockType>,
        aside: i32,
    ) -> Option<SubBlockPos> {
        // The floor itself is under the feet.
        (0..=2 * aside).find_map(|step| {
            let by = if step % 2 == 0 {
                step / 2
            } else {
                -(step / 2 + 1)
            };
            let at = BlockPos::new(near.x, near.y.checked_add(by)?.checked_sub(1)?, near.z);
            let block = self.is_of(at, kinds)?;
            let solid = |id| self.blocks.is(id, BlockFlags::SOLID);
            let feet = if solid(block) {
                BlockPos::new(at.x, at.y + 1, at.z)
            } else {
                at
            };
            // One under another is no floor.
            let over = self.world.cell(feet)?;
            if solid(over.first) || solid(over.second) || !feet.is_in_world() {
                return None;
            }
            let corner = SubBlockPos::from_block(feet);
            let half = SUB_BLOCK_UNITS / 2;
            Some(SubBlockPos::new(corner.x + half, corner.y, corner.z + half))
        })
    }

    /// The way towards `yaw` of a body in `state` that goes at `pace`. One that swims finds every way open:
    /// it comes out where it can.
    pub fn way(&self, state: &PlayerState, yaw: u16, pace: Pace, wet: Wet) -> Way {
        if wet == Wet::Swims {
            return Way::Open;
        }
        // Until it looks again, and as long after; and never less than half a block before its box.
        let ticks = i32::try_from(2 * LOOKS_EVERY).unwrap_or(i32::MAX);
        let far = (pace_of(self.body, pace).saturating_mul(ticks))
            .clamp(SUB_BLOCK_UNITS / 2, 4 * SUB_BLOCK_UNITS);
        let to = ahead(yaw, far.saturating_add(self.body.half_width));
        let stepped = [0, self.body.walk.step_height];
        let (end, way) =
            if let Some(end) = stepped.iter().find_map(|&up| self.over(state.pos, up, to)) {
                (end, Way::Open)
            } else if self.body.can.has(Modes::JUMP)
                && let Some(end) = self.over(state.pos, self.jump_height(), to)
            {
                (end, Way::Jump)
            } else {
                return Way::Shut;
            };
        if self.stands_after(end, wet) {
            way
        } else {
            Way::Shut
        }
    }

    /// Where its feet are once it went `up`, then by `to` with nothing in its way.
    fn over(&self, feet: SubBlockPos, up: i32, (x, z): (i32, i32)) -> Option<SubBlockPos> {
        let raised = if up == 0 {
            feet
        } else {
            self.moved(feet, SubBlockPos::new(0, up, 0))?
        };
        self.moved(raised, SubBlockPos::new(x, 0, z))
    }

    /// `feet` moved by `by`; `None` when something stops it on its way.
    fn moved(&self, feet: SubBlockPos, by: SubBlockPos) -> Option<SubBlockPos> {
        let aabb = self.body.aabb(feet);
        let went = move_aabb(self.world, self.blocks, aabb, by, Collide::Blocks);
        let stopped = went.frozen || went.hit_x || went.hit_y || went.hit_z;
        (!stopped).then(|| plus(feet, by))
    }

    /// Whether it finds a floor under `feet`, no deeper than it goes down, and no fluid it is not in.
    fn stands_after(&self, feet: SubBlockPos, wet: Wet) -> bool {
        let deep = JUMPS_DOWN * self.jump_height() + SUB_BLOCK_UNITS;
        let down = SubBlockPos::new(0, -deep, 0);
        let aabb = self.body.aabb(feet);
        let went = move_aabb(self.world, self.blocks, aabb, down, Collide::Blocks);
        if went.frozen || !went.hit_y {
            return false;
        }
        match self.wet(plus(feet, went.moved)) {
            None => false,
            Some(Wet::Dry) => true,
            Some(Wet::Wades | Wet::Swims) => wet != Wet::Dry,
        }
    }

    /// How high it jumps from ordinary ground, about: two blocks at most, which bounds what is read.
    fn jump_height(&self) -> i32 {
        let up = i64::from(self.body.jump.velocity.max(0));
        let height = up * up / (2 * i64::from(self.body.fall.gravity.max(1)));
        i32::try_from(height).map_or(2 * SUB_BLOCK_UNITS, |height| {
            height.min(2 * SUB_BLOCK_UNITS)
        })
    }
}

fn plus(at: SubBlockPos, by: SubBlockPos) -> SubBlockPos {
    SubBlockPos {
        x: at.x.saturating_add(by.x),
        y: at.y.saturating_add(by.y),
        z: at.z.saturating_add(by.z),
    }
}

/// The way `(x, z)` that `far` units towards `yaw` is, as the simulation goes FORWARD.
pub(super) fn ahead(yaw: u16, far: i32) -> (i32, i32) {
    // 1.0 in Q16 at most: no more than `far`.
    let part = |of: i32| (-(i64::from(of) * i64::from(far)) >> 16) as i32;
    (part(sin_q16(yaw)), part(cos_q16(yaw)))
}

/// The heading that goes the way `(x, z)`.
pub(super) fn yaw_to(x: i32, z: i32) -> u16 {
    let turn = (-x as f32).atan2(-z as f32) / std::f32::consts::TAU;
    // From -0.5 to 0.5 of a turn: the low 16 bits are the heading.
    (turn * 65_536.0).round() as i32 as u16
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_heading_goes_where_it_was_asked_to() {
        for (x, z) in [(0, -9), (0, 9), (9, 0), (-9, 0), (5, 7), (-3, 8), (-6, -2)] {
            let (x, z) = (x * SUB_BLOCK_UNITS, z * SUB_BLOCK_UNITS);
            let far = (x as f32).hypot(z as f32) as i32;
            let (to_x, to_z) = ahead(yaw_to(x, z), far);
            let off = (to_x - x).abs().max((to_z - z).abs());
            assert!(off < SUB_BLOCK_UNITS / 32, "{x} {z}: {to_x} {to_z}");
        }
        assert_eq!(yaw_to(0, -1), 0);
        // A quarter turn faces -X.
        assert_eq!(yaw_to(-1, 0), 1 << 14);
    }
}
