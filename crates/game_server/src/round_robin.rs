//! Sorted keys walked in turn, from where the last tick stopped: what is behind every per-tick cap.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Bound;

/// Keys kept sorted, walked by [`round_robin`]: a `BTreeMap`'s keys, a `BTreeSet`'s elements.
pub(crate) trait SortedKeys {
    type Key: Ord + Copy;

    /// How many keys there are.
    fn key_count(&self) -> usize;

    /// The keys in `range`, in order.
    fn keys_in(
        &self,
        range: (Bound<Self::Key>, Bound<Self::Key>),
    ) -> impl Iterator<Item = Self::Key> + '_;
}

impl<K: Ord + Copy, V> SortedKeys for BTreeMap<K, V> {
    type Key = K;

    fn key_count(&self) -> usize {
        self.len()
    }

    fn keys_in(&self, range: (Bound<K>, Bound<K>)) -> impl Iterator<Item = K> + '_ {
        self.range(range).map(|(&key, _)| key)
    }
}

impl<K: Ord + Copy> SortedKeys for BTreeSet<K> {
    type Key = K;

    fn key_count(&self) -> usize {
        self.len()
    }

    fn keys_in(&self, range: (Bound<K>, Bound<K>)) -> impl Iterator<Item = K> + '_ {
        self.range(range).copied()
    }
}

/// The keys of `keys` from the one after `cursor` to the last, then from the first: each key
/// once, even when `cursor` is not one of them. Successive calls that move the cursor to the
/// last key handled go round robin, so no key waits for good behind a per-tick cap.
pub(crate) fn round_robin<C: SortedKeys>(
    keys: &C,
    cursor: Option<C::Key>,
) -> impl Iterator<Item = C::Key> + '_ {
    let after = cursor.map_or(Bound::Unbounded, Bound::Excluded);
    keys.keys_in((after, Bound::Unbounded))
        .chain(keys.keys_in((Bound::Unbounded, Bound::Unbounded)))
        .take(keys.key_count())
}

#[cfg(test)]
mod tests {
    use game_voxel::ChunkPos;

    use super::*;

    /// The round robin behind the per-tick caps (results loaded, chunks swept, the scheduler's
    /// round robin classes): each key once, starting after the cursor, even when the cursor key
    /// is gone, for a map's keys and a set's elements alike. Without it, a finished task with a
    /// large `ChunkPos` could wait for good behind a stream of smaller ones.
    #[test]
    fn round_robin_starts_after_the_cursor_and_wraps() {
        let map: BTreeMap<ChunkPos, ()> = (1..=5).map(|x| (ChunkPos::new(x, 0, 0), ())).collect();
        let xs = |cursor: Option<i32>| -> Vec<i32> {
            round_robin(&map, cursor.map(|x| ChunkPos::new(x, 0, 0)))
                .map(|p| p.x)
                .collect()
        };
        assert_eq!(xs(None), [1, 2, 3, 4, 5]);
        assert_eq!(xs(Some(3)), [4, 5, 1, 2, 3]);
        assert_eq!(xs(Some(5)), [1, 2, 3, 4, 5]);
        assert_eq!(
            xs(Some(0)),
            [1, 2, 3, 4, 5],
            "a cursor no longer in the map"
        );
        assert_eq!(xs(Some(9)), [1, 2, 3, 4, 5]);
        assert!(
            round_robin(&BTreeMap::<ChunkPos, ()>::new(), None)
                .next()
                .is_none()
        );
        // A set's elements, the same way.
        let set: BTreeSet<ChunkPos> = map.keys().copied().collect();
        let from_set: Vec<i32> = round_robin(&set, Some(ChunkPos::new(3, 0, 0)))
            .map(|p| p.x)
            .collect();
        assert_eq!(from_set, [4, 5, 1, 2, 3]);
    }
}
