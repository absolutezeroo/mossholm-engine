//! What a creature sees of the way before it: open, to be jumped, or shut. It looks no farther than a few of
//! its steps, with its own box. What goes round a wall is a search ([`super::paths`]), of the same steps.

use std::collections::BTreeSet;

use game_content::creatures::{Between, FluidWays, Pace};
use game_sim::{
    BodyMotion, Collide, Modes, PlayerState, VoxelWorld, cos_q16, fluid_contact, move_aabb,
    overlaps_solid, sin_q16, touched,
};
use game_voxel::registry::BlockType;
use game_voxel::{
    Aabb, BlockFlags, BlockId, BlockPos, BlockRegistry, SUB_BLOCK_UNITS, SubBlockPos,
};

use super::mind::{LOOKS_EVERY, pace_of};
use super::senses::turned_from;

/// How far under its feet the floor a body stands on is looked for, in units: under a thin cover too.
const UNDER_FEET: i32 = SUB_BLOCK_UNITS / 8;
/// How many jumps deep a drop may be that it goes down, unless its file says how deep.
const JUMPS_DOWN: i32 = 2;
/// How far up and down a fluid is followed to its surface and its bottom, in blocks.
const FLUID_DEEP: i32 = 64;
/// How far under its surface the feet are of one that goes into a fluid, in units.
const INTO: i32 = SUB_BLOCK_UNITS / 2;
/// How far down the floor under it is looked for at a time, in units.
const DOWN_BY: i32 = 2 * SUB_BLOCK_UNITS;
/// How far apart the depths are at which it is looked whether it floats, in units.
const FLOATS_BY: i32 = SUB_BLOCK_UNITS / 4;

/// How far from its sides what stands against a body is looked for, in units: it stops in the middle of a cell, about.
const AGAINST: i32 = SUB_BLOCK_UNITS * 5 / 8;
/// How far aside of the way it is turned to that is, in degrees.
const AHEAD: f32 = 60.0;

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
    /// Where its feet come to be.
    Open(SubBlockPos),
    /// Over something it does not step onto.
    Jump(SubBlockPos),
    /// Into a fluid where it swims: only on a way to somewhere.
    Into(SubBlockPos),
    /// Something stands there, or it is not loaded.
    Wall,
    /// Nothing does, and it does not go there: a drop, a fluid, what hurts.
    Shut,
}

/// Why a place is not reached.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Stop {
    Wall,
    Ground,
}

/// Where a body comes to be.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Reached {
    pub feet: SubBlockPos,
    pub wet: Wet,
    pub jumps: bool,
}

/// What a creature makes of a place it may stand on.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Liking {
    Likes,
    Goes,
    Avoids,
}

/// What a kind of creature makes of the ground (`ways` of its file).
#[derive(Clone, PartialEq, Debug, Default)]
pub(crate) struct Ground {
    /// The blocks and the fluids that hurt who is on or in them: it goes over none.
    pub hurts: BTreeSet<BlockId>,
    /// The fluids it has no breath in, once its eyes are under them.
    pub airless: BTreeSet<BlockId>,
    pub never: BTreeSet<BlockType>,
    pub avoids: BTreeSet<BlockType>,
    pub likes: BTreeSet<BlockType>,
    pub fluids: FluidWays,
    /// How deep it goes down at once, in units.
    pub drops: Option<i32>,
    /// How high it flies, in blocks.
    pub flies: Option<Between>,
    /// How deep it swims, in blocks.
    pub deep: Option<Between>,
    /// It looks for no way round.
    pub straight: bool,
}

/// The world as a mind reads it, and the body it has.
#[derive(Clone, Copy)]
pub(super) struct Around<'a> {
    pub world: &'a VoxelWorld,
    pub blocks: &'a BlockRegistry,
    /// As it is held.
    pub body: &'a BodyMotion,
    pub ground: &'a Ground,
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
        [feet, under(feet)]
            .into_iter()
            .any(|at| self.is_of(at.block(), kinds).is_some())
    }

    /// Whether one that lives in the fluids, `wet` where it is, has yet to go into the one at `at`: on its bank it may be right
    /// over it, and is not there.
    pub fn is_out_of(&self, at: SubBlockPos, wet: Wet) -> bool {
        wet == Wet::Dry && self.lives_in(Wet::Swims) && self.fluid_in(at.block()).is_some()
    }

    /// The heading from `feet` to the middle of a block or a fluid of one of `kinds` in one of the four cells beside, or
    /// just under them, as a bank is over what it holds; `None` when none is, or when it stands on one of them.
    pub fn beside(&self, feet: SubBlockPos, kinds: &BTreeSet<BlockType>) -> Option<u16> {
        if self.stands_on(feet, kinds) {
            return None;
        }
        let at = feet.block();
        [0, -1].into_iter().find_map(|down| {
            [(0, -1), (1, 0), (0, 1), (-1, 0)]
                .into_iter()
                .find_map(|(x, z)| {
                    let cell = BlockPos::new(
                        at.x.checked_add(x)?,
                        at.y.checked_add(down)?,
                        at.z.checked_add(z)?,
                    );
                    let is_there = self.is_of(cell, kinds).is_some();
                    let (corner, half) = (SubBlockPos::from_block(cell), SUB_BLOCK_UNITS / 2);
                    is_there.then(|| yaw_to(corner.x + half - feet.x, corner.z + half - feet.z))
                })
        })
    }

    /// The block, or the fluid, of `kinds` at `at`, if it is one.
    pub fn is_of(&self, at: BlockPos, kinds: &BTreeSet<BlockType>) -> Option<BlockId> {
        let cell = self.world.cell(at)?;
        let there = [cell.first, cell.second].into_iter();
        there.chain(self.fluid_in(at)).find(|&id| {
            id != BlockId::AIR
                && (self.blocks.block_type(id)).is_some_and(|kind| kinds.contains(&kind))
        })
    }

    /// The cells of the blocks of `kinds` that stand against its body, or that it stands in, where its feet are at `feet`, each with its block: those
    /// the most straight ahead of `yaw` first, then the lowest. With `in_way`, only those that keep it from going on towards them.
    pub fn against(
        &self,
        feet: SubBlockPos,
        yaw: u16,
        kinds: &BTreeSet<BlockType>,
        in_way: bool,
    ) -> Vec<(BlockPos, BlockId)> {
        let Aabb { min, max } = self.body.aabb(feet);
        let low = SubBlockPos::new(
            min.x.saturating_sub(AGAINST),
            feet.y,
            min.z.saturating_sub(AGAINST),
        )
        .block();
        let high = SubBlockPos::new(
            max.x.saturating_add(AGAINST),
            max.y - 1,
            max.z.saturating_add(AGAINST),
        )
        .block();
        let middle = |cell: BlockPos| {
            let (corner, half) = (SubBlockPos::from_block(cell), SUB_BLOCK_UNITS / 2);
            SubBlockPos::new(corner.x + half, feet.y, corner.z + half)
        };
        // Until its front is at the far side of the cell, where what shuts it may stand, and no farther. In its own, as it is turned.
        let goes_through = |to: SubBlockPos, here: bool| {
            let (x, z) = if here {
                ahead(yaw, SUB_BLOCK_UNITS)
            } else {
                (to.x - feet.x, to.z - feet.z)
            };
            let far = |to: i32, from: i32, way: i32| {
                let left = (to - from) * way.signum() + SUB_BLOCK_UNITS / 2 - self.body.half_width;
                left.max(0) * way.signum()
            };
            let by = if x.abs() > z.abs() {
                SubBlockPos::new(far(to.x, feet.x, x), 0, 0)
            } else {
                SubBlockPos::new(0, 0, far(to.z, feet.z, z))
            };
            self.moved(feet, by).is_some()
        };
        let own = feet.block();
        let cells = (low.y..=high.y).flat_map(|y| {
            (low.x..=high.x)
                .flat_map(move |x| (low.z..=high.z).map(move |z| BlockPos::new(x, y, z)))
        });
        let mut found: Vec<(f32, (BlockPos, BlockId))> = cells
            .filter_map(|cell| Some((cell, self.is_of(cell, kinds)?)))
            .filter_map(|(cell, block)| {
                let to = middle(cell);
                let here = (cell.x, cell.z) == (own.x, own.z);
                let off = if here {
                    0.0
                } else {
                    turned_from((feet, yaw), to)
                };
                (off <= AHEAD && !(in_way && goes_through(to, here)))
                    .then_some((off, (cell, block)))
            })
            .collect();
        found.sort_by(|(off, (one, _)), (other_off, (other, _))| {
            (off.total_cmp(other_off)).then((one.y, one.x, one.z).cmp(&(other.y, other.x, other.z)))
        });
        found.into_iter().map(|(_, there)| there).collect()
    }

    /// The fluid at `at`, if there is one.
    fn fluid_in(&self, at: BlockPos) -> Option<BlockId> {
        (self.world.fluid(at)).filter(|&id| self.blocks.fluid(id).is_some())
    }

    /// How high the fluid stands whose highest cell is `at`, in units.
    fn surface_in(&self, at: BlockPos) -> Option<i32> {
        let fluid = self.blocks.fluid(self.fluid_in(at)?)?;
        let deep = i32::from(fluid.surface()) * SUB_BLOCK_UNITS / 16;
        Some(SubBlockPos::from_block(at).y.saturating_add(deep))
    }

    /// The cell farthest from `at` that a fluid goes on to, `way` being 1 up and -1 down; `None` when it goes on too far.
    fn fluid_ends(&self, at: BlockPos, way: i32) -> Option<BlockPos> {
        let cell = |by: i32| BlockPos::new(at.x, at.y.saturating_add(by * way), at.z);
        (0..FLUID_DEEP)
            .find(|&by| self.fluid_in(cell(by + 1)).is_none())
            .map(cell)
    }

    /// How high the surface is of the fluid that a body is in whose feet are at `feet`, in units; `None` out of any, or too
    /// deep under it.
    pub fn surface_over(&self, feet: SubBlockPos) -> Option<i32> {
        let at = feet.block();
        let over = BlockPos::new(at.x, at.y.saturating_add(1), at.z);
        let from = [at, over]
            .into_iter()
            .find(|&at| self.fluid_in(at).is_some())?;
        self.surface_in(self.fluid_ends(from, 1)?)
    }

    /// The bottom and the surface of the fluid the nearest to `near` in its column, `aside` blocks up and down at most, both in
    /// units: of one of `kinds`, or any without them.
    pub fn fluid_near(
        &self,
        near: BlockPos,
        kinds: Option<&BTreeSet<BlockType>>,
        aside: i32,
    ) -> Option<(i32, i32)> {
        let is_wanted = |id: BlockId| {
            kinds.is_none_or(|kinds| {
                (self.blocks.block_type(id)).is_some_and(|kind| kinds.contains(&kind))
            })
        };
        let at = (0..=2 * aside).find_map(|step| {
            let by = if step % 2 == 0 {
                -step / 2
            } else {
                step / 2 + 1
            };
            let at = BlockPos::new(near.x, near.y.checked_add(by)?, near.z);
            (at.is_in_world() && self.fluid_in(at).is_some_and(is_wanted)).then_some(at)
        })?;
        let bottom = self.fluid_ends(at, -1).unwrap_or(at);
        let surface = self.surface_in(self.fluid_ends(at, 1)?)?;
        Some((SubBlockPos::from_block(bottom).y, surface))
    }

    /// Whether its body is free where its feet are at `feet`.
    pub fn has_room(&self, feet: SubBlockPos) -> bool {
        !overlaps_solid(self.world, self.blocks, self.body.aabb(feet))
    }

    /// Whether one of its kind may come into the world at `feet`, for what is under them and what hurts there: the place may
    /// be too small for it, or wet.
    pub fn may_come_to(&self, feet: SubBlockPos) -> bool {
        // What is not loaded stops a body too: it is no floor.
        self.world.cell(under(feet).block()).is_some()
            && !self.hurts(feet)
            && !self.stands_on(feet, &self.ground.never)
    }

    /// Whether a body whose feet are at `feet` is in a fluid of one of `kinds`.
    pub fn stands_in(&self, feet: SubBlockPos, kinds: &BTreeSet<BlockType>) -> bool {
        (self.fluid_in(feet.block()))
            .and_then(|id| self.blocks.block_type(id))
            .is_some_and(|kind| kinds.contains(&kind))
    }

    /// Whether it is at home where it is so: in a fluid, for one that lives there.
    pub fn lives_in(&self, wet: Wet) -> bool {
        wet != Wet::Dry && self.ground.fluids == FluidWays::Lives
    }

    /// The solid block at `at`, if one is.
    pub fn solid_at(&self, at: BlockPos) -> Option<BlockId> {
        let cell = self.world.cell(at)?;
        [cell.first, cell.second]
            .into_iter()
            .find(|&id| self.blocks.is(id, BlockFlags::SOLID))
    }

    /// Where a body's feet would be on, or in, a block of `kinds`, or on any solid one without them, in the column
    /// of `near`, `aside` blocks up and down at most, the nearest first: the middle of its cell. In a fluid, a little under its
    /// surface.
    pub fn floor_of(
        &self,
        near: BlockPos,
        kinds: Option<&BTreeSet<BlockType>>,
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
            let block = kinds.map_or_else(|| self.solid_at(at), |kinds| self.is_of(at, kinds))?;
            let solid = |id| self.blocks.is(id, BlockFlags::SOLID);
            let feet = if solid(block) {
                BlockPos::new(at.x, at.y + 1, at.z)
            } else {
                at
            };
            // One under another is no floor.
            let over = self.world.cell(feet)?;
            if solid(over.first) || solid(over.second) || !self.world.holds(feet) {
                return None;
            }
            let corner = SubBlockPos::from_block(feet);
            let half = SUB_BLOCK_UNITS / 2;
            let y = if self.fluid_in(at) == Some(block) {
                self.surface_in(self.fluid_ends(at, 1)?)? - INTO
            } else {
                corner.y
            };
            Some(SubBlockPos::new(corner.x + half, y, corner.z + half))
        })
    }

    /// The way towards `yaw` of a body in `state` that goes at `pace`, to a place `far` units away. One that swims
    /// finds every way open: it comes out where it can.
    pub fn way(&self, state: &PlayerState, yaw: u16, (pace, far): (Pace, i32), wet: Wet) -> Way {
        if wet == Wet::Swims {
            return Way::Open(state.pos);
        }
        // Until it looks again, and as long after; and never less than half a block before its box.
        let ticks = i32::try_from(2 * LOOKS_EVERY).unwrap_or(i32::MAX);
        let sees = (pace_of(self.body, pace).saturating_mul(ticks))
            .clamp(SUB_BLOCK_UNITS / 2, 4 * SUB_BLOCK_UNITS)
            .saturating_add(self.body.half_width);
        // What is behind the place it goes to is no matter.
        let sees = sees.min(far);
        let (x, z) = ahead(yaw, sees);
        // A block at a time: what is narrow is not looked over.
        let parts = sees / SUB_BLOCK_UNITS + 1;
        let (mut feet, mut wet, mut jumps, mut into) = (state.pos, wet, false, false);
        for part in 1..=parts {
            let by = (
                state.pos.x.saturating_add(x * part / parts) - feet.x,
                state.pos.z.saturating_add(z * part / parts) - feet.z,
            );
            match self.reaches(feet, wet, by) {
                Ok(reached) => {
                    (feet, wet) = (reached.feet, reached.wet);
                    jumps |= reached.jumps;
                    into |= wet == Wet::Swims;
                }
                Err(Stop::Wall) => return Way::Wall,
                Err(Stop::Ground) => return Way::Shut,
            }
        }
        if into {
            Way::Into(feet)
        } else if jumps {
            Way::Jump(feet)
        } else {
            Way::Open(feet)
        }
    }

    /// Where a body that stands at `feet`, `wet` there, comes to be once it went by `to`: on the same ground, a
    /// step or a jump higher, or as deep as it goes down.
    pub fn reaches(&self, feet: SubBlockPos, wet: Wet, to: (i32, i32)) -> Result<Reached, Stop> {
        let jump = (self.body.can.has(Modes::JUMP)).then(|| (self.jump_height(), true));
        let rises = [(0, false), (self.body.walk.step_height, false)];
        let over = (rises.into_iter().chain(jump))
            .find_map(|(up, jumps)| Some((self.over(feet, up, to)?, up, jumps)));
        let (over, up, jumps) = over.ok_or(Stop::Wall)?;
        let (there, wet) = self.settles(over, up, wet).ok_or(Stop::Ground)?;
        if self.hurts(there) || self.is_shut_in(feet, there, up) {
            return Err(Stop::Ground);
        }
        let feet = there;
        Ok(Reached { feet, wet, jumps })
    }

    /// Whether what it never goes over is on the way from `from` to `to`, which it went by `up` higher.
    fn is_shut_in(&self, from: SubBlockPos, to: SubBlockPos, up: i32) -> bool {
        let never = &self.ground.never;
        // On it already, it comes down as it can.
        if never.is_empty() || self.stands_on(from, never) {
            return false;
        }
        if self.stands_on(to, never) {
            return true;
        }
        if up == 0 {
            return false;
        }
        // It went over something: over that?
        let (one, other) = (
            self.body.aabb(from),
            self.body.aabb(SubBlockPos { y: from.y, ..to }),
        );
        let low = SubBlockPos::new(
            one.min.x.min(other.min.x),
            from.y,
            one.min.z.min(other.min.z),
        );
        let high = SubBlockPos::new(
            one.max.x.max(other.max.x),
            from.y,
            one.max.z.max(other.max.z),
        );
        let (low, high) = (low.block(), high.block());
        (low.x..=high.x).any(|x| {
            (low.z..=high.z).any(|z| (self.is_of(BlockPos::new(x, low.y, z), never)).is_some())
        })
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
    pub fn moved(&self, feet: SubBlockPos, by: SubBlockPos) -> Option<SubBlockPos> {
        let aabb = self.body.aabb(feet);
        let went = move_aabb(self.world, self.blocks, aabb, by, Collide::Blocks);
        let stopped = went.frozen || went.hit_x || went.hit_y || went.hit_z;
        (!stopped).then(|| plus(feet, by))
    }

    /// Whether it goes by itself where it is so.
    pub fn goes_into(&self, wet: Wet) -> bool {
        match wet {
            Wet::Dry => true,
            Wet::Wades => self.ground.fluids != FluidWays::Never,
            Wet::Swims => self.ground.fluids.swims(),
        }
    }

    /// Where a body `up` above the ground it left comes down from `over`: on a floor, or as deep in a fluid as it
    /// swims. `None` when that is deeper than it goes down, or in a fluid that it does not go into, `wet` being how
    /// it was before.
    fn settles(&self, over: SubBlockPos, up: i32, wet: Wet) -> Option<(SubBlockPos, Wet)> {
        let drops = (self.ground.drops).unwrap_or_else(|| JUMPS_DOWN * self.jump_height());
        let deep = up + drops + SUB_BLOCK_UNITS / 8;
        let (feet, on_floor) = self.falls(over, deep)?;
        // Out of it where it can.
        let into = |to: Wet| wet != Wet::Dry || self.goes_into(to);
        if on_floor {
            let there = self.wet(feet)?;
            if there != Wet::Swims {
                return into(there).then_some((feet, there));
            }
        }
        if !into(Wet::Swims) {
            return None;
        }
        // From the top: it floats.
        (0..=deep / FLOATS_BY).find_map(|step| {
            let at = SubBlockPos {
                y: over.y.saturating_sub(step * FLOATS_BY).max(feet.y),
                ..over
            };
            (self.wet(at)? == Wet::Swims).then_some((at, Wet::Swims))
        })
    }

    /// Where a body whose feet are at `from` comes to be `deep` lower at most, and whether a floor stopped it.
    /// `None` when what is on its way is not loaded: what is under the floor is no matter, and is not read.
    pub fn falls(&self, from: SubBlockPos, deep: i32) -> Option<(SubBlockPos, bool)> {
        let (mut feet, mut left) = (from, deep);
        while left > 0 {
            let by = left.min(DOWN_BY);
            let down = SubBlockPos::new(0, -by, 0);
            let aabb = self.body.aabb(feet);
            let went = move_aabb(self.world, self.blocks, aabb, down, Collide::Blocks);
            if went.frozen {
                return None;
            }
            feet = plus(feet, went.moved);
            if went.hit_y {
                return Some((feet, true));
            }
            left -= by;
        }
        Some((feet, false))
    }

    /// Whether a body whose feet are at `feet` touches a block, or is in a fluid, that hurts.
    pub fn hurts(&self, feet: SubBlockPos) -> bool {
        let hurts = &self.ground.hurts;
        if hurts.is_empty() {
            return false;
        }
        let aabb = self.body.aabb(feet);
        let mut hurt = false;
        touched(self.world, self.blocks, aabb, |block| {
            hurt |= hurts.contains(&block);
        });
        let fluid = fluid_contact(self.world, self.blocks, aabb).flatten();
        hurt || fluid.is_some_and(|contact| hurts.contains(&contact.fluid))
    }

    /// Whether it avoids the ground at `to`, and not that of `from`: on it, it goes on as it can.
    pub fn avoids(&self, from: SubBlockPos, to: SubBlockPos) -> bool {
        self.likes(to) == Liking::Avoids && self.likes(from) != Liking::Avoids
    }

    /// What it makes of the ground at `feet`.
    pub fn likes(&self, feet: SubBlockPos) -> Liking {
        let ground = self.ground;
        if !ground.avoids.is_empty() && self.stands_on(feet, &ground.avoids) {
            Liking::Avoids
        } else if !ground.likes.is_empty() && self.stands_on(feet, &ground.likes) {
            Liking::Likes
        } else {
            Liking::Goes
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

/// Where the floor is looked for under `feet`.
pub(super) fn under(feet: SubBlockPos) -> SubBlockPos {
    SubBlockPos {
        y: feet.y.saturating_sub(UNDER_FEET),
        ..feet
    }
}

pub(super) fn plus(at: SubBlockPos, by: SubBlockPos) -> SubBlockPos {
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
