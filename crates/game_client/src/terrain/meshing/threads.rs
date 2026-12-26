//! The threads chunks are meshed on ([`MeshThreads`]): a pool of their own, so that nothing else
//! the client does off the frame (far tiles, falls, screenshots, and in single player the
//! server's compression) takes a place in front of a chunk the player is about to see.

use bevy::prelude::*;
use bevy::tasks::{Task, TaskPool, TaskPoolBuilder, available_parallelism};
use game_profiler::Pool;
use game_work::Kind;

use super::MeshingSettings;
use crate::terrain::places::WorkPlaces;

/// Name of the threads; `TaskPoolBuilder` appends the index: `chunk mesh (0)`.
const THREAD_NAME: &str = "chunk mesh";
/// What these threads do and what waits for them, for the profiler.
pub static MESH_POOL: Pool = Pool::new(THREAD_NAME);
/// The most threads the automatic count gives: past them the main thread's share (uploads,
/// arrivals) decides, not the meshing.
const MAX_AUTO_THREADS: usize = 8;

/// The pool of the chunk mesh tasks, started with the first of them: the menus and a test app
/// that meshes nothing have none. It outlives the sessions, whose tasks are cancelled one by one
/// (`MeshQueue` dropped).
#[derive(Resource, Default)]
pub struct MeshThreads(Option<TaskPool>);

impl MeshThreads {
    /// The threads [`MeshingSettings::mesh_threads`] asks for on this machine.
    pub fn wanted(settings: &MeshingSettings) -> usize {
        match settings.mesh_threads {
            0 => auto_mesh_threads(available_parallelism()),
            threads => threads,
        }
    }

    /// Runs `work` on the pool, started here if this is its first task, while it has a place.
    pub fn spawn<T: Send + 'static>(
        &mut self,
        settings: &MeshingSettings,
        places: &WorkPlaces,
        work: impl Future<Output = T> + Send + 'static,
    ) -> Task<T> {
        let pool = self.0.get_or_insert_with(|| {
            let pool = TaskPoolBuilder::new()
                .num_threads(Self::wanted(settings))
                .thread_name(THREAD_NAME.to_owned())
                .build();
            MESH_POOL.set_threads(pool.thread_num());
            info!(threads = pool.thread_num(), "chunk mesh pool started");
            pool
        });
        let work = MESH_POOL.track(work);
        pool.spawn(places.0.run(Kind::Meshes, pool.thread_num(), work))
    }
}

/// Mesh threads on a machine with `cores` logical cores (`mesh_threads: 0`): three in eight, at
/// least 1. The rest is for the frame (the main and the render thread, Bevy's compute pool), the
/// light thread and, in single player, the server's generation (a quarter of the cores).
fn auto_mesh_threads(cores: usize) -> usize {
    (cores * 3 / 8).clamp(1, MAX_AUTO_THREADS)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_automatic_count_leaves_room_for_the_frame() {
        assert_eq!(
            [0, 1, 2, 4, 8, 12, 16, 64].map(auto_mesh_threads),
            [1, 1, 1, 1, 3, 4, 6, 8]
        );
    }

    #[test]
    fn a_count_that_is_set_is_the_count() {
        let settings = MeshingSettings {
            mesh_threads: 3,
            ..default()
        };
        assert_eq!(MeshThreads::wanted(&settings), 3);
        let mut threads = MeshThreads::default();
        assert!(threads.0.is_none(), "no thread before the first mesh");
        let task = threads.spawn(&settings, &WorkPlaces::default(), async { 7 });
        assert_eq!(bevy::tasks::block_on(task), 7);
        assert_eq!(threads.0.as_ref().map(TaskPool::thread_num), Some(3));
    }
}
