//! What a player is mining (ADR 0023): where the server saw it start, and the judgement of the
//! break that follows.
//!
//! What the player's statuses change of its hands (ADR 0086) counts for as long as it lasts, tick by tick
//! ([`Work`]): an item taken in hand for the last instant saves an instant. So does the tool that the client says
//! it holds: it works for as long as it is in the player's hand, and no other's gifts work with it. The client
//! learns of a change a little after the server, which it is let off once for each block.
//!
//! The time is the server's: from the tick it applies the client's `ClientIntent::Mine` to the
//! tick it applies the break, the two in the order they were sent ([`HeldEdits`]). The client
//! claims no duration, only what it holds, which its hand is asked for.
//!
//! The tool held at the start of a break that takes time is what wears by it
//! ([`EditLimiter::tool_at_work`], `inventory::wear_tools`).
//!
//! The others see it mine (`game_net::PlayerAction`, ADR 0074): [`EditLimiter::act`] says what, and
//! `edit::systems` puts it on the player. No rule reads that.
//!
//! [`HeldEdits`]: super::held::HeldEdits

use game_net::Act;
use game_sim::{HandsChange, TICK_HZ, Tick, VoxelWorld, mining_outcome};
use game_voxel::{BlockId, BlockPos, BlockRegistry, Cell, ItemTypeId, mining::Tool};

use super::check::{REACH_SLACK, within_reach};
use super::{EditLimiter, Editor};

/// Ticks past its time a start still counts. A client breaks as soon as the time is over, so
/// only a late message takes longer; past this, what was started has likely gone and come back.
pub(super) const START_KEPT_TICKS: u32 = 5 * TICK_HZ;

/// Ticks in which one block goes on being mined at the best speed it was, once that is over: what a client may
/// take to know.
pub(super) const LATE_TICKS: u32 = TICK_HZ / 2;

/// The block a link is mining.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) struct MiningStart {
    pos: BlockPos,
    /// What the cell held then: another block there is mined from the start.
    cell: Cell,
    /// The item held, if it is a tool, and what it is.
    held: Option<(ItemTypeId, Vec<Tool>)>,
    /// What its statuses changed of its hands then.
    hands: HandsChange,
    at: Tick,
    work: Work,
}

/// What was done of the block being mined.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Work {
    /// Ticks, each times the speed it was mined at, in percent.
    done: u64,
    /// Up to which tick.
    until: Tick,
    /// The speed it is mined at, 0 with a tool that is not in hand.
    speed: u32,
    /// The best it was.
    best: u32,
    /// Ticks it may still be mined at that one ([`LATE_TICKS`]).
    late: u32,
}

impl Work {
    /// Nothing done yet at `now`. What is not in hand yet may be on its way, and is then worked with by
    /// ordinary hands.
    fn new(hands: HandsChange, in_hand: bool, now: Tick) -> Self {
        let speed = hands.speed();
        Self {
            done: 0,
            until: now,
            speed: if in_hand { speed } else { 0 },
            best: if in_hand { speed } else { speed.min(100) },
            late: LATE_TICKS,
        }
    }

    /// It went on up to `now`, at `speed`.
    fn go_on(&mut self, speed: u32, now: Tick) {
        let passed = now.0.wrapping_sub(self.until.0);
        let late = if speed < self.best {
            passed.min(self.late)
        } else {
            0
        };
        let of = |ticks: u32, speed: u32| u64::from(ticks) * u64::from(speed);
        let more = of(late, self.best).saturating_add(of(passed - late, speed));
        self.done = self.done.saturating_add(more);
        self.late -= late;
        self.best = self.best.max(speed);
        (self.until, self.speed) = (now, speed);
    }

    /// Whether it was long enough on what takes `ticks` to ordinary hands, but for `tolerance`, and is not long
    /// over.
    fn is_enough(&self, ticks: u32, tolerance: u32) -> bool {
        let needed = u64::from(ticks) * 100;
        let kept = u64::from(START_KEPT_TICKS) * u64::from(self.best);
        let done = if self.done.saturating_sub(needed) > kept {
            0
        } else {
            self.done
        };
        done.saturating_add(u64::from(tolerance) * u64::from(self.speed)) >= needed
    }
}

impl MiningStart {
    fn tools(&self) -> &[Tool] {
        self.held
            .as_ref()
            .map_or(&[], |(_, tools)| tools.as_slice())
    }
}

impl EditLimiter {
    /// `editor` starts mining `pos` at `now` with `held`, which may not be `in_hand` yet, in place of what it
    /// mined before; a block out of its reach or not loaded, or one it may not break, is mined by nobody.
    pub(super) fn start_mining(
        &mut self,
        world: &VoxelWorld,
        editor: Option<Editor>,
        pos: BlockPos,
        (held, in_hand): (Option<(ItemTypeId, Vec<Tool>)>, bool),
        now: Tick,
    ) {
        // As the break it times (`check`): with the right to, from its own body's eyes, within its reach.
        let reached = editor.is_some_and(|editor| {
            editor.may_build && within_reach(editor.eyes(), pos, editor.body.reach + REACH_SLACK)
        });
        let hands = editor.map_or_else(HandsChange::default, |editor| editor.hands);
        self.mining = reached
            .then(|| world.cell(pos))
            .flatten()
            .map(|cell| MiningStart {
                pos,
                cell,
                held,
                hands,
                at: now,
                work: Work::new(hands, in_hand, now),
            });
    }

    /// The tool that what is being mined is mined with, `None` within for none; `None` when nothing is.
    pub(super) fn mines_with(&self) -> Option<Option<ItemTypeId>> {
        let start = self.mining.as_ref()?;
        Some(start.held.as_ref().map(|&(kind, _)| kind))
    }

    /// What is being mined went on up to `now`, by such `hands`, that tool being `in_hand` or not.
    pub(super) fn go_on_mining(&mut self, hands: HandsChange, in_hand: bool, now: Tick) {
        if let Some(start) = &mut self.mining {
            let speed = if in_hand { hands.speed() } else { 0 };
            start.work.go_on(speed, now);
        }
    }

    /// It mines no more: what it breaks next is mined from its own start.
    pub(crate) fn stop_mining(&mut self) {
        self.mining = None;
    }

    /// What the others see it do, having just started ([`Self::start_mining`]). A mixed cell is
    /// seen mined for the longest time of its two parts: the request does not say which one is aimed
    /// at, and the break ends it.
    pub(super) fn act(&self, registry: &BlockRegistry) -> Act {
        self.mining.as_ref().map_or(Act::Nothing, |start| {
            let ticks = |block| mining_outcome(registry.mining(block), start.tools()).ticks;
            let needed = ticks(start.cell.first).max(ticks(start.cell.second));
            Act::mining(start.at, start.hands.mining(needed))
        })
    }

    /// The tool whose work a break of `block` (what goes of the cell `pos`, which holds `cell`)
    /// would be: held at the start of its mining, on a block that takes time. Read before the
    /// break is applied, which ends that mining.
    pub(super) fn tool_at_work(
        &self,
        registry: &BlockRegistry,
        pos: BlockPos,
        cell: Cell,
        block: BlockId,
    ) -> Option<ItemTypeId> {
        let start = self
            .mining
            .as_ref()
            .filter(|start| start.pos == pos && start.cell == cell)?;
        let &(kind, _) = start.held.as_ref()?;
        (mining_outcome(registry.mining(block), start.tools()).ticks > 0).then_some(kind)
    }

    /// Whether `block` (what goes of the cell `pos`, which holds `cell`) may be broken at `now` by one whose
    /// `hands` are so: once the same cell holding the same blocks was mined for the time it takes, less the
    /// tolerance (not at all, without a start).
    pub(super) fn has_mined(
        &self,
        registry: &BlockRegistry,
        pos: BlockPos,
        (cell, block): (Cell, BlockId),
        hands: HandsChange,
        now: Tick,
    ) -> bool {
        let Some(rules) = registry.mining(block) else {
            return true;
        };
        let start = self
            .mining
            .as_ref()
            .filter(|start| start.pos == pos && start.cell == cell);
        // With no start, nothing was spent on it and nothing is known to be held: a block the
        // tolerance covers whole still goes.
        let needed = mining_outcome(Some(rules), start.map_or(&[], MiningStart::tools)).ticks;
        let mut work = start.map_or_else(|| Work::new(hands, true, now), |start| start.work);
        // What this very tick adds, when it was not told of it yet.
        let speed = if work.speed == 0 { 0 } else { hands.speed() };
        work.go_on(speed, now);
        work.is_enough(needed, self.mining_tolerance)
    }
}
