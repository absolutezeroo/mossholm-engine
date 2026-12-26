//! What the blocks that push wait for: their turns, and for each one that is stopped the cells or
//! the chunk that stop it. In memory only: the scan of a chunk's next load finds again every block
//! that is not where it wants to be ([`PushRules::scan`]).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use bevy::log::warn;
use game_voxel::{BlockPos, Cell, ChunkPos};

use super::PushRules;
use crate::mechanisms::Mechanism;
use crate::mechanisms::flow::Schedule;

/// Most cells remembered for the blocks they stop, all together. Past it, one that is stopped is
/// not remembered (and is counted): it tries again when it changes, or its chunk loads.
pub const MAX_WATCHED_CELLS: usize = 131_072;

/// What a block that pushes waits for.
#[derive(Clone, PartialEq, Eq, Debug)]
enum Waits {
    /// The end of its step, at this tick.
    Step(u32),
    /// The end of its delay, or for a player to leave, until this tick.
    Delay(u32),
    /// A change of one of these cells.
    Cells(BTreeSet<BlockPos>),
    /// This chunk.
    Chunk(ChunkPos),
}

/// The server's pushes: the content's rules, the turns to come, and counters since the start.
#[derive(Default, Debug)]
pub struct PushUpdates {
    pub rules: Arc<PushRules>,
    /// Blocks judged again at a later tick, counted from the server's start: each that waits for
    /// one has its turn here by then; a turn nothing waits for any more only asks.
    pub turns: Schedule,
    /// What each block that waits does, by its chunk. Never an empty entry.
    waits: BTreeMap<ChunkPos, BTreeMap<BlockPos, Waits>>,
    /// The blocks each cell stops, and each chunk not loaded.
    stopped_by: BTreeMap<BlockPos, BTreeSet<BlockPos>>,
    parked: BTreeMap<ChunkPos, BTreeSet<BlockPos>>,
    /// The cells of [`Waits::Cells`], all together.
    watched: usize,
    /// The blocks that wait for a cell or a chunk.
    blocked: usize,
    /// Steps made, out or back.
    pub made: u64,
    /// Blocks they moved.
    pub moved: u64,
    /// Blocks they broke.
    pub broken: u64,
    /// Steps put off for a player in the way.
    pub put_off: u64,
    /// Steps put off for want of room among the modified chunks.
    pub refused: u64,
    /// Blocks stopped past [`MAX_WATCHED_CELLS`], not remembered.
    pub forgotten: u64,
}

impl PushUpdates {
    /// Whether the block at `pos` has a turn to come, before which nothing is asked of it.
    pub(crate) fn has_turn(&self, pos: BlockPos) -> bool {
        matches!(self.waiting(pos), Some(Waits::Step(_) | Waits::Delay(_)))
    }

    /// A turn of the block at `pos` came at `now`; whether it waited its delay for it. `None` when
    /// it waits for something else by now, or for a later turn.
    pub(crate) fn turn(&mut self, pos: BlockPos, now: u32) -> Option<bool> {
        match self.waiting(pos) {
            Some(&(Waits::Step(due) | Waits::Delay(due))) if due > now => {
                self.turns.add(pos, due);
                None
            }
            Some(Waits::Cells(_) | Waits::Chunk(_)) => None,
            _ => Some(matches!(self.forget(pos), Some(Waits::Delay(_)))),
        }
    }

    /// The block at `pos` makes a step until `due`.
    pub(crate) fn steps(&mut self, pos: BlockPos, due: u32) {
        self.wait(pos, Waits::Step(due));
        self.turns.add(pos, due);
    }

    /// The block at `pos` waits until `due` first.
    pub(crate) fn delay(&mut self, pos: BlockPos, due: u32) {
        self.wait(pos, Waits::Delay(due));
        self.turns.add(pos, due);
    }

    /// The block at `pos` is stopped until one of `cells` changes.
    pub(crate) fn stop(&mut self, pos: BlockPos, cells: BTreeSet<BlockPos>) {
        self.forget(pos);
        if self.watched.saturating_add(cells.len()) > MAX_WATCHED_CELLS {
            if self.forgotten == 0 {
                warn!(
                    max = MAX_WATCHED_CELLS,
                    "operator alert: too many blocks that push are stopped to remember what stops \
                     them; those past it try again when they change or their chunk loads"
                );
            }
            self.forgotten = self.forgotten.saturating_add(1);
            return;
        }
        self.wait(pos, Waits::Cells(cells));
    }

    /// The block at `pos` waits for `chunk` to load.
    pub(crate) fn park(&mut self, pos: BlockPos, chunk: ChunkPos) {
        self.wait(pos, Waits::Chunk(chunk));
    }

    /// The cell `pos` changed and holds `cell`: the blocks that push to ask again, those it
    /// stopped and its own when it is not where it wants to be and has no turn to come.
    pub(crate) fn changed(&mut self, pos: BlockPos, cell: Option<Cell>) -> BTreeSet<BlockPos> {
        let mut asked = self.stopped_by.get(&pos).cloned().unwrap_or_default();
        for &block in &asked {
            self.forget(block);
        }
        if cell.is_some_and(|cell| self.rules.owes(cell)) {
            if !self.has_turn(pos) {
                self.forget(pos);
                asked.insert(pos);
            }
        } else if !matches!(self.waiting(pos), Some(Waits::Step(_)))
            || !cell.is_some_and(|cell| self.rules.pushes(cell))
        {
            // It is where it wants to be, or gone: only a step it makes is still to end.
            self.forget(pos);
        }
        asked
    }

    /// `chunk` entered the world: the blocks that waited for it.
    pub(crate) fn loaded(&mut self, chunk: ChunkPos) -> BTreeSet<BlockPos> {
        let freed = self.parked.get(&chunk).cloned().unwrap_or_default();
        for &block in &freed {
            self.forget(block);
        }
        freed
    }

    /// Blocks stopped now, by a cell or a chunk not loaded.
    #[must_use]
    pub fn blocked(&self) -> usize {
        self.blocked
    }

    fn waiting(&self, pos: BlockPos) -> Option<&Waits> {
        self.waits.get(&pos.chunk())?.get(&pos)
    }

    fn wait(&mut self, pos: BlockPos, waits: Waits) {
        self.forget(pos);
        match &waits {
            Waits::Step(_) | Waits::Delay(_) => {}
            Waits::Cells(cells) => {
                self.blocked += 1;
                self.watched += cells.len();
                for &cell in cells {
                    self.stopped_by.entry(cell).or_default().insert(pos);
                }
            }
            Waits::Chunk(chunk) => {
                self.blocked += 1;
                self.parked.entry(*chunk).or_default().insert(pos);
            }
        }
        self.waits
            .entry(pos.chunk())
            .or_default()
            .insert(pos, waits);
    }

    /// The block at `pos` waits for nothing any more; what it waited for. A turn it had still
    /// comes, and asks it again.
    fn forget(&mut self, pos: BlockPos) -> Option<Waits> {
        let chunk = pos.chunk();
        let waits = self.waits.get_mut(&chunk)?;
        let waited = waits.remove(&pos)?;
        if waits.is_empty() {
            self.waits.remove(&chunk);
        }
        match &waited {
            Waits::Step(_) | Waits::Delay(_) => {}
            Waits::Cells(cells) => {
                self.blocked = self.blocked.saturating_sub(1);
                self.watched = self.watched.saturating_sub(cells.len());
                for cell in cells {
                    remove(&mut self.stopped_by, cell, pos);
                }
            }
            Waits::Chunk(chunk) => {
                self.blocked = self.blocked.saturating_sub(1);
                remove(&mut self.parked, chunk, pos);
            }
        }
        Some(waited)
    }
}

impl Mechanism for PushUpdates {
    type Rules = PushRules;

    fn follow(&mut self, rules: &Arc<PushRules>) {
        self.rules = Arc::clone(rules);
    }

    /// `chunk` left the world: so does all that was to come in it.
    fn unloaded(&mut self, chunk: ChunkPos) {
        self.turns.unloaded(chunk);
        let blocks: Vec<BlockPos> = self
            .waits
            .get(&chunk)
            .into_iter()
            .flat_map(|waits| waits.keys().copied())
            .collect();
        for block in blocks {
            self.forget(block);
        }
    }
}

/// Takes `pos` out of the blocks of `key`, and the entry with the last of them.
fn remove<K: Ord>(blocks: &mut BTreeMap<K, BTreeSet<BlockPos>>, key: &K, pos: BlockPos) {
    if let Some(held) = blocks.get_mut(key) {
        held.remove(&pos);
        if held.is_empty() {
            blocks.remove(key);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: BlockPos = BlockPos::new(1, 2, 3);
    const B: BlockPos = BlockPos::new(40, 2, 3);
    const FAR: ChunkPos = ChunkPos::new(3, 0, 0);

    /// A cell away from the blocks.
    fn cell(x: i32) -> BlockPos {
        BlockPos::new(x, 9, 9)
    }

    fn cells(xs: &[i32]) -> BTreeSet<BlockPos> {
        xs.iter().copied().map(cell).collect()
    }

    fn empty(updates: &PushUpdates) -> bool {
        updates.waits.is_empty()
            && updates.stopped_by.is_empty()
            && updates.parked.is_empty()
            && (updates.watched, updates.blocked) == (0, 0)
    }

    /// A cell that changes frees every block it stopped, once, and the other cells of those
    /// forget them.
    #[test]
    fn a_cell_frees_the_blocks_it_stops() {
        let mut updates = PushUpdates::default();
        updates.stop(A, cells(&[1, 2]));
        updates.stop(B, cells(&[2, 3]));
        assert_eq!((updates.watched, updates.blocked()), (4, 2));
        assert_eq!(updates.changed(cell(2), None), BTreeSet::from([A, B]));
        assert_eq!(updates.changed(cell(1), None), BTreeSet::new());
        assert!(empty(&updates));
    }

    /// A block waits for one thing at a time: the last. Its own change ends it, but for a turn
    /// already asked for, which then only asks.
    #[test]
    fn a_block_waits_for_one_thing() {
        let mut updates = PushUpdates::default();
        updates.stop(A, cells(&[1]));
        updates.park(A, FAR);
        assert_eq!(updates.changed(cell(1), None), BTreeSet::new());
        assert_eq!(updates.blocked(), 1);
        updates.delay(A, 5);
        assert_eq!(updates.loaded(FAR), BTreeSet::new());
        assert!(updates.has_turn(A));
        assert_eq!(updates.turn(A, 5), Some(true));
        updates.steps(A, 6);
        assert!(updates.has_turn(A));
        assert_eq!(updates.turn(A, 6), Some(false));
        assert!(empty(&updates));

        updates.stop(A, cells(&[1]));
        updates.changed(A, None);
        assert!(
            empty(&updates),
            "what stopped it is of no use to what took its place"
        );
        updates.delay(A, 9);
        updates.changed(A, None);
        assert_eq!(updates.turn(A, 9), Some(false));
        assert!(empty(&updates));
    }

    /// A turn left by a block that changed meanwhile never cuts the wait of the next one short.
    #[test]
    fn an_old_turn_does_not_shorten_a_new_delay() {
        let mut updates = PushUpdates::default();
        updates.delay(A, 5);
        updates.changed(A, None);
        updates.delay(A, 8);
        assert_eq!(updates.turns.due(5, 9), [A]);
        assert_eq!(updates.turn(A, 5), None);
        assert_eq!(updates.turns.due(7, 9), []);
        assert_eq!(updates.turns.due(8, 9), [A]);
        assert_eq!(updates.turn(A, 8), Some(true));

        updates.delay(A, 9);
        updates.stop(A, cells(&[1]));
        assert_eq!(updates.turn(A, 9), None, "it is stopped by now");
        assert_eq!(updates.changed(cell(1), None), BTreeSet::from([A]));
    }

    /// The chunk of a block leaves nothing of it behind, also when what stops it is far away.
    #[test]
    fn an_unloaded_chunk_leaves_nothing() {
        let mut updates = PushUpdates::default();
        updates.stop(A, cells(&[1, 200]));
        updates.park(BlockPos::new(5, 5, 5), FAR);
        updates.steps(BlockPos::new(6, 5, 5), 9);
        updates.stop(B, cells(&[1]));
        updates.unloaded(A.chunk());
        assert_eq!(updates.turns.len(), 0);
        assert_eq!((updates.watched, updates.blocked()), (1, 1));
        assert_eq!(updates.changed(cell(1), None), BTreeSet::from([B]));
        assert!(empty(&updates));
    }

    /// Past the bound a stopped block is counted, not remembered.
    #[test]
    fn what_is_remembered_is_bounded() {
        let mut updates = PushUpdates::default();
        updates.stop(A, cells(&[1, 2]));
        updates.watched = MAX_WATCHED_CELLS - 1;
        updates.stop(B, cells(&[1, 2]));
        assert_eq!((updates.forgotten, updates.blocked()), (1, 1));
        assert_eq!(updates.changed(cell(1), None), BTreeSet::from([A]));
    }
}
