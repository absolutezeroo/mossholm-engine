//! The integrated server's decisions on the host's edits (single player, owner's audit V3,
//! D12 O02-c): why it refused an edit and what it read when it decided, which the wire does
//! not carry (`EditResult::Rejected` names a cell, never a reason). The `game` binary's server
//! thread publishes each decision on its host's link into a bounded mailbox
//! ([`edit_decisions_feed`]); the client reads it once per frame into the block inspector's
//! [`EditTrace`](crate::net::edit_trace::EditTrace). Against a remote server nothing is
//! published, and the inspector says the reason is unknown.
//!
//! The mailbox never blocks either thread (`try_lock` on both sides) and holds at most
//! [`MAX_PENDING_DECISIONS`]: the host edits a few times a second, so a full one means the
//! client stopped reading; the oldest decisions go first and are counted.
//!
//! The decision is the client's own type: `game_client` may not depend on `game_server`
//! (`cargo xtask deps-check`); the `game` binary converts the server's.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard, TryLockError};

use bevy::prelude::*;
use game_voxel::{BlockPos, Cell};

use crate::net::edit_trace::EditTrace;

/// Decisions the mailbox holds before dropping the oldest.
pub const MAX_PENDING_DECISIONS: usize = 64;

/// What the server read when it decided: the cell the edit changes (once its reach was
/// checked: never a cell beyond it), what that cell held then, and its chunk's revision then.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ObservedCell {
    pub pos: BlockPos,
    pub cell: Cell,
    pub revision: Option<u32>,
}

/// The server's decision on the host's edit `seq`.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ServerEditDecision {
    pub seq: u32,
    /// `None` when accepted; else the server's reason, in its words.
    pub refusal: Option<String>,
    pub observed: Option<ObservedCell>,
}

#[derive(Debug, Default)]
struct Mailbox {
    decisions: VecDeque<ServerEditDecision>,
    dropped: u64,
}

impl Mailbox {
    fn push(&mut self, decision: ServerEditDecision) {
        if self.decisions.len() >= MAX_PENDING_DECISIONS {
            self.decisions.pop_front();
            self.dropped = self.dropped.saturating_add(1);
        }
        self.decisions.push_back(decision);
    }
}

type Slot = Arc<Mutex<Mailbox>>;

/// A new mailbox: the publisher goes to the server thread, the feed to the client app (a
/// resource, read by [`read_edit_decisions`]).
pub fn edit_decisions_feed() -> (EditDecisionPublisher, EditDecisionFeed) {
    let slot = Slot::default();
    (
        EditDecisionPublisher {
            slot: Arc::clone(&slot),
            held: Mailbox::default(),
        },
        EditDecisionFeed { slot },
    )
}

/// The server thread's end of the mailbox. `Send` and `Sync`: it moves into the server's
/// decision sink.
#[derive(Debug)]
pub struct EditDecisionPublisher {
    slot: Slot,
    /// Decisions that found the mailbox locked by the reader: sent with the next one.
    held: Mailbox,
}

impl EditDecisionPublisher {
    /// Puts `decision` in the mailbox. Never blocks: if the client is reading at that very
    /// moment, it is kept (bounded) and goes out with the next one.
    pub fn publish(&mut self, decision: ServerEditDecision) {
        self.held.push(decision);
        if let Some(mut slot) = try_lock(&self.slot) {
            slot.dropped = slot.dropped.saturating_add(self.held.dropped);
            self.held.dropped = 0;
            for decision in self.held.decisions.drain(..) {
                slot.push(decision);
            }
        }
    }
}

/// The client's end of the mailbox, a resource of the client app.
#[derive(Resource, Debug)]
pub struct EditDecisionFeed {
    slot: Slot,
}

impl EditDecisionFeed {
    /// The decisions published since the last call, oldest first, and how many were dropped
    /// unread. Never blocks: if the server is publishing at that very moment, nothing (read
    /// next frame).
    pub fn take(&self) -> (Vec<ServerEditDecision>, u64) {
        try_lock(&self.slot).map_or_else(
            || (Vec::new(), 0),
            |mut slot| {
                let dropped = std::mem::take(&mut slot.dropped);
                (slot.decisions.drain(..).collect(), dropped)
            },
        )
    }
}

/// The lock if free. A poisoned lock is taken all the same: under it only whole decisions are
/// pushed or drained.
fn try_lock(slot: &Slot) -> Option<MutexGuard<'_, Mailbox>> {
    match slot.try_lock() {
        Ok(guard) => Some(guard),
        Err(TryLockError::Poisoned(poisoned)) => Some(poisoned.into_inner()),
        Err(TryLockError::WouldBlock) => None,
    }
}

/// Moves the integrated server's new decisions into the [`EditTrace`] (registered by
/// `net::plugin`, so headless clients too; runs while the feed exists: the `game` binary
/// inserts it with each session).
pub fn read_edit_decisions(feed: Res<'_, EditDecisionFeed>, mut trace: ResMut<'_, EditTrace>) {
    let (decisions, dropped) = feed.take();
    if dropped > 0 {
        debug!(dropped, "integrated server edit decisions dropped unread");
    }
    for decision in decisions {
        trace.confirm(decision);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decision(seq: u32) -> ServerEditDecision {
        ServerEditDecision {
            seq,
            refusal: None,
            observed: None,
        }
    }

    #[test]
    fn decisions_arrive_in_order_and_a_full_mailbox_drops_the_oldest() {
        let (mut publisher, feed) = edit_decisions_feed();
        for seq in 0..3 {
            publisher.publish(decision(seq));
        }
        let (taken, dropped) = feed.take();
        assert_eq!(taken.iter().map(|d| d.seq).collect::<Vec<_>>(), [0, 1, 2]);
        assert_eq!(dropped, 0);
        let past = u32::try_from(MAX_PENDING_DECISIONS).unwrap() + 2;
        for seq in 0..past {
            publisher.publish(decision(seq));
        }
        let (taken, dropped) = feed.take();
        assert_eq!(taken.len(), MAX_PENDING_DECISIONS);
        assert_eq!(taken.first().map(|d| d.seq), Some(2));
        assert_eq!(dropped, 2);
        assert_eq!(feed.take(), (Vec::new(), 0));
    }

    #[test]
    fn a_decision_published_while_the_reader_holds_the_lock_comes_next_time() {
        let (mut publisher, feed) = edit_decisions_feed();
        {
            let _reading = feed.slot.lock().unwrap();
            publisher.publish(decision(1));
        }
        assert_eq!(feed.take().0, []);
        publisher.publish(decision(2));
        assert_eq!(
            feed.take().0.iter().map(|d| d.seq).collect::<Vec<_>>(),
            [1, 2]
        );
    }
}
