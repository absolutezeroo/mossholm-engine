//! Predicted block edits (ADR 0014, Minecraft's sequence model): the client applies its edit
//! at once, sends it with an increasing `seq`, and keeps the prediction until the server
//! acknowledges that `seq`. Meanwhile, a server change to a predicted cell is remembered, not
//! shown; once no prediction covers the cell, the client shows the server's contents of it (its
//! block, or its two parts: ADR 0036 amendment; and its fluid, ADR 0047).
//!
//! An edit of a block of several cells (ADR 0056) is one prediction over all of them: one `seq`,
//! and one ack that ends it in every cell.
//!
//! On the ordered `World` channel the server sends an edit's `BlockChanged` before its
//! `EditAck`, so after an accepted ack the remembered block *is* the prediction (nothing
//! flickers), and after a rejected one it is the server's block (the prediction is undone).
//!
//! The server drops some requests without a word (its cap per frame), counting on the ack of a
//! later edit to end them here. When no later edit comes, the client ends the prediction itself
//! after `ConnectionSettings::edit_answer_timeout_ms` ([`PredictedEdits::overdue`]) and shows the
//! server's contents. An ack that comes later still names an edit no longer known: it changes
//! nothing, and what the server changed is shown by its own messages.
//!
//! Lives outside `FixedMain`: lightyear's rollback replays `FixedMain` (ADR 0014).

use std::collections::{HashMap, VecDeque};
use std::time::Duration;

use bevy::prelude::*;
use game_sim::Applied;
use game_voxel::{BlockId, BlockPos, BlockRegistry, Cell, ChunkPos};

/// Edits awaiting their ack. The client's cooldown allows one edit per 6 ticks, so a full
/// list means the server stopped answering: the client stops predicting until the oldest end.
pub const MAX_PENDING_EDITS: usize = 64;

/// All a cell holds: its block or two parts, and its fluid (ADR 0047), air for none.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Contents {
    pub cell: Cell,
    pub fluid: BlockId,
}

impl Contents {
    /// These contents once `cell` is written: its fluid stays if `cell` can hold it, else it is
    /// displaced (the rule of `VoxelWorld::write_cell`).
    #[must_use]
    pub fn with_cell(self, cell: Cell, registry: &BlockRegistry) -> Self {
        let kept = registry.fits_fluid(cell, self.fluid);
        Self {
            cell,
            fluid: if kept { self.fluid } else { BlockId::AIR },
        }
    }
}

#[derive(Resource, Default, Debug)]
pub struct PredictedEdits {
    next_seq: u32,
    /// In send order, so in ack order.
    pending: VecDeque<Pending>,
    /// The server's contents of each predicted cell.
    server: HashMap<BlockPos, Contents>,
}

/// An edit awaiting its ack.
#[derive(Debug)]
struct Pending {
    seq: u32,
    /// The cells it changed, never empty.
    cells: Vec<BlockPos>,
    /// How long it has waited for its ack.
    waited: Duration,
}

impl PredictedEdits {
    /// Edits awaiting their ack.
    #[cfg(test)]
    pub fn pending(&self) -> usize {
        self.pending.len()
    }

    pub fn is_full(&self) -> bool {
        self.pending.len() >= MAX_PENDING_EDITS
    }

    /// Records the edit just applied locally; returns the `seq` to send it with.
    pub fn predict(&mut self, applied: &Applied) -> u32 {
        let seq = self.next_seq;
        self.next_seq = seq.wrapping_add(1);
        for change in applied.cells() {
            // Under an older prediction, `old` is predicted too: keep the server's block.
            self.server.entry(change.pos).or_insert(Contents {
                cell: change.old,
                fluid: change.old_fluid,
            });
        }
        let cells = applied.cells().map(|change| change.pos).collect();
        self.pending.push_back(Pending {
            seq,
            cells,
            waited: Duration::ZERO,
        });
        seq
    }

    /// The land they were made in is left: nothing of them is to be put back, and no ack of theirs comes. The numbers
    /// go on, by which the server knows an edit from one it was sent before.
    pub(super) fn leave_land(&mut self) {
        self.pending.clear();
        self.server.clear();
    }

    /// Whether an edit awaits its ack.
    pub fn is_waiting(&self) -> bool {
        !self.pending.is_empty()
    }

    /// The edits awaiting their ack have waited `passed` longer.
    pub fn wait(&mut self, passed: Duration) {
        for edit in &mut self.pending {
            edit.waited = edit.waited.saturating_add(passed);
        }
    }

    /// The last edit that has waited `longest` for its ack, if any: every older one has too.
    /// [`Self::acknowledge`] with no refusal ends them all on the server's contents.
    pub fn overdue(&self, longest: Duration) -> Option<u32> {
        self.pending
            .iter()
            .take_while(|edit| edit.waited >= longest)
            .last()
            .map(|edit| edit.seq)
    }

    /// The server's contents of `pos` while a prediction covers it.
    pub fn server_contents(&self, pos: BlockPos) -> Option<Contents> {
        self.server.get(&pos).copied()
    }

    /// The server changed `pos`, which now holds `contents`: whether the world should show it
    /// now (`false` while a prediction covers `pos`; the contents are remembered for when it
    /// ends).
    pub fn server_changed(&mut self, pos: BlockPos, contents: Contents) -> bool {
        match self.server.get_mut(&pos) {
            Some(known) => {
                *known = contents;
                false
            }
            None => true,
        }
    }

    /// The server answered `seq`, refusing it with the contents `refused` names (`None`: accepted,
    /// or a refusal whose cell the caller could not trust): ends it and every older prediction
    /// (an older one without ack was dropped by the server's per-frame cap). Returns the cells
    /// no prediction covers any more, with the server's contents to show there. An unknown `seq`
    /// changes nothing.
    pub fn acknowledge(
        &mut self,
        seq: u32,
        refused: Option<(BlockPos, Contents)>,
    ) -> Vec<(BlockPos, Contents)> {
        let Some(last) = self.pending.iter().position(|edit| edit.seq == seq) else {
            return Vec::new();
        };
        if let Some((pos, actual)) = refused
            && let Some(known) = self.server.get_mut(&pos)
        {
            *known = actual;
        }
        let ended: Vec<BlockPos> = self
            .pending
            .drain(..=last)
            .flat_map(|edit| edit.cells)
            .collect();
        ended
            .into_iter()
            .filter(|pos| !self.pending.iter().any(|edit| edit.cells.contains(pos)))
            // `remove`: a cell predicted twice is restored once.
            .filter_map(|pos| self.server.remove(&pos).map(|contents| (pos, contents)))
            .collect()
    }

    /// The server replaced or unloaded `chunk`: its content wins over the predictions there,
    /// whose acks will then be ignored. An edit that changed cells elsewhere too stays predicted
    /// there.
    pub fn chunk_replaced(&mut self, chunk: ChunkPos) {
        self.pending.retain_mut(|edit| {
            edit.cells.retain(|pos| pos.chunk() != chunk);
            !edit.cells.is_empty()
        });
        self.server.retain(|pos, _| pos.chunk() != chunk);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STONE: BlockId = BlockId(1);
    const DIRT: BlockId = BlockId(2);
    const P: BlockPos = BlockPos::new(1, 2, 3);
    const Q: BlockPos = BlockPos::new(4, 5, 6);

    fn applied(pos: BlockPos, old: BlockId, new: BlockId) -> Applied {
        Applied {
            pos,
            old: Cell::single(old),
            new: Cell::single(new),
            old_fluid: BlockId::AIR,
            new_fluid: BlockId::AIR,
            others: Vec::new(),
        }
    }

    /// `applied` on `P`, with the same change on each of `others`.
    fn whole(others: &[BlockPos], old: BlockId, new: BlockId) -> Applied {
        Applied {
            others: others
                .iter()
                .map(|&pos| game_sim::CellChange {
                    pos,
                    old: Cell::single(old),
                    new: Cell::single(new),
                    old_fluid: BlockId::AIR,
                    new_fluid: BlockId::AIR,
                })
                .collect(),
            ..applied(P, old, new)
        }
    }

    fn one(block: BlockId) -> Contents {
        dry(Cell::single(block))
    }

    fn dry(cell: Cell) -> Contents {
        Contents {
            cell,
            fluid: BlockId::AIR,
        }
    }

    /// The server knows an edit it was sent twice by its number: those of the next land go on from there.
    #[test]
    fn a_land_left_takes_its_predictions_and_not_their_numbers() {
        let mut predicted = PredictedEdits::default();
        let first = predicted.predict(&applied(P, STONE, BlockId::AIR));
        predicted.leave_land();
        assert!(!predicted.is_waiting());
        assert_eq!(predicted.server_contents(P), None);
        assert!(predicted.acknowledge(first, None).is_empty());
        let next = predicted.predict(&applied(P, DIRT, BlockId::AIR));
        assert_eq!(next, first + 1);
    }

    #[test]
    fn accepted_edit_keeps_the_prediction() {
        let mut edits = PredictedEdits::default();
        let seq = edits.predict(&applied(P, STONE, BlockId::AIR));
        // The server's own BlockChanged comes first, under the prediction.
        assert!(!edits.server_changed(P, one(BlockId::AIR)));
        assert_eq!(edits.acknowledge(seq, None), [(P, one(BlockId::AIR))]);
        assert!(
            edits.server_changed(P, one(STONE)),
            "no prediction left on P"
        );
    }

    #[test]
    fn rejected_edit_restores_the_server_block() {
        let mut edits = PredictedEdits::default();
        let seq = edits.predict(&applied(P, BlockId::AIR, STONE));
        assert_eq!(
            edits.acknowledge(seq, Some((P, one(DIRT)))),
            [(P, one(DIRT))]
        );
    }

    #[test]
    fn a_cell_predicted_twice_waits_for_both_acks() {
        let mut edits = PredictedEdits::default();
        let first = edits.predict(&applied(P, STONE, BlockId::AIR));
        let second = edits.predict(&applied(P, BlockId::AIR, DIRT));
        assert_eq!(second, first + 1);
        // Someone else's change and the first edit's change: remembered, not shown.
        assert!(!edits.server_changed(P, one(BlockId::AIR)));
        assert_eq!(edits.acknowledge(first, None), []);
        assert!(!edits.server_changed(P, one(DIRT)));
        assert_eq!(edits.acknowledge(second, None), [(P, one(DIRT))]);
    }

    #[test]
    fn an_ack_ends_older_unanswered_predictions_and_unknown_acks_are_ignored() {
        let mut edits = PredictedEdits::default();
        let dropped = edits.predict(&applied(P, STONE, BlockId::AIR));
        let answered = edits.predict(&applied(Q, STONE, BlockId::AIR));
        assert_eq!(edits.acknowledge(answered + 7, None), []);
        let restored = edits.acknowledge(answered, None);
        assert_eq!(restored, [(P, one(STONE)), (Q, one(STONE))]);
        assert_eq!(edits.acknowledge(dropped, None), []);
    }

    /// An edit the server never answers ends by itself, with those before it
    /// and no other; a cell a later edit covers waits for that one, and an ack that comes at
    /// last changes nothing.
    #[test]
    fn an_edit_never_answered_ends_after_its_wait() {
        const LONGEST: Duration = Duration::from_secs(5);
        let mut edits = PredictedEdits::default();
        assert!(!edits.is_waiting());
        let first = edits.predict(&whole(&[Q], STONE, BlockId::AIR));
        edits.wait(Duration::from_secs(1));
        let second = edits.predict(&applied(P, STONE, BlockId::AIR));
        edits.wait(Duration::from_secs(1));
        let last = edits.predict(&applied(Q, BlockId::AIR, DIRT));
        edits.wait(Duration::from_millis(2_999));
        assert_eq!(edits.overdue(LONGEST), None);
        edits.wait(Duration::from_millis(1));
        assert_eq!(edits.overdue(LONGEST), Some(first));
        edits.wait(Duration::from_secs(1));
        assert_eq!(edits.overdue(LONGEST), Some(second), "and the first");
        assert_eq!(edits.acknowledge(second, None), [(P, one(STONE))]);
        assert_eq!(edits.overdue(LONGEST), None);
        assert_eq!(edits.pending(), 1);

        // Both acks at last, one of them a refusal.
        assert_eq!(edits.acknowledge(first, None), []);
        assert_eq!(edits.acknowledge(second, Some((P, one(DIRT)))), []);
        assert_eq!(edits.server_contents(Q), Some(one(STONE)));
        assert_eq!(edits.acknowledge(last, None), [(Q, one(STONE))]);
        assert!(!edits.is_waiting());
    }

    #[test]
    fn a_new_chunk_drops_its_predictions() {
        let mut edits = PredictedEdits::default();
        let seq = edits.predict(&applied(P, STONE, BlockId::AIR));
        edits.chunk_replaced(P.chunk());
        assert!(edits.server_changed(P, one(DIRT)));
        assert_eq!(edits.acknowledge(seq, None), []);
    }

    /// A mixed cell under a prediction (one of its slabs broken) comes back whole
    /// when the server refuses, and the server's mixed cell is shown once accepted.
    #[test]
    fn a_mixed_cell_is_kept_whole_under_a_prediction() {
        let mixed = Cell {
            first: STONE,
            second: DIRT,
        };
        let mut edits = PredictedEdits::default();
        let seq = edits.predict(&Applied {
            pos: P,
            old: mixed,
            new: Cell::single(STONE),
            old_fluid: BlockId::AIR,
            new_fluid: BlockId::AIR,
            others: Vec::new(),
        });
        assert_eq!(
            edits.acknowledge(seq, Some((P, dry(mixed)))),
            [(P, dry(mixed))]
        );
        let seq = edits.predict(&Applied {
            pos: P,
            old: Cell::single(STONE),
            new: mixed,
            old_fluid: BlockId::AIR,
            new_fluid: BlockId::AIR,
            others: Vec::new(),
        });
        assert!(!edits.server_changed(P, dry(mixed)));
        assert_eq!(edits.acknowledge(seq, None), [(P, dry(mixed))]);
    }

    /// ADR 0047: a fluid a prediction displaced comes back when the edit ends without
    /// the server having changed the cell.
    #[test]
    fn a_displaced_fluid_is_kept_under_a_prediction() {
        const FLUID: BlockId = BlockId(9);
        let wet = Contents {
            fluid: FLUID,
            ..one(BlockId::AIR)
        };
        let place = Applied {
            old_fluid: FLUID,
            ..applied(P, BlockId::AIR, STONE)
        };
        let mut edits = PredictedEdits::default();
        let seq = edits.predict(&place);
        assert_eq!(edits.server_contents(P), Some(wet));
        assert_eq!(edits.acknowledge(seq, None), [(P, wet)]);
        let seq = edits.predict(&place);
        assert!(!edits.server_changed(P, one(STONE)), "accepted: displaced");
        assert_eq!(edits.acknowledge(seq, None), [(P, one(STONE))]);
        assert_eq!(edits.server_contents(P), None);
    }

    /// ADR 0056: an edit of several cells is one prediction. A refusal names one cell, and the
    /// others come back as the server had them; an ack ends them all, but where a later edit
    /// covers one.
    #[test]
    fn an_edit_of_several_cells_ends_whole() {
        let mut edits = PredictedEdits::default();
        let seq = edits.predict(&whole(&[Q], BlockId::AIR, STONE));
        assert_eq!(edits.pending(), 1);
        assert!(!edits.server_changed(Q, one(DIRT)), "remembered");
        assert_eq!(
            edits.acknowledge(seq, Some((P, one(BlockId::AIR)))),
            [(P, one(BlockId::AIR)), (Q, one(DIRT))]
        );
        let first = edits.predict(&whole(&[Q], BlockId::AIR, STONE));
        let second = edits.predict(&applied(Q, STONE, DIRT));
        assert_eq!(edits.acknowledge(first, None), [(P, one(BlockId::AIR))]);
        assert_eq!(edits.server_contents(Q), Some(one(BlockId::AIR)));
        assert!(!edits.server_changed(Q, one(DIRT)));
        assert_eq!(edits.acknowledge(second, None), [(Q, one(DIRT))]);
    }

    /// The bound counts edits, whatever the cells each changes.
    #[test]
    fn the_bound_counts_edits() {
        let mut edits = PredictedEdits::default();
        let others: Vec<BlockPos> = (1..16).map(|y| BlockPos::new(1, 2 + y, 3)).collect();
        for _ in 1..MAX_PENDING_EDITS {
            edits.predict(&whole(&others, BlockId::AIR, STONE));
        }
        assert!(!edits.is_full());
        edits.predict(&whole(&others, BlockId::AIR, STONE));
        assert!(edits.is_full());
    }

    /// A chunk sent again ends the prediction in it alone: its other cells wait for the ack.
    #[test]
    fn a_new_chunk_drops_only_its_cells_of_an_edit() {
        let far = BlockPos::new(P.x, P.y - 32, P.z);
        let mut edits = PredictedEdits::default();
        let seq = edits.predict(&whole(&[far], BlockId::AIR, STONE));
        edits.chunk_replaced(P.chunk());
        assert!(edits.server_changed(P, one(DIRT)));
        assert!(!edits.server_changed(far, one(STONE)));
        assert_eq!(edits.acknowledge(seq, None), [(far, one(STONE))]);
    }

    #[test]
    fn seq_wraps() {
        let mut edits = PredictedEdits {
            next_seq: u32::MAX,
            ..default()
        };
        assert_eq!(edits.predict(&applied(P, STONE, BlockId::AIR)), u32::MAX);
        assert_eq!(edits.predict(&applied(Q, STONE, BlockId::AIR)), 0);
    }
}
