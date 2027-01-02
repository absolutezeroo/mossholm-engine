//! What generators remember of the chunk columns they computed: bounded, and shared by those of one server (ADR 0109).
//!
//! Each value is a pure function of a generator and a chunk column: a cache changes memory and speed, never a byte of
//! what is generated. One generator alone keeps what it computed last. Several share the room: each is sure of half an
//! equal part, and the rest goes to who computed last, so that a crowd in one land does not empty the memory of the
//! others.

use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// Default number of chunk columns each cache of a generator keeps. One weighs about 80 KiB in
/// all of them together: 36 of columns and shapes, about 4 of lattice, 40 of what is derived from
/// them (seals, neighbours, tops, the features' view), plus the features' own cells where some
/// stand. So about 80 MiB, and the server has two sets of them, chunks and far view. Its
/// configuration may change it ([`crate::WorldGenerator::with_column_cache`]).
// ponytail: default is a guess; ADR 0015 leaves the size to be measured with the streaming
// radius.
pub const DEFAULT_COLUMN_CACHE: usize = 1024;

/// What one generator has of the memory it shares, and what it cost the others.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct ColumnShare {
    /// Chunk columns kept for it now.
    pub held: usize,
    /// Since it was made: those asked for that were there, and those computed.
    pub hits: u64,
    pub misses: u64,
    /// Columns of other generators that went to make room for its own.
    pub drove_out: u64,
}

/// The part of one generator in a [`SharedColumns`]: `(cx, cz)` → `Arc<T>`, for every thread that generates. What it
/// holds goes with it.
pub(crate) struct ColumnCache<T> {
    shared: Arc<SharedColumns<T>>,
    /// Its number there.
    owner: u32,
    hits: AtomicU64,
    misses: AtomicU64,
    drove_out: AtomicU64,
}

impl<T> Default for ColumnCache<T> {
    fn default() -> Self {
        Self::of(&Arc::new(SharedColumns::new(DEFAULT_COLUMN_CACHE)))
    }
}

/// Bounded map of chunk columns, for all the generators that share it.
///
/// The lock is held only for a map lookup or insert, never while computing: two threads
/// may compute the same column at once, and both get the same value (pure function).
// ponytail: one global `Mutex` and FIFO eviction (not LRU). Upgrade to a sharded map or an
// LRU crate if a profile shows contention or recomputation.
pub(crate) struct SharedColumns<T> {
    inner: Mutex<Inner<T>>,
    /// Entries kept, at least 1.
    capacity: usize,
}

/// A chunk column of a generator.
type Key = (u32, i32, i32);

#[expect(
    clippy::disallowed_types,
    reason = "looked up, never iterated: its order never shows"
)]
type ByColumn<T> = std::collections::HashMap<Key, Arc<T>>;

struct Inner<T> {
    map: ByColumn<T>,
    /// What each generator holds, from the oldest, with the turn it came in: for eviction alone.
    parts: BTreeMap<u32, VecDeque<(u64, Key)>>,
    /// The next turn.
    turn: u64,
    /// The next generator's number.
    next: u32,
}

impl<T> SharedColumns<T> {
    /// Keeps at most `capacity` chunk columns (at least 1).
    pub(crate) fn new(capacity: usize) -> Self {
        Self {
            inner: Mutex::new(Inner {
                map: ByColumn::new(),
                parts: BTreeMap::new(),
                turn: 0,
                next: 0,
            }),
            capacity: capacity.max(1),
        }
    }

    /// A panic while holding the lock cannot leave a wrong entry (entries are inserted
    /// whole), so a poisoned cache is still usable.
    fn lock(&self) -> MutexGuard<'_, Inner<T>> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl<T> Inner<T> {
    /// Makes room for one more of `owner` in `capacity`: the oldest of all those held past the part each generator is sure
    /// of. Whether it was another's, and the value, to be dropped out of the lock.
    fn make_room(&mut self, owner: u32, capacity: usize) -> Option<(bool, Arc<T>)> {
        if self.map.len() < capacity {
            return None;
        }
        let sharing = self.parts.len() + usize::from(!self.parts.contains_key(&owner));
        let sure = capacity / (2 * sharing.max(1));
        let oldest = |past: usize| {
            (self.parts.iter())
                .filter(|(_, part)| part.len() > past)
                .filter_map(|(&owner, part)| Some((part.front()?.0, owner)))
                .min()
        };
        // All of them within what they are sure of: more generators than room.
        let (_, from) = oldest(sure).or_else(|| oldest(0))?;
        let part = self.parts.get_mut(&from)?;
        let (_, key) = part.pop_front()?;
        if part.is_empty() {
            self.parts.remove(&from);
        }
        Some((from != owner, self.map.remove(&key)?))
    }

    fn insert(&mut self, key: Key, value: Arc<T>) {
        let (owner, ..) = key;
        let turn = self.turn;
        self.turn += 1;
        self.parts.entry(owner).or_default().push_back((turn, key));
        self.map.insert(key, value);
    }
}

impl<T> ColumnCache<T> {
    /// The part of a generator more in `shared`.
    pub(crate) fn of(shared: &Arc<SharedColumns<T>>) -> Self {
        let owner = {
            let mut inner = shared.lock();
            let owner = inner.next;
            inner.next = inner.next.wrapping_add(1);
            owner
        };
        Self {
            shared: Arc::clone(shared),
            owner,
            hits: AtomicU64::new(0),
            misses: AtomicU64::new(0),
            drove_out: AtomicU64::new(0),
        }
    }

    /// The value of chunk column `(cx, cz)`, computed by `compute` (a pure function of the
    /// column) when the cache does not hold it.
    pub(crate) fn get(&self, cx: i32, cz: i32, compute: impl FnOnce() -> T) -> Arc<T> {
        let key = (self.owner, cx, cz);
        if let Some(data) = self.shared.lock().map.get(&key) {
            self.hits.fetch_add(1, Ordering::Relaxed);
            return Arc::clone(data);
        }
        self.misses.fetch_add(1, Ordering::Relaxed);
        let data = Arc::new(compute());
        let mut inner = self.shared.lock();
        if let Some(existing) = inner.map.get(&key) {
            return Arc::clone(existing);
        }
        let gone = inner.make_room(self.owner, self.shared.capacity);
        inner.insert(key, Arc::clone(&data));
        drop(inner);
        if gone.is_some_and(|(is_others, _)| is_others) {
            self.drove_out.fetch_add(1, Ordering::Relaxed);
        }
        data
    }

    pub(crate) fn share(&self) -> ColumnShare {
        let held = (self.shared.lock().parts.get(&self.owner)).map_or(0, VecDeque::len);
        ColumnShare {
            held,
            hits: self.hits.load(Ordering::Relaxed),
            misses: self.misses.load(Ordering::Relaxed),
            drove_out: self.drove_out.load(Ordering::Relaxed),
        }
    }
}

impl<T> Drop for ColumnCache<T> {
    fn drop(&mut self) {
        let mut inner = self.shared.lock();
        let part = inner.parts.remove(&self.owner).unwrap_or_default();
        let held: Vec<Arc<T>> = (part.iter())
            .filter_map(|(_, key)| inner.map.remove(key))
            .collect();
        // What is held is large: freed once the others may go on.
        drop(inner);
        drop(held);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Asks `of` for its column `cx`: whether it had to be computed.
    fn computes(of: &ColumnCache<i32>, cx: i32) -> bool {
        let before = of.share().misses;
        assert_eq!(*of.get(cx, 0, || cx), cx);
        of.share().misses > before
    }

    fn sharing<const N: usize>(capacity: usize) -> [ColumnCache<i32>; N] {
        let shared = Arc::new(SharedColumns::new(capacity));
        std::array::from_fn(|_| ColumnCache::of(&shared))
    }

    /// Alone, a generator has all the room, and the oldest goes first: what each had before they were shared.
    #[test]
    fn a_generator_alone_keeps_the_last_it_computed() {
        let [alone] = sharing(4);
        for cx in 0..6 {
            assert!(computes(&alone, cx));
        }
        assert_eq!(alone.share().held, 4);
        assert!((2..6).all(|cx| !computes(&alone, cx)));
        assert!(computes(&alone, 1));
        assert_eq!(
            alone.share(),
            ColumnShare {
                held: 4,
                hits: 4,
                misses: 7,
                drove_out: 0
            }
        );
    }

    /// The same column of two generators is two values.
    #[test]
    fn generators_never_read_each_others_columns() {
        let [one, other] = sharing(4);
        assert_eq!(*one.get(0, 0, || 1), 1);
        assert_eq!(*other.get(0, 0, || 2), 2);
        assert_eq!(*one.get(0, 0, || 3), 1);
    }

    /// Whoever computes without end takes the room the other does not use, down to the half of an equal part.
    #[test]
    fn a_crowd_in_one_land_leaves_the_others_their_part() {
        let [busy, quiet] = sharing(16);
        for cx in 0..10 {
            computes(&quiet, cx);
        }
        for cx in 0..100 {
            computes(&busy, cx);
        }
        assert_eq!((quiet.share().held, busy.share().held), (4, 12));
        assert_eq!(busy.share().drove_out, 6);
        assert!((6..10).all(|cx| !computes(&quiet, cx)), "its last ones");
        // And it takes its part back as it computes.
        for cx in 0..100 {
            computes(&quiet, cx);
        }
        assert_eq!((quiet.share().held, busy.share().held), (12, 4));
    }

    /// More generators than room: still bounded, and whoever asks is answered.
    #[test]
    fn there_may_be_more_generators_than_columns() {
        let all: [ColumnCache<i32>; 5] = sharing(2);
        for round in 0..3 {
            for cache in &all {
                computes(cache, round);
            }
        }
        let held: usize = all.iter().map(|cache| cache.share().held).sum();
        assert_eq!(held, 2);
    }

    #[test]
    fn what_a_generator_held_goes_with_it() {
        let [one, other] = sharing(8);
        for cx in 0..4 {
            computes(&one, cx);
            computes(&other, cx);
        }
        let shared = Arc::clone(&other.shared);
        drop(one);
        assert_eq!(shared.lock().map.len(), 4);
        for cx in 0..8 {
            computes(&other, cx);
        }
        assert_eq!(other.share().held, 8, "the room is its own again");
    }
}
