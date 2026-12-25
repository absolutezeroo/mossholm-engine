//! The item ids this run may give (INV-25, ADR 0024): blocks the world database reserved by a
//! committed transaction, the next one asked for before the current one runs out. A block not
//! used up when the server stops is lost, never given again.

use std::collections::VecDeque;
use std::num::NonZeroU32;
use std::ops::Range;

use bevy::prelude::*;
use game_persistence::{DbClient, DbError, Outcome, Reply, Request, RequestId};
use game_protocol::ItemId;

use crate::world::WorldDatabase;

/// Ids in one block, and the fewest left before the next is asked for: not settings, a matter
/// between the server and its database.
const BLOCK: NonZeroU32 = NonZeroU32::MIN.saturating_add(4095);
const LOW: u64 = 1024;
/// After a refused block, the passes before it is asked for again (30 a second: 10 s), so that a
/// database that keeps refusing is not asked, and logged, at every tick.
const RETRY_PASSES: u32 = 300;

/// Never `init_resource` it in a plugin: with a world database it must start at a block the
/// database reserved (`LoadedWorld::item_ids`).
#[derive(Resource, Debug)]
pub struct ItemIds {
    /// Reserved and not given, in the order they are given.
    blocks: VecDeque<Range<u64>>,
    /// The request for the next block, not answered yet.
    asked: Option<RequestId>,
    /// Passes left before asking again after a refusal.
    wait: u32,
}

impl Default for ItemIds {
    /// A world without a database (tests): ids from 1, in memory.
    fn default() -> Self {
        Self::of(1..u64::MAX)
    }
}

impl ItemIds {
    /// From a block of the world database reserved now. Blocking: at start-up only.
    pub fn reserve(client: &mut DbClient) -> Result<Self, DbError> {
        client
            .reserve_item_ids_blocking(BLOCK)
            .map(|first| Self::of(block(first)))
    }

    pub(super) fn of(ids: Range<u64>) -> Self {
        Self {
            blocks: VecDeque::from([ids]),
            asked: None,
            wait: 0,
        }
    }

    /// The next id, never given before; `None` when the blocks ran out.
    pub(crate) fn allocate(&mut self) -> Option<ItemId> {
        loop {
            let block = self.blocks.front_mut()?;
            if let Some(id) = block.next() {
                return ItemId::new(id);
            }
            self.blocks.pop_front();
        }
    }

    fn low(&self) -> bool {
        let left: u64 = self
            .blocks
            .iter()
            .map(|block| block.end.saturating_sub(block.start))
            .fold(0, u64::saturating_add);
        left < LOW
    }

    /// Takes `reply` if it answers the request for a block.
    pub(crate) fn on_reply(&mut self, reply: &Reply) -> bool {
        if self.asked != Some(reply.id) {
            return false;
        }
        self.asked = None;
        match &reply.result {
            Ok(Outcome::ItemIds(first)) => self.blocks.push_back(block(*first)),
            Ok(other) => {
                self.wait = RETRY_PASSES;
                error!(?other, "the world database answered no item ids");
            }
            Err(e) => {
                self.wait = RETRY_PASSES;
                error!(error = %e, "no new item ids: items run out with the last block");
            }
        }
        true
    }

    /// Whether the next block is asked for now; counts the wait after a refusal down.
    fn asks(&mut self) -> bool {
        if self.wait > 0 {
            self.wait -= 1;
            return false;
        }
        self.asked.is_none() && self.low()
    }
}

fn block(first: ItemId) -> Range<u64> {
    first.get()..first.get().saturating_add(u64::from(BLOCK.get()))
}

/// Asks the database for the next block when few ids are left (never waiting: the answer comes
/// with the replies of a later tick).
pub(super) fn refill_item_ids(
    ids: Option<ResMut<'_, ItemIds>>,
    database: Option<ResMut<'_, WorldDatabase>>,
) {
    let (Some(mut ids), Some(mut database)) = (ids, database) else {
        return;
    };
    if !ids.asks() {
        return;
    }
    let count = BLOCK;
    // A full queue: asked again at the next tick.
    if let Ok(id) = database.0.try_send(Request::ReserveItemIds { count }) {
        ids.asked = Some(id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_come_from_the_blocks_in_order_and_the_answer_to_the_request_adds_one() {
        let mut ids = ItemIds::of(5..7);
        assert!(ids.low());
        assert_eq!(ids.allocate(), ItemId::new(5));
        assert_eq!(ids.allocate(), ItemId::new(6));
        assert_eq!(ids.allocate(), None);

        ids.asked = Some(RequestId(9));
        let answer = |request: u64| Reply {
            id: RequestId(request),
            result: Ok(Outcome::ItemIds(ItemId::new(100).unwrap())),
        };
        assert!(!ids.on_reply(&answer(8)));
        assert_eq!(ids.allocate(), None);
        assert!(ids.on_reply(&answer(9)));
        assert!(!ids.on_reply(&answer(9)), "answered once");
        assert_eq!(ids.allocate(), ItemId::new(100));
        assert!(!ids.low());
    }

    #[test]
    fn a_refused_block_is_asked_again_only_after_a_wait() {
        let mut ids = ItemIds::of(1..2);
        assert!(ids.asks());
        ids.asked = Some(RequestId(1));
        assert!(!ids.asks(), "one request at a time");
        let refused = Reply {
            id: RequestId(1),
            result: Err(DbError::Closed),
        };
        assert!(ids.on_reply(&refused));
        for _ in 0..RETRY_PASSES {
            assert!(!ids.asks());
        }
        assert!(ids.asks());
    }
}
