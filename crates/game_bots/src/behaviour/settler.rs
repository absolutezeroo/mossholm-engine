//! `settler` walks away as `spread` does, breaks what holds it and leaves blocks on its way:
//! what a player who crosses the land does to it. Its edits fall in chunks that were never
//! changed, each with its first journal row and its checkpoints, and what it breaks may have
//! been holding more.
//!
//! It sees no world, only its own position. It places a block where it stood a moment ago:
//! empty since it left, with ground under it. It breaks ahead of itself, at its feet then at its
//! head, once [`Walk`] says that something holds it. Some of its edits are refused all the same
//! (nothing there to break, no ground under the middle of its body, a deep fluid that kept it at
//! one height): the counts say how many.

use std::ops::RangeInclusive;

use game_content::config::Template;
use game_protocol::{Edit, PlaceAim};
use game_voxel::{BlockPos, Face};
use serde::{Deserialize, Serialize};

use super::walk::Walk;
use super::{Act, BotRng, Check, Decide, Params, Seen, Start};

/// From the ticks between two jumps of [`Walk`]: on even ground it settles once after each, so a
/// shorter interval would place no faster.
const INTERVAL_TICKS_RANGE: RangeInclusive<u32> = 30..=3_600;
/// Ticks at one height after which it takes itself to stand on the ground: more than the top of a
/// jump lasts. A deep fluid holds it at one height too: a block placed there is refused.
const SETTLED_TICKS: u64 = 10;
/// Blocks between it and the cell it places in, along X or Z, at least: out of its body.
const CLEAR_BLOCKS: u32 = 2;
/// The square of the most blocks between them, along X and Z together. No more than one block
/// higher or lower as well ([`in_hand`]), that is less than the engine's body's reach from its eyes at worst
/// (4.9 blocks), and its eye is above the face it places against: a player could do it.
const HAND_BLOCKS_SQUARED: u32 = 4 * 4;
/// Ticks between two of its edits, at least: about what a player's hand does.
const HAND_TICKS: u64 = 10;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SettlerParams {
    /// Ticks between two blocks placed.
    pub interval_ticks: u32,
}

impl Default for SettlerParams {
    fn default() -> Self {
        Self { interval_ticks: 90 }
    }
}

impl Params for SettlerParams {
    fn check(&self, check: &mut Check<'_>) {
        check.range("interval_ticks", self.interval_ticks, INTERVAL_TICKS_RANGE);
    }

    fn describe(&self, template: Template) -> Template {
        template.field(
            "interval_ticks",
            &format!(
                "Ticks between two blocks it places. Range: {} to {}.",
                INTERVAL_TICKS_RANGE.start(),
                INTERVAL_TICKS_RANGE.end()
            ),
            &self.interval_ticks,
        )
    }

    fn places(&self) -> bool {
        true
    }
}

#[derive(Clone, Debug)]
pub struct Settler {
    walk: Walk,
    interval: u64,
    next_place: u64,
    /// The first tick its hand is free again.
    next_edit: u64,
    /// The height of its feet, and since when.
    level: Option<(u64, i32)>,
    /// The last cell it stood in ([`SETTLED_TICKS`]).
    stood: Option<BlockPos>,
    /// Breaks since something holds it: which cell comes next.
    breaks: usize,
}

impl Settler {
    fn follow(&mut self, tick: u64, feet: BlockPos) {
        match self.level {
            Some((since, y)) if y == feet.y => {
                if tick - since == SETTLED_TICKS {
                    self.stood = Some(feet);
                }
            }
            _ => self.level = Some((tick, feet.y)),
        }
    }
}

impl Decide for Settler {
    type Params = SettlerParams;

    fn new(start: &Start, params: &SettlerParams) -> Self {
        let interval = u64::from(params.interval_ticks);
        Self {
            walk: Walk::new(start.heading),
            interval,
            next_place: start.first(interval),
            next_edit: 0,
            level: None,
            stood: None,
            breaks: 0,
        }
    }

    fn decide(&mut self, seen: &Seen<'_>, rng: &mut BotRng, act: &mut Act<'_>) {
        act.input = self.walk.input(seen, rng);
        let Some(feet) = seen.feet else { return };
        self.follow(seen.tick, feet);
        if seen.tick < self.next_edit {
            return;
        }
        if self.walk.is_held() {
            let block = ahead(feet, self.walk.yaw(), self.breaks);
            if act.edit(Edit::Break { block }).is_some() {
                self.breaks += 1;
                self.next_edit = seen.tick + HAND_TICKS;
            }
            return;
        }
        self.breaks = 0;
        let (Some(block), Some(cell)) = (seen.block, self.stood) else {
            return;
        };
        let away = feet.x.abs_diff(cell.x).max(feet.z.abs_diff(cell.z));
        if !in_hand(feet, cell) {
            self.stood = None;
        } else if seen.tick >= self.next_place && away >= CLEAR_BLOCKS {
            let place = Edit::Place {
                against: BlockPos::new(cell.x, cell.y - 1, cell.z),
                face: Face::PosY,
                block,
                aim: PlaceAim::at_face_centre(Face::PosY),
            };
            if act.edit(place).is_some() {
                self.stood = None;
                self.next_place = seen.tick + self.interval;
                self.next_edit = seen.tick + HAND_TICKS;
            }
        }
    }
}

/// Whether a player whose feet are in `feet` reaches the ground of `cell`, and sees it from above.
fn in_hand(feet: BlockPos, cell: BlockPos) -> bool {
    let square = |a: i32, b: i32| a.abs_diff(b).saturating_pow(2);
    feet.y.abs_diff(cell.y) <= 1
        && square(feet.x, cell.x).saturating_add(square(feet.z, cell.z)) <= HAND_BLOCKS_SQUARED
}

/// The `turn`-th cell to break ahead of `feet`: at its feet then at its head, along the axis
/// nearest to its heading, then along the other one it walks towards.
fn ahead(feet: BlockPos, yaw: u16, turn: usize) -> BlockPos {
    // Quarter turns from −Z, counter-clockwise seen from above (`MoveInput::yaw`).
    let quarter = yaw / 0x4000;
    let nearest_first = yaw % 0x4000 < 0x2000;
    let along = if (turn % 4 < 2) == nearest_first {
        quarter
    } else {
        (quarter + 1) % 4
    };
    let (x, z) = match along {
        0 => (0, -1),
        1 => (-1, 0),
        2 => (0, 1),
        _ => (1, 0),
    };
    let up = i32::from(turn % 2 == 1);
    BlockPos::new(feet.x + x, feet.y + up, feet.z + z)
}
