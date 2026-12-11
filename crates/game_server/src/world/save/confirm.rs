//! Which saves the writer has not confirmed yet: each chunk with a journal row or a checkpoint
//! recorded and not confirmed, and each `CommitTick` request not answered yet with the chunks
//! it carries. A chunk's entry is cleared only by the confirmation of the request carrying its
//! latest save (the writer is FIFO: every earlier request is confirmed too).

use std::collections::BTreeMap;

use game_persistence::RequestId;
use game_voxel::ChunkPos;

#[derive(Debug, Default)]
pub(super) struct Confirmations {
    /// Chunks with a journal row or a checkpoint the writer has not confirmed: `None` until
    /// the batch holding it is sent, then the `CommitTick` carrying its latest save. Entries
    /// stay after a halt: never confirmed, so never unloaded.
    unconfirmed: BTreeMap<ChunkPos, Option<RequestId>>,
    /// `CommitTick` requests not answered yet, with the chunks each one carries.
    commits: BTreeMap<RequestId, Vec<ChunkPos>>,
}

impl Confirmations {
    /// A save of `pos` was recorded and is not sent yet.
    pub(super) fn recorded(&mut self, pos: ChunkPos) {
        self.unconfirmed.insert(pos, None);
    }

    /// Request `id` was sent with the latest save of each of `chunks`: only its
    /// confirmation clears them.
    pub(super) fn sent(&mut self, id: RequestId, chunks: Vec<ChunkPos>) {
        for &pos in &chunks {
            self.unconfirmed.insert(pos, Some(id));
        }
        self.commits.insert(id, chunks);
    }

    /// Request `id` was answered: it is no longer in flight. Returns its chunks if it was one
    /// of these commits (`None`: a reply to someone else's request).
    pub(super) fn answered(&mut self, id: RequestId) -> Option<Vec<ChunkPos>> {
        self.commits.remove(&id)
    }

    /// Request `id`, carrying `chunks`, committed: clears those whose latest save it carried
    /// (a later request may carry a newer save of a chunk: only its confirmation clears it).
    pub(super) fn confirmed(&mut self, id: RequestId, chunks: Vec<ChunkPos>) {
        for pos in chunks {
            if self.unconfirmed.get(&pos) == Some(&Some(id)) {
                self.unconfirmed.remove(&pos);
            }
        }
    }

    /// Something of `pos` is not confirmed yet.
    pub(super) fn contains(&self, pos: ChunkPos) -> bool {
        self.unconfirmed.contains_key(&pos)
    }

    /// `CommitTick` requests not answered yet.
    pub(super) fn in_flight(&self) -> usize {
        self.commits.len()
    }

    /// Forgets the unconfirmed chunks (no world database: nothing waits for a save). The
    /// requests in flight stay.
    pub(super) fn clear_unconfirmed(&mut self) {
        self.unconfirmed.clear();
    }

    /// `pos`'s entry: `None` if confirmed, `Some(None)` if recorded and not sent,
    /// `Some(Some(id))` if sent with request `id`.
    #[cfg(test)]
    pub(super) fn entry(&self, pos: ChunkPos) -> Option<Option<RequestId>> {
        self.unconfirmed.get(&pos).copied()
    }
}
