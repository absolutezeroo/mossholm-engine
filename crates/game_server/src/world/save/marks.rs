//! Whether all that was recorded by some moment is on disk ([`SaveMark`]): what a realm waits for before it closes, since
//! some of its rows are of no chunk (what its blocks owe, the land given its creatures) and nobody else asks after them.

use std::collections::VecDeque;

use game_persistence::RequestId;

use super::ChunkSaves;

/// All that the saves were told of by then.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct SaveMark(
    /// The turn the rows of that moment were to be taken in.
    u64,
);

/// The turns the tick's rows were taken in, one a batch, and those whose batch is on its way.
#[derive(Debug, Default)]
pub(super) struct Turns {
    /// How many there were.
    taken: u64,
    /// Each request that was not answered yet, in order, with how many turns had been taken when it went. A batch the full
    /// queue refuses goes before another turn is taken: none is between two of these.
    sent: VecDeque<(RequestId, u64)>,
}

impl Turns {
    pub(super) fn take(&mut self) {
        self.taken += 1;
    }

    pub(super) fn sent(&mut self, id: RequestId) {
        self.sent.push_back((id, self.taken));
    }

    pub(super) fn answered(&mut self, id: RequestId) {
        self.sent.retain(|&(sent, _)| sent != id);
    }
}

impl ChunkSaves {
    /// What is recorded by now.
    pub(crate) fn mark(&self) -> SaveMark {
        SaveMark(self.turns.taken + 1)
    }

    /// Whether the writer confirmed all that was recorded by `mark`. Never once the saves halted: what was lost is not told.
    pub(crate) fn is_kept(&self, SaveMark(turn): SaveMark) -> bool {
        // A batch that waits for room is that of the last turn.
        let waits = self.carry.is_some() && turn == self.turns.taken;
        let on_its_way = (self.turns.sent.iter()).any(|&(_, last)| last <= turn);
        !self.halted && self.turns.taken >= turn && !waits && !on_its_way
    }
}
