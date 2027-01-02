//! What builds and keeps the far view's tiles of every realm (ADR 0109): one pool of threads, one cache
//! ([`FarWorks`]). What a realm shows is its own ([`super::ServerSurface`]); how much the server does for it, and holds,
//! does not grow with the number of realms.

use std::sync::Arc;

use bevy::prelude::*;
use bevy::tasks::{Task, TaskPool, TaskPoolBuilder};
use game_persistence::RealmId;
use game_profiler::Pool;
use game_protocol::TilePayload;
use game_voxel::far::TileKey;
use game_work::Kind;
use tokio::sync::Semaphore;

use super::FAR_THREAD_NAME;
use super::cache::TileCache;
use crate::realm::RealmCloses;
use crate::world::WorkPlaces;

/// The tile builds, for the profiler (the few reads of stored rows beside them are not counted).
static THREADS: Pool = Pool::new("far tile building");

/// The far view's threads and its built tiles, for all the realms.
#[derive(Resource, Default)]
pub struct FarWorks {
    cache: TileCache,
    /// Built at its first task. Its `Drop` joins its threads, each at the end of the part it makes: what is still
    /// queued never runs.
    pool: Option<FarPool>,
}

impl FarWorks {
    /// What they are for `realm`.
    pub(crate) fn of(&mut self, realm: RealmId) -> RealmWorks<'_> {
        RealmWorks { realm, works: self }
    }

    /// Forgets the tiles of a realm that closes: the revisions of its surface begin again when it opens, and one of these
    /// would be taken for one of then.
    pub(super) fn forget_realm(closes: On<'_, '_, RealmCloses>, works: Option<ResMut<'_, Self>>) {
        if let Some(mut works) = works {
            works.cache.forget(closes.number);
        }
    }

    /// Tiles cached.
    #[must_use]
    pub fn cached_len(&self) -> usize {
        self.cache.len()
    }

    /// The threads, once there are (at the first task).
    #[must_use]
    pub fn threads(&self) -> Option<usize> {
        self.pool.as_ref().map(|pool| pool.tasks.thread_num())
    }
}

/// [`FarWorks`] as one realm sees them: a tile is one of its own.
pub(crate) struct RealmWorks<'a> {
    pub(super) realm: RealmId,
    works: &'a mut FarWorks,
}

impl RealmWorks<'_> {
    /// The revision `key` is cached at, without counting a use.
    pub(super) fn cached_at(&self, key: TileKey) -> Option<u32> {
        self.works.cache.revision((self.realm, key))
    }

    /// `key`'s revision and bytes, counted as a use.
    pub(super) fn cached(&mut self, key: TileKey) -> Option<(u32, Arc<TilePayload>)> {
        self.works.cache.get((self.realm, key))
    }

    /// Caches `key` at `revision`, within `capacity` tiles of all the realms.
    pub(super) fn keep(
        &mut self,
        key: TileKey,
        revision: u32,
        payload: Arc<TilePayload>,
        capacity: usize,
    ) {
        let key = (self.realm, key);
        self.works.cache.insert(key, revision, payload, capacity);
    }

    /// Drops `key` from the cache: its revision changed.
    pub(super) fn forget(&mut self, key: TileKey) {
        self.works.cache.remove((self.realm, key));
    }

    /// The pool, made with `threads` threads (named [`FAR_THREAD_NAME`]) at the first call. Its own, never the chunk
    /// generation pool (`DEFAULT_FAR_BUILD_THREADS`).
    pub(super) fn pool(&mut self, threads: usize) -> &FarPool {
        self.works.pool.get_or_insert_with(|| {
            let pool = TaskPoolBuilder::new()
                .num_threads(threads)
                .thread_name(FAR_THREAD_NAME.to_owned())
                .build();
            info!(threads = pool.thread_num(), "far view pool started");
            THREADS.set_threads(pool.thread_num());
            FarPool {
                turns: Arc::new(Semaphore::new(pool.thread_num())),
                tasks: pool,
            }
        })
    }
}

/// The far view's pool, and a permit for each of its threads (`build.rs`).
pub(super) struct FarPool {
    tasks: TaskPool,
    turns: Arc<Semaphore>,
}

impl FarPool {
    /// Runs the tile build that `build` makes, given the permits, while it has one of the process's `places`.
    pub(super) fn spawn_build<T: Send + 'static, B: Future<Output = T> + Send + 'static>(
        &self,
        places: &WorkPlaces,
        build: impl FnOnce(Arc<Semaphore>) -> B,
    ) -> Task<T> {
        let work = THREADS.track(build(Arc::clone(&self.turns)));
        let threads = self.tasks.thread_num();
        (self.tasks).spawn(places.0.run(Kind::FarTiles, threads, work))
    }

    /// Runs the `read` of a stored row.
    pub(super) fn spawn_read<T: Send + 'static>(
        &self,
        read: impl Future<Output = T> + Send + 'static,
    ) -> Task<T> {
        self.tasks.spawn(read)
    }
}
