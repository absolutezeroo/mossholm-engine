//! The block inspector's history of the local player's edits (owner's audit V3, D12 O02-b):
//! for each click, what the client predicted (and, for a placement, every step of the shared
//! resolver, `game_sim::try_edit_traced`) and what the server answered, kept apart. The
//! prediction is always labelled as one; the server's answer is "unknown" until its ack
//! arrives, and its reason is not on the wire (`EditResult::Rejected` names the cell, never
//! why): only single player's integrated server tells it, through
//! [`crate::edit_decisions`] ([`TracedEdit::confirmed`]). Never present a client hypothesis
//! as a confirmed reason.
//!
//! Bounded ([`EditTrace::capacity`], `DebugSettings::edit_trace`, 0 = off): the oldest entry
//! goes when a new one comes. Separate from `PredictedEdits`, which decides what the world
//! shows: the trace only reads what happened, so turning it off changes nothing else.

use std::collections::VecDeque;

use bevy::prelude::*;
use game_sim::{Applied, Edit, EditError, PlaceStep};
use game_voxel::{BlockPos, Cell, ChunkPos};

use crate::debug::DebugSettings;
use crate::debug::edit_decisions::ServerEditDecision;

/// What the server said of a traced edit, as far as this client knows.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ServerAnswer {
    /// Refused by the client's own rules: never sent.
    NotSent,
    /// Sent, no answer yet: the server's verdict is unknown.
    Awaiting,
    Accepted,
    /// Refused; the server's cell there afterwards (read after its whole frame, air when this
    /// client does not hold the chunk). The reason is not on the wire.
    Rejected {
        pos: BlockPos,
        actual: Cell,
    },
    /// A later edit's ack came first, or none came in
    /// `ConnectionSettings::edit_answer_timeout_ms`: the server presumably dropped this one
    /// unanswered (its per-frame cap of edit requests).
    NoAnswer,
    /// The server sent the chunk again (or unloaded it) before answering: its content
    /// replaced the prediction, and the ack, if it comes, changes nothing.
    ChunkReplaced,
}

/// One click of the local player, traced.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct TracedEdit {
    /// The simulation tick of the prediction.
    pub tick: u32,
    pub edit: Edit,
    /// The `seq` it was sent with; `None` when the client's own rules refused it.
    pub seq: Option<u32>,
    /// The client's prediction (`game_sim::try_edit_traced`, the server's rules on the
    /// client's world).
    pub prediction: Result<Applied, EditError>,
    /// A placement's resolver steps, in order (empty for other edits).
    pub steps: Vec<PlaceStep>,
    /// The revision this client held of the predicted cell's chunk when it predicted.
    pub held_revision: Option<u32>,
    pub answer: ServerAnswer,
    /// The integrated server's own decision (single player only): its reason and what it
    /// read when it decided.
    pub confirmed: Option<ServerEditDecision>,
}

/// The local player's last edits, oldest first. Reset with the session (its capacity kept).
#[derive(Resource, Debug)]
pub struct EditTrace {
    entries: VecDeque<TracedEdit>,
    capacity: usize,
}

impl FromWorld for EditTrace {
    /// The capacity of `DebugSettings::edit_trace` (its default without the settings).
    fn from_world(world: &mut World) -> Self {
        let capacity = world
            .get_resource::<DebugSettings>()
            .map_or_else(|| DebugSettings::default().edit_trace, |s| s.edit_trace);
        Self::with_capacity(capacity)
    }
}

impl EditTrace {
    #[must_use]
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            entries: VecDeque::with_capacity(capacity),
            capacity,
        }
    }

    /// Whether edits are traced at all (a capacity of 0 turns the trace off).
    #[must_use]
    pub fn enabled(&self) -> bool {
        self.capacity > 0
    }

    /// The traced edits, oldest first.
    pub fn entries(&self) -> impl DoubleEndedIterator<Item = &TracedEdit> + ExactSizeIterator {
        self.entries.iter()
    }

    /// Keeps `entry`, dropping the oldest past the capacity; nothing when off.
    pub fn record(&mut self, entry: TracedEdit) {
        if !self.enabled() {
            return;
        }
        while self.entries.len() >= self.capacity {
            self.entries.pop_front();
        }
        self.entries.push_back(entry);
    }

    /// The server answered `seq`: refused with the cell `refused` names, or accepted (`None`).
    /// Edits sent before it and still awaiting were dropped unanswered (the server answers in
    /// order). An entry whose chunk was sent again, or given up ([`Self::given_up`]), learns the
    /// answer that comes at last.
    pub fn answered(&mut self, seq: u32, refused: Option<(BlockPos, Cell)>) {
        let Some(index) = self.entries.iter().position(|entry| entry.seq == Some(seq)) else {
            return;
        };
        self.unanswered_before(index);
        if let Some(entry) = self.entries.get_mut(index)
            && matches!(
                entry.answer,
                ServerAnswer::Awaiting | ServerAnswer::ChunkReplaced | ServerAnswer::NoAnswer
            )
        {
            entry.answer = match refused {
                None => ServerAnswer::Accepted,
                Some((pos, actual)) => ServerAnswer::Rejected { pos, actual },
            };
        }
    }

    /// The client waits no longer for the answer to `seq`, nor to the edits sent before it.
    pub fn given_up(&mut self, seq: u32) {
        if let Some(index) = self.entries.iter().position(|entry| entry.seq == Some(seq)) {
            self.unanswered_before(index + 1);
        }
    }

    /// The first `count` entries, if still awaiting, got no answer.
    fn unanswered_before(&mut self, count: usize) {
        for entry in self.entries.iter_mut().take(count) {
            if entry.answer == ServerAnswer::Awaiting {
                entry.answer = ServerAnswer::NoAnswer;
            }
        }
    }

    /// The server sent `chunk` again or unloaded it: the predictions there awaiting an answer
    /// are replaced by its content (as `PredictedEdits::chunk_replaced` drops them). An edit is
    /// where the cell it names is.
    pub fn chunk_replaced(&mut self, chunk: ChunkPos) {
        for entry in &mut self.entries {
            if entry.answer == ServerAnswer::Awaiting
                && let Ok(applied) = &entry.prediction
                && applied.pos.chunk() == chunk
            {
                entry.answer = ServerAnswer::ChunkReplaced;
            }
        }
    }

    /// The integrated server's decision on `decision.seq`, kept with that edit.
    pub fn confirm(&mut self, decision: ServerEditDecision) {
        if let Some(entry) = self
            .entries
            .iter_mut()
            .find(|entry| entry.seq == Some(decision.seq))
        {
            entry.confirmed = Some(decision);
        }
    }

    /// Forgets every entry (a new session), keeping the capacity.
    pub fn clear(&mut self) {
        self.entries.clear();
    }
}

/// Empties the trace when the session ends (`SessionReset`): the next session's `seq`s start
/// again at 0.
pub fn clear_edit_trace(trace: Option<ResMut<'_, EditTrace>>) {
    if let Some(mut trace) = trace {
        trace.clear();
    }
}

#[cfg(test)]
mod tests {
    use game_voxel::BlockId;

    use super::*;

    const STONE: BlockId = BlockId(1);
    const P: BlockPos = BlockPos::new(1, 2, 3);

    fn sent(seq: u32, pos: BlockPos) -> TracedEdit {
        TracedEdit {
            tick: 0,
            edit: Edit::Break { block: pos },
            seq: Some(seq),
            prediction: Ok(Applied {
                pos,
                old: Cell::single(STONE),
                new: Cell::single(BlockId::AIR),
                old_fluid: BlockId::AIR,
                new_fluid: BlockId::AIR,
                others: Vec::new(),
            }),
            steps: Vec::new(),
            held_revision: None,
            answer: ServerAnswer::Awaiting,
            confirmed: None,
        }
    }

    fn answers(trace: &EditTrace) -> Vec<ServerAnswer> {
        trace.entries().map(|entry| entry.answer).collect()
    }

    #[test]
    fn an_answer_settles_its_edit_and_the_older_unanswered_ones() {
        let mut trace = EditTrace::with_capacity(8);
        for seq in 0..3 {
            trace.record(sent(seq, P));
        }
        trace.answered(1, Some((P, Cell::single(STONE))));
        assert_eq!(
            answers(&trace),
            [
                ServerAnswer::NoAnswer,
                ServerAnswer::Rejected {
                    pos: P,
                    actual: Cell::single(STONE)
                },
                ServerAnswer::Awaiting,
            ]
        );
        trace.answered(2, None);
        assert_eq!(answers(&trace)[2], ServerAnswer::Accepted);
        // An answer to nothing traced changes nothing.
        trace.answered(77, None);
        assert_eq!(answers(&trace)[2], ServerAnswer::Accepted);
    }

    /// Audit CLIENT-05: given up, an edit and those before it had no answer; one that comes at
    /// last is still told.
    #[test]
    fn an_edit_given_up_had_no_answer_until_one_comes() {
        let mut trace = EditTrace::with_capacity(8);
        for seq in 0..3 {
            trace.record(sent(seq, P));
        }
        trace.given_up(77);
        assert_eq!(answers(&trace), [ServerAnswer::Awaiting; 3]);
        trace.given_up(1);
        assert_eq!(
            answers(&trace),
            [
                ServerAnswer::NoAnswer,
                ServerAnswer::NoAnswer,
                ServerAnswer::Awaiting
            ]
        );
        trace.answered(1, None);
        assert_eq!(
            answers(&trace),
            [
                ServerAnswer::NoAnswer,
                ServerAnswer::Accepted,
                ServerAnswer::Awaiting
            ]
        );
    }

    #[test]
    fn a_chunk_sent_again_replaces_the_awaiting_predictions_in_it_only() {
        let far = BlockPos::new(100, 2, 3);
        let mut trace = EditTrace::with_capacity(8);
        trace.record(sent(0, P));
        trace.record(sent(1, far));
        trace.chunk_replaced(P.chunk());
        assert_eq!(
            answers(&trace),
            [ServerAnswer::ChunkReplaced, ServerAnswer::Awaiting]
        );
        // Its ack still tells what the server decided.
        trace.answered(0, None);
        assert_eq!(answers(&trace)[0], ServerAnswer::Accepted);
    }

    #[test]
    fn the_trace_is_bounded_and_off_at_zero() {
        let mut trace = EditTrace::with_capacity(2);
        for seq in 0..5 {
            trace.record(sent(seq, P));
        }
        let seqs: Vec<_> = trace.entries().map(|entry| entry.seq).collect();
        assert_eq!(seqs, [Some(3), Some(4)]);
        let mut off = EditTrace::with_capacity(0);
        off.record(sent(0, P));
        assert!(!off.enabled());
        assert_eq!(off.entries().len(), 0);
    }

    #[test]
    fn a_confirmed_decision_goes_to_its_edit() {
        let mut trace = EditTrace::with_capacity(4);
        trace.record(sent(4, P));
        let decision = ServerEditDecision {
            seq: 4,
            refusal: Some("target cell is occupied".to_owned()),
            observed: None,
        };
        trace.confirm(decision.clone());
        assert_eq!(
            trace.entries().next().and_then(|e| e.confirmed.clone()),
            Some(decision)
        );
    }
}
