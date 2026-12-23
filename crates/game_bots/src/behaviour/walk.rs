//! Going away from where it started, whatever the ground: shared by the behaviours that must
//! keep reaching new chunks.
//!
//! A bot has no world: it does not see what is ahead. It only knows its position, so it looks
//! at how far it came: one that hardly moved is held by something (a wall, a hole, the bottom
//! of a deep fluid). It then takes another way, still outwards at first, wider each time it is
//! held again, and keeps jumping until it is free: up is the way out of a fluid.

use game_protocol::MoveInput;
use game_voxel::BlockPos;

use super::{BotRng, Seen};

/// Ticks between two looks at how far it came.
const LOOK_TICKS: u64 = 60;
/// Blocks between two looks, along X or Z, under which something holds it. A free bot makes
/// more than twice that, even swimming (4 blocks a second) along a diagonal.
const HELD_BLOCKS: u32 = 2;
/// Ticks between two jumps of a free bot: they get it over one-block steps. The shortest interval
/// of a `settler` follows it.
const JUMP_TICKS: u64 = 30;
/// A held bot lets JUMP go for one tick out of these: on the ground only a new press jumps, in
/// a fluid it rises while it holds it.
const HELD_JUMP_TICKS: u64 = 10;
/// How far from its heading it may turn, by looks held in a row: a quarter turn each way still
/// goes outwards; what holds it from three sides needs more, up to any direction.
const TURNS: [u16; 3] = [0x4000, 0x6000, 0x8000];

#[derive(Clone, Debug)]
pub(super) struct Walk {
    /// Outwards: where it wants to go, for the whole run.
    heading: u16,
    /// Where it goes now.
    yaw: u16,
    /// Where it was at the last look, and when.
    seen: Option<(u64, BlockPos)>,
    /// Looks in a row at which something held it.
    held: usize,
}

impl Walk {
    pub(super) fn new(heading: u16) -> Self {
        Self {
            heading,
            yaw: heading,
            seen: None,
            held: 0,
        }
    }

    /// Whether something holds it since the last look.
    pub(super) fn is_held(&self) -> bool {
        self.held > 0
    }

    /// Where it goes now.
    pub(super) fn yaw(&self) -> u16 {
        self.yaw
    }

    /// This tick's input, sprinting.
    pub(super) fn input(&mut self, seen: &Seen<'_>, rng: &mut BotRng) -> MoveInput {
        if let Some(feet) = seen.feet {
            self.look(seen.tick, feet, rng);
        }
        let jumps = if self.held > 0 {
            !seen.tick.is_multiple_of(HELD_JUMP_TICKS)
        } else {
            seen.tick.is_multiple_of(JUMP_TICKS)
        };
        MoveInput {
            yaw: self.yaw,
            buttons: MoveInput::FORWARD
                | MoveInput::SPRINT
                | if jumps { MoveInput::JUMP } else { 0 },
            ..MoveInput::default()
        }
    }

    fn look(&mut self, tick: u64, feet: BlockPos, rng: &mut BotRng) {
        let Some((at, before)) = self.seen else {
            self.seen = Some((tick, feet));
            return;
        };
        if tick.saturating_sub(at) < LOOK_TICKS {
            return;
        }
        self.seen = Some((tick, feet));
        let came = feet.x.abs_diff(before.x).max(feet.z.abs_diff(before.z));
        if came >= HELD_BLOCKS {
            self.held = 0;
            return;
        }
        let widest = TURNS[self.held.min(TURNS.len() - 1)];
        self.held += 1;
        let turn = rng.below(2 * u64::from(widest) + 1);
        // Modulo a full turn, like every yaw: `turn - widest` to the left or to the right.
        self.yaw = self
            .heading
            .wrapping_sub(widest)
            .wrapping_add(u16::try_from(turn % 0x1_0000).unwrap_or(0));
    }
}
