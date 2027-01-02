//! The built tiles kept in memory (ADR 0046 "Production": never stored whole): a bounded
//! cache by tile, of every realm, each entry at one revision, the least recently used dropped first.

use std::collections::BTreeMap;
use std::sync::Arc;

use game_persistence::RealmId;
use game_protocol::TilePayload;
use game_voxel::far::TileKey;

/// A tile of a realm.
pub(crate) type RealmTile = (RealmId, TileKey);

/// At most a capacity of built tiles, of all the realms together (`far_tile_cache`), each with the revision it was built
/// at. Every operation is a few map operations: no sweep.
#[derive(Debug, Default)]
pub(crate) struct TileCache {
    entries: BTreeMap<RealmTile, Cached>,
    /// The entries by their last use, oldest first.
    by_use: BTreeMap<u64, RealmTile>,
    /// Counts uses: each one gets a new stamp.
    clock: u64,
}

#[derive(Debug)]
struct Cached {
    revision: u32,
    payload: Arc<TilePayload>,
    used: u64,
}

impl TileCache {
    /// Tiles cached.
    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }

    /// The revision `key` is cached at, without counting a use.
    pub(crate) fn revision(&self, key: RealmTile) -> Option<u32> {
        self.entries.get(&key).map(|cached| cached.revision)
    }

    /// `key`'s revision and bytes, counted as a use (it goes out last).
    pub(crate) fn get(&mut self, key: RealmTile) -> Option<(u32, Arc<TilePayload>)> {
        self.clock = self.clock.wrapping_add(1);
        let stamp = self.clock;
        let cached = self.entries.get_mut(&key)?;
        self.by_use.remove(&cached.used);
        cached.used = stamp;
        self.by_use.insert(stamp, key);
        Some((cached.revision, Arc::clone(&cached.payload)))
    }

    /// Caches `key` at `revision` (replacing what it held), then drops the least recently
    /// used entries past `capacity` (at least 1).
    pub(crate) fn insert(
        &mut self,
        key: RealmTile,
        revision: u32,
        payload: Arc<TilePayload>,
        capacity: usize,
    ) {
        self.remove(key);
        self.clock = self.clock.wrapping_add(1);
        let used = self.clock;
        self.entries.insert(
            key,
            Cached {
                revision,
                payload,
                used,
            },
        );
        self.by_use.insert(used, key);
        while self.entries.len() > capacity.max(1) {
            let Some((_, oldest)) = self.by_use.pop_first() else {
                break;
            };
            self.entries.remove(&oldest);
        }
    }

    /// Drops the tiles of `realm`.
    pub(crate) fn forget(&mut self, realm: RealmId) {
        let of_realm = |&(of, _): &RealmTile| of == realm;
        self.entries.retain(|tile, _| !of_realm(tile));
        self.by_use.retain(|_, tile| !of_realm(tile));
    }

    /// Drops `key` (its revision changed: it will be built again).
    pub(crate) fn remove(&mut self, key: RealmTile) {
        if let Some(cached) = self.entries.remove(&key) {
            self.by_use.remove(&cached.used);
        }
    }
}
