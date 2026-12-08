//! Predicted block edits (ADR 0014, Minecraft's sequence model): the client applies its edit
//! at once, sends it with an increasing `seq`, and keeps the prediction until the server
//! acknowledges that `seq`. Meanwhile, a server change to a predicted cell is remembered, not
//! shown; once no prediction covers the cell, the client shows the server's block.
//!
//! On the ordered `World` channel the server sends an edit's `BlockChanged` before its
//! `EditAck`, so after an accepted ack the remembered block *is* the prediction (nothing
//! flickers), and after a rejected one it is the server's block (the prediction is undone).
//! Lives outside `FixedMain`: lightyear's rollback replays `FixedMain` (ADR 0014).

use std::collections::{HashMap, VecDeque};

use bevy::prelude::*;
use game_protocol::EditResult;
use game_sim::Applied;
use game_voxel::{BlockId, BlockPos, ChunkPos};

/// Edits awaiting their ack. The client's cooldown allows one edit per 6 ticks, so a full
/// list means the server stopped answering: the client stops predicting.
pub const MAX_PENDING_EDITS: usize = 64;

#[derive(Resource, Default, Debug)]
pub struct PredictedEdits {
    next_seq: u32,
    /// `(seq, cell)` in send order, so in ack order.
    pending: VecDeque<(u32, BlockPos)>,
    /// The server's block under each predicted cell.
    server: HashMap<BlockPos, BlockId>,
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
    pub fn predict(&mut self, applied: Applied) -> u32 {
        let seq = self.next_seq;
        self.next_seq = seq.wrapping_add(1);
        // Under an older prediction, `old` is predicted too: keep the server's block.
        self.server.entry(applied.pos).or_insert(applied.old);
        self.pending.push_back((seq, applied.pos));
        seq
    }

    /// The server set `pos` to `block`: whether the world should show it now (`false` while
    /// a prediction covers `pos`; the block is remembered for when it ends).
    pub fn server_changed(&mut self, pos: BlockPos, block: BlockId) -> bool {
        match self.server.get_mut(&pos) {
            Some(known) => {
                *known = block;
                false
            }
            None => true,
        }
    }

    /// The server answered `seq`: ends it and every older prediction (an older one without
    /// ack was dropped by the server's per-frame cap). Returns the cells no prediction covers
    /// any more, with the server's block to show there. An unknown `seq` changes nothing.
    pub fn acknowledge(&mut self, seq: u32, result: EditResult) -> Vec<(BlockPos, BlockId)> {
        let Some(last) = self.pending.iter().position(|&(s, _)| s == seq) else {
            return Vec::new();
        };
        if let EditResult::Rejected { pos, actual } = result
            && let Some(known) = self.server.get_mut(&pos)
        {
            *known = actual;
        }
        let ended: Vec<BlockPos> = self.pending.drain(..=last).map(|(_, pos)| pos).collect();
        ended
            .into_iter()
            .filter(|pos| !self.pending.iter().any(|(_, p)| p == pos))
            // `remove`: a cell predicted twice is restored once.
            .filter_map(|pos| self.server.remove(&pos).map(|block| (pos, block)))
            .collect()
    }

    /// The server replaced or unloaded `chunk`: its content wins over the predictions there,
    /// whose acks will then be ignored.
    pub fn chunk_replaced(&mut self, chunk: ChunkPos) {
        self.pending.retain(|(_, pos)| pos.chunk() != chunk);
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
        Applied { pos, old, new }
    }

    #[test]
    fn accepted_edit_keeps_the_prediction() {
        let mut edits = PredictedEdits::default();
        let seq = edits.predict(applied(P, STONE, BlockId::AIR));
        // The server's own BlockChanged comes first, under the prediction.
        assert!(!edits.server_changed(P, BlockId::AIR));
        assert_eq!(
            edits.acknowledge(seq, EditResult::Accepted),
            [(P, BlockId::AIR)]
        );
        assert!(edits.server_changed(P, STONE), "no prediction left on P");
    }

    #[test]
    fn rejected_edit_restores_the_server_block() {
        let mut edits = PredictedEdits::default();
        let seq = edits.predict(applied(P, BlockId::AIR, STONE));
        let rejected = EditResult::Rejected {
            pos: P,
            actual: DIRT,
        };
        assert_eq!(edits.acknowledge(seq, rejected), [(P, DIRT)]);
    }

    #[test]
    fn a_cell_predicted_twice_waits_for_both_acks() {
        let mut edits = PredictedEdits::default();
        let first = edits.predict(applied(P, STONE, BlockId::AIR));
        let second = edits.predict(applied(P, BlockId::AIR, DIRT));
        assert_eq!(second, first + 1);
        // Someone else's change and the first edit's change: remembered, not shown.
        assert!(!edits.server_changed(P, BlockId::AIR));
        assert_eq!(edits.acknowledge(first, EditResult::Accepted), []);
        assert!(!edits.server_changed(P, DIRT));
        assert_eq!(edits.acknowledge(second, EditResult::Accepted), [(P, DIRT)]);
    }

    #[test]
    fn an_ack_ends_older_unanswered_predictions_and_unknown_acks_are_ignored() {
        let mut edits = PredictedEdits::default();
        let dropped = edits.predict(applied(P, STONE, BlockId::AIR));
        let answered = edits.predict(applied(Q, STONE, BlockId::AIR));
        assert_eq!(edits.acknowledge(answered + 7, EditResult::Accepted), []);
        let restored = edits.acknowledge(answered, EditResult::Accepted);
        assert_eq!(restored, [(P, STONE), (Q, STONE)]);
        assert_eq!(edits.acknowledge(dropped, EditResult::Accepted), []);
    }

    #[test]
    fn a_new_chunk_drops_its_predictions() {
        let mut edits = PredictedEdits::default();
        let seq = edits.predict(applied(P, STONE, BlockId::AIR));
        edits.chunk_replaced(P.chunk());
        assert!(edits.server_changed(P, DIRT));
        assert_eq!(edits.acknowledge(seq, EditResult::Accepted), []);
    }

    #[test]
    fn seq_wraps() {
        let mut edits = PredictedEdits {
            next_seq: u32::MAX,
            ..default()
        };
        assert_eq!(edits.predict(applied(P, STONE, BlockId::AIR)), u32::MAX);
        assert_eq!(edits.predict(applied(Q, STONE, BlockId::AIR)), 0);
    }
}
