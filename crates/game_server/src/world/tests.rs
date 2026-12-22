//! The on-demand pipeline on a headless app: the world's systems, plain entities holding a
//! `ChunkStream` (what `session.rs` puts on a connected link), and a manual `Tick`.
//! `stream_chunks` is not run: the streams' queues stay as set. The helpers shared by the
//! domain files are here, with the round robin's test; the tests are in `tests/`:
//! generation, unloading, persistence across sessions, fills, and the model of a chunk's
//! life.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use game_sim::{Tick, VoxelWorld};
use game_voxel::{BlockId, ChunkPos, ChunkStorage};

use super::*;
use crate::streaming::{ChunkStream, Interest, StreamingLimits};

mod fill;
mod generation;
mod lifecycle;
mod persistence;
mod unload;

/// Longest a gated generation call waits for its gate.
const GATE_TIMEOUT: Duration = Duration::from_secs(5);

/// Opens on drop: a failed test never leaves pool threads blocked.
struct Gate(Arc<AtomicBool>);

impl Gate {
    fn open(&self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

impl Drop for Gate {
    fn drop(&mut self) {
        self.open();
    }
}

/// A generator that waits for the gate, records each call, and returns a recognisable
/// uniform chunk ([`uniform_at`]).
fn gated() -> (ChunkGenerator, Gate, Arc<Mutex<Vec<ChunkPos>>>) {
    let open = Arc::new(AtomicBool::new(false));
    let calls = Arc::new(Mutex::new(Vec::new()));
    let generator = ChunkGenerator::from_fn({
        let (open, calls) = (Arc::clone(&open), Arc::clone(&calls));
        move |pos: ChunkPos| {
            // Bounded: if a task ever ran inline (a single-threaded pool), the tick that
            // spawned it returns late and the test fails instead of hanging.
            let deadline = Instant::now() + GATE_TIMEOUT;
            while !open.load(Ordering::SeqCst) && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(1));
            }
            calls.lock().unwrap().push(pos);
            uniform_at(pos)
        }
    });
    (generator, Gate(open), calls)
}

/// The uniform chunk [`counting`] and [`gated`] generate at `pos`: the block id is the
/// chunk's x, plus 1.
fn uniform_at(pos: ChunkPos) -> ChunkStorage {
    ChunkStorage::Uniform(BlockId(u16::try_from(pos.x.rem_euclid(1000)).unwrap() + 1))
}

/// A generator that records each call and returns [`uniform_at`].
fn counting() -> (ChunkGenerator, Arc<Mutex<Vec<ChunkPos>>>) {
    let calls = Arc::new(Mutex::new(Vec::new()));
    let generator = ChunkGenerator::from_fn({
        let calls = Arc::clone(&calls);
        move |pos: ChunkPos| {
            calls.lock().unwrap().push(pos);
            uniform_at(pos)
        }
    });
    (generator, calls)
}

fn app(generator: ChunkGenerator, limits: WorldLimits) -> App {
    let mut app = App::new();
    // The stages: `unload_idle_chunks` after `spawn_generation`, as on the server.
    app.add_plugins((MinimalPlugins, crate::schedule::plugin, plugin))
        .insert_resource(limits)
        .insert_resource(generator)
        .init_resource::<VoxelWorld>()
        .init_resource::<ChunkMessages>()
        .init_resource::<Tick>();
    app
}

const SMALL: Interest = match Interest::new(2, 1) {
    Some(interest) => interest,
    None => panic!("valid"),
};

/// A client stream centred on `centre`, as `stream_chunks` leaves it.
fn add_stream(app: &mut App, interest: Interest, centre: ChunkPos) -> Entity {
    let mut stream = ChunkStream::new(&StreamingLimits {
        interest,
        ..StreamingLimits::default()
    });
    stream.chunks_mut().set_centre(centre);
    app.world_mut().spawn(stream).id()
}

fn move_stream(app: &mut App, stream: Entity, centre: ChunkPos) {
    app.world_mut()
        .get_mut::<ChunkStream>(stream)
        .unwrap()
        .chunks_mut()
        .set_centre(centre);
}

/// One server frame: the tick advances, then the systems run.
fn tick(app: &mut App) {
    app.world_mut().resource_mut::<Tick>().0 += 1;
    app.update();
}

fn loaded(app: &App) -> Vec<ChunkPos> {
    app.world()
        .resource::<VoxelWorld>()
        .chunk_positions()
        .collect()
}

fn in_progress(app: &App) -> usize {
    app.world().resource::<ChunkGeneration>().in_progress_len()
}

/// Ticks until `done`, with a wall-clock deadline (generation runs on other threads).
fn tick_until(app: &mut App, mut done: impl FnMut(&App) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while !done(app) {
        assert!(Instant::now() < deadline, "not reached in time");
        tick(app);
        std::thread::sleep(Duration::from_millis(1));
    }
}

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
