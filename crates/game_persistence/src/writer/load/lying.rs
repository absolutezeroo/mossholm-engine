//! The stacks lying in one chunk (ADR 0091), read on the chunk readers' queue once the chunk is in memory.
//! The server knows from the opening which chunks have some and asks for no other. The tick starts a load
//! without waiting ([`ChunkLoads::try_load_lying`]) and polls it, as a container's.

use std::collections::BTreeMap;

use async_channel::{Receiver, TryRecvError, TrySendError};
use sqlx::Connection;
use sqlx::sqlite::SqliteConnection;

use super::{ChunkLoads, LoadRequest, TryLoadError};
use crate::item::{LYING, LyingRow, MAX_LYING_STACKS, StoredLying, place_from_db, stacks_of};
use crate::{ChunkKey, DbError};

/// The answer to one load: the chunk's stacks in slot order. [`DbError::Corrupt`]: rows this build cannot
/// read, the chunk's stacks are then left as they are and never taken for none. [`DbError::Closed`]: the
/// database stopped. Any other error is transient.
pub type LyingLoadAnswer = Result<Vec<StoredLying>, DbError>;

/// A load on its way. Dropping it gives the answer up.
#[derive(Debug)]
#[must_use = "dropping a pending load gives its answer up"]
pub struct PendingLyingLoad {
    answer: Receiver<LyingLoadAnswer>,
}

impl PendingLyingLoad {
    /// The answer if it came, else the load itself back (still pending). Never waits.
    pub fn try_answer(self) -> Result<LyingLoadAnswer, Self> {
        match self.answer.try_recv() {
            Ok(answer) => Ok(answer),
            Err(TryRecvError::Empty) => Err(self),
            Err(TryRecvError::Closed) => Ok(Err(DbError::Closed)),
        }
    }
}

impl ChunkLoads {
    /// Starts loading the stacks lying in `chunk` without waiting: for a system (INV-09). Never for a chunk
    /// with writes that are not committed.
    pub fn try_load_lying(&self, chunk: ChunkKey) -> Result<PendingLyingLoad, TryLoadError> {
        let (reply, answer) = async_channel::bounded(1);
        match self.requests.try_send(LoadRequest::Lying { chunk, reply }) {
            Ok(()) => Ok(PendingLyingLoad { answer }),
            Err(TrySendError::Full(_)) => Err(TryLoadError::Full),
            Err(TrySendError::Closed(_)) => Err(TryLoadError::Closed),
        }
    }
}

/// The stacks of `chunk` and where each lies, both from one snapshot.
pub(super) async fn load(connection: &mut SqliteConnection, chunk: ChunkKey) -> LyingLoadAnswer {
    let mut tx = connection.begin().await?;
    let stacks = stacks_of(&mut tx, (LYING, chunk.get()), MAX_LYING_STACKS).await?;
    // At most one row a stack, whose number is bounded above.
    let rows: Vec<(i64, i64, i64, i64, Option<i64>, Option<i64>)> = sqlx::query_as(
        "SELECT lying.item_id, lying.x, lying.y, lying.z, lying.ticks_left, lying.gathered \
         FROM item JOIN lying ON lying.item_id = item.item_id \
         WHERE item.owner_kind = ?1 AND item.owner_id = ?2",
    )
    .bind(LYING)
    .bind(chunk.get())
    .fetch_all(&mut *tx)
    .await?;
    tx.commit().await?;
    let mut places: BTreeMap<u64, LyingRow> = rows
        .into_iter()
        .filter_map(|(item, x, y, z, left, gathered)| {
            Some((u64::try_from(item).ok()?, (x, y, z, left, gathered)))
        })
        .collect();
    Ok(stacks
        .into_iter()
        .map(|stack| {
            let place = places.remove(&stack.item.get()).and_then(place_from_db);
            StoredLying { stack, place }
        })
        .collect())
}
