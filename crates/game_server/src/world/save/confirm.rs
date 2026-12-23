//! Which saves the writer has not confirmed yet: each key (a chunk, a player) with a row
//! recorded and not confirmed, and each `CommitTick` request not answered yet with the keys it
//! carries. A key's entry is cleared only by the confirmation of the request carrying its
//! latest save (the writer is FIFO: every earlier request is confirmed too).

use std::collections::BTreeMap;

use game_persistence::RequestId;

#[derive(Debug)]
pub(super) struct Confirmations<K> {
    /// Keys with a row the writer has not confirmed: `None` until the batch holding it is
    /// sent, then the `CommitTick` carrying its latest save. Entries stay after a halt: never
    /// confirmed (a chunk is never unloaded, a player never loaded back).
    unconfirmed: BTreeMap<K, Option<RequestId>>,
    /// `CommitTick` requests not answered yet, with the keys each one carries.
    commits: BTreeMap<RequestId, Vec<K>>,
}

impl<K> Default for Confirmations<K> {
    fn default() -> Self {
        Self {
            unconfirmed: BTreeMap::new(),
            commits: BTreeMap::new(),
        }
    }
}

impl<K: Ord + Copy> Confirmations<K> {
    /// A save of `key` was recorded and is not sent yet.
    pub(super) fn recorded(&mut self, key: K) {
        self.unconfirmed.insert(key, None);
    }

    /// Request `id` was sent with the latest save of each of `keys`: only its confirmation
    /// clears them. Recorded even without keys, so that its answer is known as one of these.
    pub(super) fn sent(&mut self, id: RequestId, keys: Vec<K>) {
        for &key in &keys {
            self.unconfirmed.insert(key, Some(id));
        }
        self.commits.insert(id, keys);
    }

    /// Request `id` was answered: it is no longer in flight. Returns its keys if it was one
    /// of these commits (`None`: a reply to someone else's request).
    pub(super) fn answered(&mut self, id: RequestId) -> Option<Vec<K>> {
        self.commits.remove(&id)
    }

    /// Request `id`, carrying `keys`, committed: clears those whose latest save it carried
    /// (a later request may carry a newer save of a key: only its confirmation clears it).
    pub(super) fn confirmed(&mut self, id: RequestId, keys: Vec<K>) {
        for key in keys {
            if self.unconfirmed.get(&key) == Some(&Some(id)) {
                self.unconfirmed.remove(&key);
            }
        }
    }

    /// Nothing of `key` waits any more, whatever becomes of its save.
    pub(super) fn forget(&mut self, key: K) {
        self.unconfirmed.remove(&key);
    }

    /// Something of `key` is not confirmed yet.
    pub(super) fn contains(&self, key: K) -> bool {
        self.unconfirmed.contains_key(&key)
    }

    /// `CommitTick` requests not answered yet.
    pub(super) fn in_flight(&self) -> usize {
        self.commits.len()
    }

    /// Forgets the unconfirmed keys (no world database: nothing waits for a save). The
    /// requests in flight stay.
    pub(super) fn clear_unconfirmed(&mut self) {
        self.unconfirmed.clear();
    }

    /// `key`'s entry: `None` if confirmed, `Some(None)` if recorded and not sent,
    /// `Some(Some(id))` if sent with request `id`.
    #[cfg(test)]
    pub(super) fn entry(&self, key: K) -> Option<Option<RequestId>> {
        self.unconfirmed.get(&key).copied()
    }
}
