//! What a player is mining (ADR 0023): where the server saw it start, and the judgement of the
//! break that follows.
//!
//! What the player's statuses change of its hands (ADR 0086) counts at both ends, the better of the two: one
//! that ends or begins on the way is not known to the client at the same tick.
//!
//! The time is the server's: from the tick it applies the client's `ClientIntent::Mine` to the
//! tick it applies the break, the two in the order they were sent ([`HeldEdits`]). The client
//! claims no duration, only what it holds, until the hand is read from the inventory.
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

/// The block a link is mining.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) struct MiningStart {
    pos: BlockPos,
    /// What the cell held then: another block there is mined from the start.
    cell: Cell,
    /// The item held, if it is a tool, and its tool.
    held: Option<(ItemTypeId, Tool)>,
    /// What its statuses changed of its hands then.
    hands: HandsChange,
    at: Tick,
}

impl MiningStart {
    fn tool(&self) -> Option<&Tool> {
        self.held.as_ref().map(|(_, tool)| tool)
    }
}

impl EditLimiter {
    /// `editor` starts mining `pos` at `now` with `held`, in place of what it mined before; a
    /// block out of its reach or not loaded, or one it may not break, is mined by nobody.
    pub(super) fn start_mining(
        &mut self,
        world: &VoxelWorld,
        editor: Option<Editor>,
        pos: BlockPos,
        held: Option<(ItemTypeId, Tool)>,
        now: Tick,
    ) {
        // As the break it times (`check`): with the right to, from its own body's eyes, within its reach.
        let reached = editor.is_some_and(|editor| {
            editor.may_build && within_reach(editor.eyes(), pos, editor.body.reach + REACH_SLACK)
        });
        self.mining = reached
            .then(|| world.cell(pos))
            .flatten()
            .map(|cell| MiningStart {
                pos,
                cell,
                held,
                hands: editor.map_or_else(HandsChange::default, |editor| editor.hands),
                at: now,
            });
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
            let ticks = |block| mining_outcome(registry.mining(block), start.tool()).ticks;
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
        (mining_outcome(registry.mining(block), start.tool()).ticks > 0).then_some(kind)
    }

    /// Whether `block` (what goes of the cell `pos`, which holds `cell`) may be broken at `now` by one whose
    /// `hands` are so: when the time it takes, less the tolerance, has passed since the same cell holding the
    /// same blocks was started (none, without a start).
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
        let needed = mining_outcome(Some(rules), start.and_then(MiningStart::tool)).ticks;
        let at_first = start.map_or(hands, |start| start.hands);
        let needed = hands.mining(needed).min(at_first.mining(needed));
        let spent = start
            .map(|start| now.0.wrapping_sub(start.at.0))
            .filter(|&spent| spent <= needed.saturating_add(START_KEPT_TICKS))
            .unwrap_or(0);
        spent.saturating_add(self.mining_tolerance) >= needed
    }
}
