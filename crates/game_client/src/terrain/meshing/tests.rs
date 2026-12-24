//! Tests of the chunk mesh pipeline: the queue's readiness and order, the pacing, and
//! headless apps that mesh whole worlds and edits.

use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use bevy::asset::RenderAssetUsages;
use bevy::ecs::system::RunSystemOnce;
use bevy::render::render_resource::PrimitiveTopology;
use bevy::tasks::{Task, TaskPool};
use game_voxel::{
    BlockId, BlockPos, ChunkStorage, LocalPos, PaddedChunk, WORLD_MAX_Y, mesh_greedy,
};

use super::pacing::next_upload_estimate;
use super::*;
use crate::terrain::chunks::{self, Appearances, ChunkEntities, block_or_air, to_bevy_mesh};
use crate::terrain::culling::GpuCulling;

const ORIGIN: ChunkPos = ChunkPos::new(0, 0, 0);

/// The most chunks shown together, in the queue's tests.
const MOST: usize = 8;

fn registry() -> BlockRegistry {
    crate::content::load_shipped_registry().expect("shipped content loads")
}

fn stone(registry: &BlockRegistry) -> BlockId {
    registry
        .id_of("mossholm_survival:stone")
        .expect("mossholm_survival:stone exists")
}

/// Air with one stone block: not uniform, so never [`known_empty`].
fn speck(registry: &BlockRegistry) -> ChunkStorage {
    let mut chunk = ChunkStorage::default();
    chunk.set(
        LocalPos::new(5, 5, 5).expect("in the chunk"),
        stone(registry),
    );
    chunk
}

/// Chunks with every coordinate in `-r..=r` around `center`, each a copy of `chunk`.
fn cube(center: ChunkPos, r: i32, chunk: &ChunkStorage) -> VoxelWorld {
    let mut world = VoxelWorld::default();
    for y in -r..=r {
        for z in -r..=r {
            for x in -r..=r {
                let pos = center.offset(x, y, z);
                world.insert_chunk(pos, chunk.clone());
            }
        }
    }
    world
}

fn task(mesh: BuiltMesh) -> Task<BuiltMesh> {
    AsyncComputeTaskPool::get_or_init(TaskPool::new).spawn(async move { mesh })
}

fn some_mesh() -> BuiltMesh {
    BuiltMesh {
        opaque: Some(Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::RENDER_WORLD,
        )),
        cutout: None,
        translucent: None,
        sight: None,
        parts: 0,
    }
}

fn collect_until_finished(queue: &mut MeshQueue) {
    let start = Instant::now();
    while !queue.in_flight.is_empty() {
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "task never finished"
        );
        std::thread::sleep(Duration::from_millis(1));
        queue.collect_finished();
    }
}

#[test]
fn a_chunk_is_ready_only_with_its_26_neighbours() {
    let air = ChunkStorage::default();
    let mut world = cube(ORIGIN, 1, &air);
    assert!(neighbours_ready(&world, ORIGIN));
    // The outer ring has missing neighbours.
    assert!(!neighbours_ready(&world, ChunkPos::new(1, 0, 0)));
    // A missing corner (diagonal) neighbour is enough to wait: it feeds the AO.
    world.remove_chunk(ChunkPos::new(1, 1, 1));
    assert!(!neighbours_ready(&world, ORIGIN));
    // So is the chunk itself missing.
    let mut world = cube(ORIGIN, 1, &air);
    world.remove_chunk(ORIGIN);
    assert!(!neighbours_ready(&world, ORIGIN));
}

#[test]
fn neighbours_outside_the_world_count_as_ready() {
    let top = ChunkPos::new(0, (WORLD_MAX_Y >> 5) - 1, 0);
    let mut world = cube(top, 1, &ChunkStorage::default());
    let above = ChunkPos::new(0, top.y + 1, 0);
    assert!(!above.is_in_world());
    world.remove_chunk(above);
    assert!(neighbours_ready(&world, top));
}

/// A queue told about every chunk of `world` (as `world_sync` tells it about each chunk
/// it inserts), with nothing left to mesh: the tests then queue what they look at.
fn queue_for(world: &VoxelWorld, max_in_flight: usize) -> MeshQueue {
    let mut queue = MeshQueue::with_max_in_flight(max_in_flight);
    for pos in world.chunk_positions() {
        queue.chunk_loaded(pos);
    }
    queue.fresh.clear();
    queue
}

/// [`MeshQueue::take_ready`], re-ranking on any turn.
fn take(
    queue: &mut MeshQueue,
    world: &VoxelWorld,
    registry: &BlockRegistry,
    view: &ViewPoint,
) -> Vec<NextChunk> {
    queue.take_ready(world, registry, view, 1.0, MOST)
}

impl MeshQueue {
    /// Queues `pos` for a mesh, as a load of it or of a neighbour does.
    fn pend(&mut self, pos: ChunkPos) {
        self.requeue(pos);
    }

    /// Chunks to mesh, waiting for a neighbour or not.
    fn pending_len(&self) -> usize {
        self.fresh.len() + self.waiting.len() + self.ready.len()
    }
}

#[test]
fn nearest_ready_chunk_comes_first_and_unready_ones_wait() {
    let registry = registry();
    let world = cube(ORIGIN, 2, &speck(&registry));
    let mut queue = queue_for(&world, 8);
    let near = ChunkPos::new(0, 0, 1);
    let far = ChunkPos::new(-1, 1, -1);
    let border = ChunkPos::new(0, 0, 2);
    for pos in [far, border, near] {
        queue.pend(pos);
    }
    let center = ChunkPos::new(0, 0, 2);
    // `border` is the nearest but has missing neighbours: it waits, untouched.
    assert_eq!(
        take(&mut queue, &world, &registry, &ViewPoint::nearest(center)),
        [NextChunk::Mesh(near), NextChunk::Mesh(far)]
    );
    assert!(queue.waiting.contains(&border));
    assert!(queue.is_idle(), "nothing else can progress");
    assert_eq!(queue.skipped(), 0);
}

/// A chunk's load queues it and its loaded neighbours (a replacement too), and the
/// counters know how many neighbours inside the world each loaded chunk lacks.
#[test]
fn loading_a_chunk_queues_its_loaded_neighbourhood() {
    let world = cube(ORIGIN, 1, &ChunkStorage::default());
    let mut queue = queue_for(&world, 1);
    queue.chunk_loaded(ORIGIN);
    assert_eq!(queue.fresh.len(), 27);
    assert!(queue.fresh.contains(&ChunkPos::new(-1, 1, -1)));
    assert!(queue.neighbours_loaded(ORIGIN));
    // A corner of the cube has 7 of its 26 neighbours.
    assert_eq!(queue.missing.get(&ChunkPos::new(1, 1, 1)), Some(&19));
    // A lone chunk queues itself only.
    let lone = ChunkPos::new(9, 0, 9);
    queue.chunk_loaded(lone);
    assert_eq!(queue.fresh.len(), 28);
    assert_eq!(queue.missing.get(&lone), Some(&26));
    // Unloading a neighbour counts it missing again.
    queue.chunk_unloaded(ChunkPos::new(1, 0, 0));
    assert!(!queue.neighbours_loaded(ORIGIN));
    assert_eq!(queue.missing.get(&ChunkPos::new(1, 1, 1)), Some(&20));
}

/// The counters say what 27 lookups in the world would, through any sequence of loads,
/// replacements and unloads (each told to the queue, as `world_sync` does).
#[test]
fn neighbour_counters_follow_the_world() {
    let mut world = VoxelWorld::default();
    let mut queue = MeshQueue::with_max_in_flight(1);
    let mut state = 7_u64;
    for _ in 0..3000 {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1);
        let coord = |shift: u32, span: u64| i32::try_from((state >> shift) % span).unwrap();
        // Near the top of the world too, where neighbours above are outside it.
        let pos = ChunkPos::new(coord(33, 6) - 3, coord(41, 4) + 12, coord(49, 6) - 3);
        if (state >> 60) < 5 {
            world.remove_chunk(pos);
            queue.chunk_unloaded(pos);
        } else {
            world.insert_chunk(pos, ChunkStorage::default());
            queue.chunk_loaded(pos);
        }
    }
    // A full 3×3×3 block last, so at least one chunk has every neighbour loaded (the
    // random phase alone, with its fixed seed, leaves none).
    for y in 12..=14 {
        for z in -1..=1 {
            for x in -1..=1 {
                let pos = ChunkPos::new(x, y, z);
                if world.chunk(pos).is_none() {
                    world.insert_chunk(pos, ChunkStorage::default());
                    queue.chunk_loaded(pos);
                }
            }
        }
    }
    let loaded: Vec<_> = world.chunk_positions().collect();
    assert!(loaded.len() > 50);
    assert!(neighbours_ready(&world, ChunkPos::new(0, 13, 0)));
    for pos in loaded {
        assert_eq!(
            queue.neighbours_loaded(pos),
            neighbours_ready(&world, pos),
            "{pos:?}"
        );
    }
    assert_eq!(queue.missing.len(), world.chunk_positions().count());
}

#[test]
fn no_new_task_while_all_slots_are_busy() {
    let registry = registry();
    let world = cube(ORIGIN, 2, &speck(&registry));
    let mut queue = queue_for(&world, 1);
    queue.pend(ORIGIN);
    queue.pend(ChunkPos::new(1, 0, 0));
    let view = ViewPoint::nearest(ORIGIN);
    assert_eq!(
        take(&mut queue, &world, &registry, &view),
        [NextChunk::Mesh(ORIGIN)]
    );
    assert_eq!(queue.pending_len(), 1, "the other chunk keeps waiting");
    queue.start(ORIGIN, task(BuiltMesh::NONE));
    assert!(take(&mut queue, &world, &registry, &view).is_empty());
    assert_eq!(queue.pending_len(), 1, "the other chunk keeps waiting");
}

/// All air: no task, no neighbour wait, no slot needed, and meshed again once edited.
#[test]
fn an_air_chunk_needs_no_task_and_no_neighbours() {
    let registry = registry();
    let mut world = VoxelWorld::default();
    world.insert_chunk(ORIGIN, ChunkStorage::default());
    let mut queue = queue_for(&world, 1);
    queue.start(ChunkPos::new(9, 9, 9), task(BuiltMesh::NONE)); // every slot busy
    queue.pend(ORIGIN);
    assert_eq!(
        take(&mut queue, &world, &registry, &ViewPoint::nearest(ORIGIN)),
        [NextChunk::Empty(ORIGIN)]
    );
    assert_eq!(queue.skipped(), 1);
    assert_eq!(queue.pending_len(), 0);
    assert_eq!(queue.in_flight.len(), 1, "no task started");

    // Edited, it holds a block: meshed like any chunk once its neighbours are loaded.
    let mut world = cube(ORIGIN, 1, &ChunkStorage::default());
    world.set_block(BlockPos::new(3, 3, 3), stone(&registry));
    assert!(!known_empty(&world, &registry, ORIGIN));
    let mut queue = queue_for(&world, 1);
    queue.pend(ORIGIN);
    assert_eq!(
        take(&mut queue, &world, &registry, &ViewPoint::nearest(ORIGIN)),
        [NextChunk::Mesh(ORIGIN)]
    );
}

/// Uniform stone under uniform stone on its 6 faces: empty without a task; a chunk with a
/// face neighbour missing is not known empty and waits like any other.
#[test]
fn a_buried_opaque_chunk_needs_no_task() {
    let registry = registry();
    let world = cube(ORIGIN, 1, &ChunkStorage::Uniform(stone(&registry)));
    assert!(known_empty(&world, &registry, ORIGIN));
    let edge = ChunkPos::new(1, 0, 0);
    assert!(!known_empty(&world, &registry, edge));
    let outside = ChunkPos::new(0, WORLD_MAX_Y >> 5, 0);
    assert!(known_empty(&world, &registry, outside), "no block there");

    let mut queue = queue_for(&world, 1);
    for pos in [ORIGIN, edge, outside] {
        queue.pend(pos);
    }
    assert_eq!(
        take(&mut queue, &world, &registry, &ViewPoint::nearest(ORIGIN)),
        [NextChunk::Empty(ORIGIN), NextChunk::Empty(outside)]
    );
    assert_eq!(queue.skipped(), 2);
    assert!(queue.is_idle(), "the edge chunk waits for its neighbours");
    assert!(queue.waiting.contains(&edge));
}

/// The deep of a sea needs no task (ADR 0047), its surface does; written a fluid, an air chunk
/// is meshed again, and its fluid goes to the bucket its look says.
#[test]
fn a_fluid_is_meshed_where_it_shows() {
    let registry = registry();
    let state = |name: &str| {
        let block = registry.type_of(name).expect("the pack's fluid");
        registry.default_state(block).expect("a state")
    };
    let (water, lava) = (
        state("mossholm_survival:water"),
        state("mossholm_survival:lava"),
    );
    let mut world = cube(ORIGIN, 1, &ChunkStorage::default());
    for pos in ORIGIN.neighbourhood() {
        if pos.y <= 0 {
            assert!(world.insert_fluid_layer(pos, ChunkStorage::Uniform(water)));
        }
    }
    assert!(!known_empty(&world, &registry, ORIGIN), "the surface");
    for pos in ORIGIN.neighbourhood() {
        assert!(world.insert_fluid_layer(pos, ChunkStorage::Uniform(water)));
    }
    assert!(known_empty(&world, &registry, ORIGIN), "the deep");

    let looks = game_voxel::BlockAppearances::default().with_fluids(
        registry
            .ids()
            .map(|id| {
                Some(game_voxel::FluidLook {
                    translucent: registry.block_type(id) == registry.block_type(water),
                    ..game_voxel::FluidLook::default()
                })
            })
            .collect(),
    );
    let built = |fluid: BlockId| {
        let mut world = cube(ORIGIN, 1, &ChunkStorage::default());
        assert!(world.set_fluid(BlockPos::new(31, 0, 4), fluid).is_some());
        assert!(!known_empty(&world, &registry, ORIGIN));
        let layer = |second: bool| {
            Neighbourhood::collect(ORIGIN, |pos| {
                if second {
                    world.fluid_layer(pos).cloned()
                } else {
                    world.shared_chunk(pos).cloned()
                }
            })
        };
        let none = Neighbourhood::collect(ORIGIN, |pos| world.second_layer(pos).cloned());
        let light = crate::terrain::light::TerrainLight::default().around(ORIGIN);
        build_mesh(
            &layer(false).borrowed(),
            &none.borrowed(),
            &layer(true).borrowed(),
            &light,
            &crate::terrain::chunks::Picture::default(),
            &registry,
            &looks,
        )
    };
    let (sea, glow) = (built(water), built(lava));
    assert!(sea.opaque.is_none() && sea.cutout.is_none() && sea.translucent.is_some());
    assert!(glow.opaque.is_some() && glow.cutout.is_none() && glow.translucent.is_none());
}

#[test]
fn uploads_come_nearest_first_and_leave_the_queue() {
    let mut queue = MeshQueue::with_max_in_flight(1);
    for x in 0..5 {
        queue
            .finished
            .insert(ChunkPos::new(x, 0, 0), BuiltMesh::NONE);
    }
    let view = ViewPoint::nearest(ChunkPos::new(4, 0, 0));
    let order: Vec<i32> = queue
        .upload_order(&view)
        .concat()
        .iter()
        .map(|p| p.x)
        .collect();
    assert_eq!(order, [4, 3, 2, 1, 0]);
    assert!(
        queue
            .take_finished(ChunkPos::new(4, 0, 0))
            .is_some_and(|mesh| mesh.opaque.is_none() && mesh.cutout.is_none())
    );
    assert!(
        queue.take_finished(ChunkPos::new(4, 0, 0)).is_none(),
        "taken once"
    );
    assert_eq!(queue.upload_order(&view).len(), 4);
}

fn ms(ms: u64) -> Duration {
    Duration::from_millis(ms)
}

fn pacing(budget_ms: f32, min: usize, max: usize) -> UploadPacing {
    UploadPacing::new(&MeshingSettings {
        upload_budget_ms: budget_ms,
        min_uploads_per_frame: min,
        max_uploads_per_frame: max,
        ..MeshingSettings::default()
    })
}

/// The floor goes through whatever the time, then the budget and the ceiling decide.
#[test]
fn upload_pacing_keeps_the_floor_the_budget_and_the_ceiling() {
    let pacing = pacing(2.0, 2, 5);
    // Floor: even far over budget.
    assert!(pacing.allows(0, ms(50), ms(50)));
    assert!(pacing.allows(1, ms(50), ms(50)));
    assert!(!pacing.allows(2, ms(50), ms(50)));
    // Budget: the next upload must fit, by the estimate.
    assert!(pacing.allows(2, ms(1), Duration::from_micros(990)));
    assert!(!pacing.allows(2, ms(1), Duration::from_micros(1010)));
    // Ceiling: even with time left.
    assert!(pacing.allows(4, Duration::ZERO, Duration::ZERO));
    assert!(!pacing.allows(5, Duration::ZERO, Duration::ZERO));
}

/// Out-of-range settings: no time budget (floor only), a ceiling below the floor raised.
#[test]
fn upload_pacing_survives_bad_settings() {
    for budget in [-1.0, f32::NAN, f32::INFINITY] {
        let pacing = pacing(budget, 3, 10);
        assert!(pacing.allows(2, ms(5), ms(5)), "{budget}: floor");
        assert!(
            !pacing.allows(3, Duration::ZERO, Duration::ZERO),
            "{budget}"
        );
    }
    let pacing = pacing(1.0, 6, 2);
    assert!(
        pacing.allows(5, ms(9), ms(9)),
        "the floor wins over the ceiling"
    );
    assert!(!pacing.allows(6, Duration::ZERO, Duration::ZERO));
}

/// The estimate moves 1/8 of the way to each sample and settles on a steady cost.
#[test]
fn upload_estimate_is_a_moving_average() {
    assert_eq!(next_upload_estimate(Duration::ZERO, ms(8)), ms(1));
    assert_eq!(next_upload_estimate(ms(8), ms(8)), ms(8));
    let mut estimate = Duration::ZERO;
    for _ in 0..100 {
        estimate = next_upload_estimate(estimate, ms(2));
    }
    assert!(ms(2) - estimate < Duration::from_micros(1), "{estimate:?}");
}

/// The floor goes through whatever the time, then the budget decides; unloads also stop at
/// their own ceiling, never below the floor.
#[test]
fn arrival_pacing_keeps_the_floor_the_budget_and_the_unload_ceiling() {
    let pacing = ArrivalPacing::new(&MeshingSettings {
        arrival_budget_ms: 2.0,
        min_arrivals_per_frame: 3,
        max_unloads_per_frame: 5,
        ..MeshingSettings::default()
    });
    assert!(pacing.allows(2, ms(50)), "floor");
    assert!(!pacing.allows(3, ms(2)), "budget spent");
    assert!(pacing.allows(100, ms(1)), "budget left");
    assert!(pacing.allows_unload(2, ms(50)), "floor");
    assert!(pacing.allows_unload(4, ms(1)));
    assert!(!pacing.allows_unload(5, ms(0)), "ceiling");
    assert!(!pacing.allows_unload(3, ms(2)), "budget spent");
    // Bad settings: no time budget, the floor alone (at least one message a frame).
    let bad = ArrivalPacing::new(&MeshingSettings {
        arrival_budget_ms: f32::NAN,
        min_arrivals_per_frame: 0,
        max_unloads_per_frame: 0,
        ..MeshingSettings::default()
    });
    assert!(bad.allows(0, ms(9)));
    assert!(!bad.allows(1, Duration::ZERO));
    assert!(bad.allows_unload(0, ms(9)));
    assert!(!bad.allows_unload(1, Duration::ZERO));
}

const NORTH: Vec3 = Vec3::NEG_Z;

/// At the same distance, the chunk ahead comes before the ones at the side and behind;
/// with no bonus or no direction, nearest first and ties by position.
#[test]
fn chunks_in_front_of_the_camera_come_first() {
    let ahead = ChunkPos::new(0, 0, -3);
    let behind = ChunkPos::new(0, 0, 3);
    let side = ChunkPos::new(3, 0, 0);
    let near_behind = ChunkPos::new(0, 0, 2);
    let far_ahead = ChunkPos::new(0, 0, -5);
    let mut chunks = vec![far_ahead, behind, side, near_behind, ahead];

    let view = ViewPoint::new(ORIGIN, NORTH, 0.5);
    chunks.sort_by_key(|&pos| view.rank(pos));
    // Ahead at 3 ranks as 1.5, near behind as 2, far ahead at 5 as 2.5, behind and side
    // as 3 (tied, by position).
    assert_eq!(chunks, [ahead, near_behind, far_ahead, behind, side]);

    for view in [
        ViewPoint::new(ORIGIN, NORTH, 0.0),
        ViewPoint::new(ORIGIN, Vec3::ZERO, 0.5),
        ViewPoint::nearest(ORIGIN),
    ] {
        chunks.sort_by_key(|&pos| view.rank(pos));
        // Distance 3 ties broken by `ChunkPos` order (x, then y, then z).
        assert_eq!(
            chunks,
            [near_behind, ahead, behind, side, far_ahead],
            "{view:?}"
        );
    }
}

/// The forward vector need not be normalised, the bonus is clamped (a NaN is none), and
/// the player's own chunk comes first even with the strongest bonus.
#[test]
fn view_rank_is_robust() {
    let ahead = ChunkPos::new(0, 0, -3);
    let scaled = ViewPoint::new(ORIGIN, NORTH * 40.0, 0.5);
    assert_eq!(
        scaled.rank(ahead),
        ViewPoint::new(ORIGIN, NORTH, 0.5).rank(ahead)
    );
    assert_eq!(ViewPoint::new(ORIGIN, NORTH, 5.0).bonus, MAX_VIEW_BONUS);
    assert_eq!(ViewPoint::new(ORIGIN, NORTH, f32::NAN).bonus, 0.0);
    assert_eq!(ViewPoint::new(ORIGIN, NORTH, -1.0).bonus, 0.0);
    assert_eq!(ViewPoint::new(ORIGIN, Vec3::NAN, 0.5).forward, Vec3::ZERO);

    let center = ChunkPos::new(-7, 2, 9);
    let forward = Vec3::new(1.0, -0.3, 0.2);
    let view = ViewPoint::new(center, forward, 5.0);
    let mut all: Vec<ChunkPos> = (-3..=3)
        .flat_map(|y| (-3..=3).flat_map(move |z| (-3..=3).map(move |x| center.offset(x, y, z))))
        .collect();
    all.sort_by_key(|&pos| view.rank(pos));
    assert_eq!(all[0], center);
    // The neighbour most nearly ahead ranks at 0.1² of 1 chunk² at most, still above 0.
    let next = view.rank(center.offset(1, 0, 0));
    assert!(next.0 > 0, "{next:?}");
}

/// The queue starts mesh tasks in view order: ahead before behind at equal distance.
#[test]
fn mesh_tasks_start_in_view_order() {
    let registry = registry();
    let world = cube(ORIGIN, 3, &speck(&registry));
    let (ahead, behind) = (ChunkPos::new(0, 0, -1), ChunkPos::new(0, 0, 1));
    let mut queue = queue_for(&world, 1);
    queue.pend(ahead);
    queue.pend(behind);
    let view = ViewPoint::new(ORIGIN, NORTH, 0.5);
    assert_eq!(
        take(&mut queue, &world, &registry, &view),
        [NextChunk::Mesh(ahead)]
    );
    let mut queue = queue_for(&world, 1);
    queue.pend(ahead);
    queue.pend(behind);
    let view = ViewPoint::new(ORIGIN, -NORTH, 0.5);
    assert_eq!(
        take(&mut queue, &world, &registry, &view),
        [NextChunk::Mesh(behind)]
    );
}

/// The ready chunks are ranked once per view point: a turn below the re-rank angle keeps
/// the order (no work), a larger one or a new chunk re-ranks them.
#[test]
fn ready_chunks_are_reranked_only_when_the_view_moves() {
    let registry = registry();
    let world = cube(ORIGIN, 3, &speck(&registry));
    let (ahead, behind) = (ChunkPos::new(0, 0, -1), ChunkPos::new(0, 0, 1));
    let min_cos = 10_f32.to_radians().cos();
    let mut queue = queue_for(&world, 0);
    queue.pend(ahead);
    queue.pend(behind);
    // No slot: nothing taken, the ranks are set from this view.
    let north = ViewPoint::new(ORIGIN, NORTH, 0.5);
    assert!(
        queue
            .take_ready(&world, &registry, &north, min_cos, MOST)
            .is_empty()
    );
    assert_eq!(queue.ready.view, Some(north));
    // 5° off: same ranks.
    let slight = ViewPoint::new(ORIGIN, Quat::from_rotation_y(0.087) * NORTH, 0.5);
    queue.take_ready(&world, &registry, &slight, min_cos, MOST);
    assert_eq!(queue.ready.view, Some(north), "not re-ranked");
    // Turned around: re-ranked, and the chunk behind (now ahead) comes first.
    let south = ViewPoint::new(ORIGIN, -NORTH, 0.5);
    queue.take_ready(&world, &registry, &south, min_cos, MOST);
    assert_eq!(queue.ready.view, Some(south));
    assert_eq!(queue.ready.peek(), Some(behind));
    // Another chunk: re-ranked whatever the turn.
    let moved = ViewPoint::new(ChunkPos::new(0, 0, -1), -NORTH, 0.5);
    queue.take_ready(&world, &registry, &moved, min_cos, MOST);
    assert_eq!(queue.ready.view, Some(moved));
}

#[test]
fn a_synchronous_remesh_discards_older_async_results() {
    let mut queue = MeshQueue::with_max_in_flight(4);
    // Finished but not uploaded yet when the edit lands.
    queue.start(ORIGIN, task(BuiltMesh::NONE));
    collect_until_finished(&mut queue);
    assert_eq!(queue.finished.len(), 1);
    queue.meshed_now(ORIGIN);
    assert!(queue.is_idle());
    // Still in flight when the edit lands: the task is dropped (cancelled).
    queue.start(ORIGIN, task(BuiltMesh::NONE));
    queue.meshed_now(ORIGIN);
    assert!(queue.is_idle());
}

#[test]
fn reloading_a_neighbour_discards_older_async_results() {
    let mut queue = MeshQueue::with_max_in_flight(4);
    queue.chunk_loaded(ORIGIN);
    queue.chunk_loaded(ChunkPos::new(1, 0, 0));
    queue.fresh.clear();
    queue.start(ORIGIN, task(BuiltMesh::NONE));
    collect_until_finished(&mut queue);
    queue.start(ChunkPos::new(1, 0, 0), task(BuiltMesh::NONE));
    queue.chunk_loaded(ChunkPos::new(1, 1, 1));
    assert!(queue.finished.is_empty() && queue.in_flight.is_empty());
    assert!(queue.fresh.contains(&ORIGIN));
}

#[test]
fn a_new_task_replaces_an_older_result_of_the_same_chunk() {
    let mut queue = MeshQueue::with_max_in_flight(4);
    queue.start(ORIGIN, task(some_mesh()));
    collect_until_finished(&mut queue);
    queue.start(ORIGIN, task(BuiltMesh::NONE));
    collect_until_finished(&mut queue);
    assert_eq!(queue.upload_order(&ViewPoint::nearest(ORIGIN)), [[ORIGIN]]);
    let upload = queue.take_finished(ORIGIN).expect("one finished mesh");
    assert!(
        upload.opaque.is_none() && upload.cutout.is_none(),
        "the older mesh must not be shown"
    );
}

/// A set of chunks in a row along x.
fn row(xs: impl IntoIterator<Item = i32>) -> BTreeSet<ChunkPos> {
    xs.into_iter().map(|x| ChunkPos::new(x, 0, 0)).collect()
}

/// The chunks handed out, all to mesh; each gets a task.
fn started(
    queue: &mut MeshQueue,
    world: &VoxelWorld,
    registry: &BlockRegistry,
) -> BTreeSet<ChunkPos> {
    let next = take(queue, world, registry, &ViewPoint::nearest(ORIGIN));
    next.into_iter()
        .map(|next| {
            let NextChunk::Mesh(pos) = next else {
                panic!("{next:?} has no visible face");
            };
            queue.start(pos, task(some_mesh()));
            pos
        })
        .collect()
}

/// The next upload set, taken.
fn uploaded(queue: &mut MeshQueue) -> Option<BTreeSet<ChunkPos>> {
    let first = queue
        .upload_order(&ViewPoint::nearest(ORIGIN))
        .into_iter()
        .next()?;
    for &pos in &first {
        assert!(queue.take_finished(pos).is_some());
    }
    Some(first.into_iter().collect())
}

/// Audit A06: what the server changes is meshed off the frame. The chunks one change shows on
/// start in one frame, whatever the free slots, and are uploaded in one: a change seen on one
/// chunk and not on its neighbour would show a hole.
#[test]
fn the_chunks_of_a_server_change_start_and_show_together() {
    let registry = registry();
    let world = cube(ORIGIN, 3, &speck(&registry));
    let mut queue = queue_for(&world, 1);
    queue.blocks_changed(row([0, 1]), 7);
    // Its light is on its way: nothing is meshed before it, or its new faces would show dark.
    queue.light_landed(6);
    assert!(started(&mut queue, &world, &registry).is_empty());
    queue.light_landed(7);
    assert_eq!(started(&mut queue, &world, &registry), row([0, 1]));
    assert_eq!(queue.in_flight.len(), 2);
    // One of the two finished: neither shows.
    let slow = queue.in_flight.remove(&ChunkPos::new(1, 0, 0)).unwrap();
    collect_until_finished(&mut queue);
    assert_eq!(uploaded(&mut queue), None);
    queue.in_flight.insert(ChunkPos::new(1, 0, 0), slow);
    collect_until_finished(&mut queue);
    assert_eq!(uploaded(&mut queue), Some(row([0, 1])));
    assert!(queue.is_idle() && queue.together.is_empty());
}

/// Changes that share a chunk are meshed from one state of the world: all their chunks start
/// together, those whose light has not landed too, up to what a frame shows; the rest follows.
#[test]
fn changes_that_share_a_chunk_start_together_up_to_a_frames_uploads() {
    let registry = registry();
    let world = cube(ORIGIN, 6, &speck(&registry));
    let mut queue = queue_for(&world, 1);
    queue.blocks_changed(row([0, 1]), 1);
    queue.blocks_changed(row([1, 2]), 2);
    queue.blocks_changed(row([4, 5]), 3);
    queue.light_landed(1);
    assert_eq!(started(&mut queue, &world, &registry), row(0..=2));
    collect_until_finished(&mut queue);
    assert_eq!(uploaded(&mut queue), Some(row(0..=2)));
    // Asked again for its light alone, a chunk brings the change it is part of.
    queue.mesh_again(ChunkPos::new(5, 0, 0));
    assert_eq!(started(&mut queue, &world, &registry), row([4, 5]));
    collect_until_finished(&mut queue);
    assert_eq!(uploaded(&mut queue), Some(row([4, 5])));
    queue.light_landed(3);
    assert!(queue.is_idle(), "nothing meshed twice");

    // A chain longer than a frame shows (8 here): in several sets, none lost.
    for x in -5..5 {
        queue.blocks_changed(row([x, x + 1]), 4);
    }
    queue.light_landed(4);
    let mut shown = BTreeSet::new();
    for _ in 0..20 {
        assert!(started(&mut queue, &world, &registry).len() <= MOST);
        collect_until_finished(&mut queue);
        while let Some(set) = uploaded(&mut queue) {
            assert!(set.len() <= MOST);
            shown.extend(set);
        }
    }
    assert_eq!(shown, row(-5..=5));
    assert!(queue.is_idle());
}

/// A chunk that changes again before its mesh is done keeps that mesh, and is meshed again once
/// it is shown. Failed before with the light's changes: each one cancelled the mesh, so a chunk
/// changing at every tick (a fluid flowing in it) never showed.
#[test]
fn a_chunk_that_keeps_changing_still_shows() {
    let registry = registry();
    let world = cube(ORIGIN, 3, &speck(&registry));
    let mut queue = queue_for(&world, 2);
    queue.blocks_changed(row([0]), 1);
    queue.light_landed(1);
    assert_eq!(started(&mut queue, &world, &registry), row([0]));
    // While it is meshed: its light, then a block shared with its neighbour.
    queue.mesh_again(ORIGIN);
    queue.blocks_changed(row([0, 1]), 2);
    queue.light_landed(2);
    assert!(started(&mut queue, &world, &registry).is_empty());
    assert_eq!(queue.in_flight.len(), 1, "not cancelled");
    collect_until_finished(&mut queue);
    assert_eq!(uploaded(&mut queue), Some(row([0])));
    assert_eq!(started(&mut queue, &world, &registry), row([0, 1]));
    // One of a set waiting for the others is not started again either: they show together.
    let slow = queue.in_flight.remove(&ChunkPos::new(1, 0, 0)).unwrap();
    collect_until_finished(&mut queue);
    queue.in_flight.insert(ChunkPos::new(1, 0, 0), slow);
    queue.mesh_again(ORIGIN);
    assert!(started(&mut queue, &world, &registry).is_empty());
    collect_until_finished(&mut queue);
    assert_eq!(uploaded(&mut queue), Some(row([0, 1])));
    assert_eq!(started(&mut queue, &world, &registry), row([0]));
}

/// The player edits a chunk the server changed: it shows at once, and the change's other chunks
/// do not wait for it. A chunk of a set loaded again starts the set again; one unloaded leaves.
#[test]
fn a_set_survives_the_loss_of_a_chunk() {
    let registry = registry();
    let world = cube(ORIGIN, 3, &speck(&registry));
    let mut queue = queue_for(&world, 4);
    queue.blocks_changed(row([0, 1]), 1);
    queue.meshed_now(ORIGIN);
    queue.light_landed(1);
    assert_eq!(started(&mut queue, &world, &registry), row([1]));
    collect_until_finished(&mut queue);
    assert_eq!(uploaded(&mut queue), Some(row([1])));

    // Remeshed at once while its set is being meshed.
    queue.blocks_changed(row([0, 1]), 2);
    queue.light_landed(2);
    assert_eq!(started(&mut queue, &world, &registry), row([0, 1]));
    queue.meshed_now(ORIGIN);
    collect_until_finished(&mut queue);
    assert_eq!(uploaded(&mut queue), Some(row([1])));

    // The set starts again, whole, when a chunk of it is asked again from scratch.
    queue.blocks_changed(row([0, 1]), 3);
    queue.light_landed(3);
    assert_eq!(started(&mut queue, &world, &registry), row([0, 1]));
    collect_until_finished(&mut queue);
    queue.pend(ORIGIN);
    assert_eq!(uploaded(&mut queue), None);
    assert_eq!(started(&mut queue, &world, &registry), row([0, 1]));

    // One leaves: the other shows, and a change of a chunk that left waits for nothing.
    queue.chunk_unloaded(ORIGIN);
    collect_until_finished(&mut queue);
    assert_eq!(uploaded(&mut queue), Some(row([1])));
    queue.blocks_changed(row([0]), 4);
    queue.light_landed(4);
    assert!(started(&mut queue, &world, &registry).is_empty());
    assert!(queue.is_idle(), "{:?}", queue.changes);
}

/// Bumpy stone terrain crossing chunk borders (x and z in `-2..2`, y in `-1..=0`), in a
/// one-chunk shell of air, like the server's world.
fn bumpy_world(registry: &BlockRegistry) -> VoxelWorld {
    let stone = stone(registry);
    let mut world = VoxelWorld::default();
    for cx in -3..=2 {
        for cz in -3..=2 {
            for cy in -2..=1 {
                let pos = ChunkPos::new(cx, cy, cz);
                let mut chunk = ChunkStorage::default();
                if (-2..2).contains(&cx) && (-2..2).contains(&cz) && (-1..=0).contains(&cy) {
                    for local in LocalPos::all() {
                        let p = pos.block(local);
                        if p.y < (p.x * 7 + p.z * 13).rem_euclid(9) - 4 {
                            chunk.set(local, stone);
                        }
                    }
                    chunk.compact();
                }
                world.insert_chunk(pos, chunk);
            }
        }
    }
    world
}

/// Headless app with the chunk and meshing plugins, `world` loaded but not queued.
fn headless_app(registry: &BlockRegistry, world: VoxelWorld) -> App {
    let mut app = App::new();
    app.add_plugins(MinimalPlugins)
        .init_resource::<Assets<Mesh>>()
        .insert_resource(Blocks(registry.clone()))
        .insert_resource(world)
        .add_plugins((chunks::plugin, crate::terrain::light::plugin, plugin));
    app
}

/// Tells the queue about every chunk of the app's world, as `world_sync` does for each
/// chunk it inserts.
fn load_all(app: &mut App) {
    let positions: Vec<ChunkPos> = app
        .world()
        .resource::<VoxelWorld>()
        .chunk_positions()
        .collect();
    let mut queue = app.world_mut().resource_mut::<MeshQueue>();
    for pos in positions {
        queue.chunk_loaded(pos);
    }
}

/// Runs frames until nothing is pending, meshing or waiting for upload.
fn update_until_idle(app: &mut App) -> usize {
    let start = Instant::now();
    let mut frames = 1;
    app.update();
    while !app.world().resource::<MeshQueue>().is_idle() {
        assert!(
            start.elapsed() < Duration::from_secs(120),
            "meshing never ends"
        );
        app.update();
        frames += 1;
    }
    frames
}

/// The mesh the scene shows for chunk `pos`, if any.
fn shown_mesh(app: &App, pos: ChunkPos) -> Option<Mesh> {
    let handle = app.world().resource::<ChunkEntities>().handle(pos)?;
    app.world().resource::<Assets<Mesh>>().get(handle).cloned()
}

/// The mesh of chunk `pos` built the way the edit path did before P1: 34³ reads through
/// `VoxelWorld::block` on the main thread, then the same mesher and conversion.
fn reference_mesh(app: &App, pos: ChunkPos) -> Option<Mesh> {
    let world = app.world().resource::<VoxelWorld>();
    let registry = app.world().resource::<Blocks>();
    let looks = &app.world().resource::<Appearances>().0;
    let light = app
        .world()
        .resource::<crate::terrain::light::TerrainLight>()
        .around(pos);
    let padded =
        PaddedChunk::sample(pos, |p| block_or_air(world, p)).with_light(pos, |p| light.light_at(p));
    to_bevy_mesh(mesh_greedy(&padded, registry, looks), looks)
}

/// Headless app: the pipeline ends idle with a mesh entity for exactly the non-empty
/// chunks whose neighbours are loaded, the meshes a synchronous pass would build.
#[test]
fn headless_app_meshes_exactly_the_chunks_with_loaded_neighbours() {
    let registry = registry();
    let world = bumpy_world(&registry);
    let mut app = headless_app(&registry, world.clone());
    let mut queue = app.world_mut().resource_mut::<MeshQueue>();
    for pos in world.chunk_positions() {
        queue.chunk_loaded(pos);
    }

    let start = Instant::now();
    let frames = update_until_idle(&mut app);
    let meshed: BTreeSet<ChunkPos> = app
        .world()
        .resource::<ChunkEntities>()
        .positions()
        .collect();
    println!(
        "{} of {} chunks meshed in {frames} frames, {:?}, {} skipped",
        meshed.len(),
        world.chunk_positions().count(),
        start.elapsed(),
        app.world().resource::<MeshQueue>().skipped(),
    );

    let expected: BTreeSet<ChunkPos> = world
        .chunk_positions()
        .filter(|&pos| neighbours_ready(&world, pos))
        .filter(|&pos| reference_mesh(&app, pos).is_some())
        .collect();
    assert!(!expected.is_empty());
    assert_eq!(meshed, expected);
    assert_eq!(app.world().resource::<Assets<Mesh>>().len(), expected.len());
    // The running totals are the sum of the meshes shown (stage 3: no walk to count).
    let (mut vertices, mut triangles) = (0, 0);
    for &pos in &expected {
        let size = reference_mesh(&app, pos)
            .as_ref()
            .and_then(chunks::MeshSize::of)
            .expect("a mesh with data");
        vertices += size.vertices;
        triangles += size.triangles;
    }
    let totals = app.world().resource::<ChunkEntities>().totals();
    assert_eq!((totals.vertices, totals.triangles), (vertices, triangles));
    assert!(vertices > 0);
    for pos in expected {
        assert!(
            shown_mesh(&app, pos) == reference_mesh(&app, pos),
            "{pos:?}"
        );
    }
    assert!(
        app.world().resource::<MeshQueue>().skipped() > 0,
        "the air shell is skipped"
    );
}

fn remesh_edit(
    In(edit): In<BlockPos>,
    world: Res<'_, VoxelWorld>,
    blocks: Res<'_, Blocks>,
    light: Res<'_, crate::terrain::light::TerrainLight>,
    mut chunks: ChunkMeshes<'_, '_>,
) {
    chunks.remesh_now(edit.chunks_to_remesh(), &world, &blocks, &light);
}

/// An edit at a chunk corner remeshes the 8 chunks around it in one system run (one
/// frame), each mesh equal to the one the old main-thread path built, with no async task.
#[test]
fn an_edit_remeshes_its_chunks_in_the_same_frame_as_before() {
    let registry = registry();
    let mut app = headless_app(&registry, bumpy_world(&registry));
    let positions: Vec<ChunkPos> = app
        .world()
        .resource::<VoxelWorld>()
        .chunk_positions()
        .collect();
    let mut queue = app.world_mut().resource_mut::<MeshQueue>();
    for pos in positions {
        queue.chunk_loaded(pos);
    }
    update_until_idle(&mut app);
    let before = shown_mesh(&app, ORIGIN);

    // A floating stone at the corner shared by 8 chunks.
    let edit = BlockPos::new(0, 0, 0);
    let changed = app
        .world_mut()
        .resource_mut::<VoxelWorld>()
        .set_block(edit, stone(&registry));
    assert_eq!(changed, Some(BlockId::AIR));
    app.world_mut()
        .run_system_once_with(remesh_edit, edit)
        .expect("the remesh system runs");

    let remeshed: Vec<ChunkPos> = edit.chunks_to_remesh().collect();
    assert_eq!(remeshed.len(), 8);
    for pos in remeshed {
        assert!(
            shown_mesh(&app, pos) == reference_mesh(&app, pos),
            "{pos:?} differs from the main-thread mesh"
        );
    }
    assert!(shown_mesh(&app, ORIGIN) != before, "the edit shows");
    assert!(
        app.world().resource::<MeshQueue>().is_idle(),
        "no async task"
    );
}

/// Step K13: a block that came down shows where it landed when its copy gets there, not before:
/// until then the chunk is meshed as if it were in neither place, now and by an async task.
#[test]
fn a_block_shows_where_it_landed_once_its_copy_is_there() {
    use bevy::time::TimeUpdateStrategy;

    use crate::terrain::fall::columns::{DropContext, Drops};
    use crate::terrain::light::LightWorker;

    let registry = registry();
    let stone = stone(&registry);
    let mut app = headless_app(&registry, VoxelWorld::default());
    // The time stands still until the copy is to move.
    app.add_plugins(crate::terrain::fall::plugin)
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::ZERO));
    let stored = cube(ORIGIN, 2, &speck(&registry));
    app.world_mut()
        .resource_scope(|world, mut light: Mut<'_, LightWorker>| {
            let mut voxels = world.resource_mut::<VoxelWorld>();
            for pos in stored.chunk_positions() {
                let chunk = stored.chunk(pos).unwrap().clone();
                let sky = game_voxel::ColumnMask::FULL;
                light.store_chunk(&mut voxels, pos, chunk, None, None, sky);
            }
        });
    update_until_idle(&mut app);

    // The stone of `speck`, down to the chunk's lowest layer, in the meshes of two chunks.
    let (from, to) = (BlockPos::new(5, 5, 5), BlockPos::new(5, 0, 5));
    let set = |app: &mut App, pos, block| {
        let mut world = app.world_mut().resource_mut::<VoxelWorld>();
        world.set_block(pos, block).unwrap();
    };
    set(&mut app, from, BlockId::AIR);
    let without = [ORIGIN, to.chunk().offset(0, -1, 0)].map(|pos| (pos, reference_mesh(&app, pos)));
    set(&mut app, from, stone);
    // As the server's messages do: told, then the changes, then what leaves meshed at once.
    let fall =
        move |mut world: ResMut<'_, VoxelWorld>,
              mut drops: ResMut<'_, Drops>,
              mut lights: ParamSet<'_, '_, (DropContext<'_>, ResMut<'_, LightWorker>)>| {
            let column = game_protocol::FallenColumn {
                bottom: from,
                height: 1,
                distance: 5,
            };
            drops.open(&[column], &world, &lights.p0());
            let mut light = lights.p1();
            for (pos, block) in [(from, BlockId::AIR), (to, stone)] {
                light.write(
                    &mut world,
                    pos,
                    game_voxel::Cell::single(block),
                    BlockId::AIR,
                );
            }
            light.show_now(drops.leaving().iter().copied());
        };
    app.world_mut().run_system_once(fall).unwrap();
    app.update();
    let in_neither = |app: &App| {
        for (pos, mesh) in &without {
            assert!(shown_mesh(app, *pos) == *mesh, "{pos:?}");
        }
    };
    in_neither(&app);
    app.world_mut()
        .resource_mut::<MeshQueue>()
        .mesh_again(ORIGIN);
    update_until_idle(&mut app);
    in_neither(&app);

    // 300 ms for a block, five of them: 670 ms.
    let frame = Duration::from_millis(50);
    app.insert_resource(TimeUpdateStrategy::ManualDuration(frame));
    for _ in 0..20 {
        app.update();
        // One or the other in every frame: never both, never none.
        let coming = !app.world().resource::<Drops>().is_calm();
        assert_eq!(shown_mesh(&app, ORIGIN) == without[0].1, coming);
    }
    update_until_idle(&mut app);
    assert!(app.world().resource::<Drops>().is_calm());
    for (pos, _) in &without {
        let mesh = shown_mesh(&app, *pos);
        assert!(mesh == reference_mesh(&app, *pos), "{pos:?}");
    }
    assert!(shown_mesh(&app, ORIGIN) != without[0].1, "it landed");
}

/// Audit A06. Failed before: a block the server changed was meshed in its frame, up to 8 chunks
/// while the frame waited, and again when its light landed. It now shows a few frames later, in
/// one frame on every chunk it touches, as the mesh of the world it left.
#[test]
fn a_server_change_shows_on_all_its_chunks_in_one_later_frame() {
    let registry = registry();
    let mut app = headless_app(&registry, VoxelWorld::default());
    let bumpy = bumpy_world(&registry);
    app.world_mut().resource_scope(
        |world, mut light: Mut<'_, crate::terrain::light::LightWorker>| {
            let mut voxels = world.resource_mut::<VoxelWorld>();
            for pos in bumpy.chunk_positions() {
                let chunk = bumpy.chunk(pos).unwrap().clone();
                let sky = game_voxel::ColumnMask::FULL;
                light.store_chunk(&mut voxels, pos, chunk, None, None, sky);
            }
        },
    );
    update_until_idle(&mut app);

    // A floating block at the corner shared by 8 chunks.
    let edit = BlockPos::new(0, 0, 0);
    let touched: Vec<ChunkPos> = edit.chunks_to_remesh().collect();
    let shown = |app: &App| -> Vec<Option<Mesh>> {
        touched.iter().map(|&pos| shown_mesh(app, pos)).collect()
    };
    let before = shown(&app);
    app.world_mut().resource_scope(
        |world, mut light: Mut<'_, crate::terrain::light::LightWorker>| {
            let mut voxels = world.resource_mut::<VoxelWorld>();
            let cell = game_voxel::Cell::single(stone(&registry));
            light.write(&mut voxels, edit, cell, BlockId::AIR);
            let mut together = Together::default();
            together.join(edit.chunks_to_remesh(), 32);
            light.show_together(together);
        },
    );
    app.update();
    assert!(shown(&app) == before, "nothing meshed in the frame");
    let start = Instant::now();
    while shown(&app) == before {
        assert!(start.elapsed() < Duration::from_secs(60), "never shown");
        app.update();
    }
    // The frame that shows it on one chunk shows it on all.
    for &pos in &touched {
        assert!(
            shown_mesh(&app, pos) == reference_mesh(&app, pos),
            "{pos:?} shows another state of the world"
        );
    }
}

/// Review of the light thread (ADR 0042 amendment of 2026-12-21): an edit's synchronous
/// remesh never meshes a chunk whose arrival's light is not published yet, nor one beside it
/// (it would read that chunk dark); once the light lands, the chunk is meshed.
#[test]
fn an_edit_never_meshes_a_chunk_whose_light_is_in_flight() {
    let registry = registry();
    let mut app = headless_app(&registry, VoxelWorld::default());
    let chunks: Vec<(ChunkPos, ChunkStorage)> = {
        let cube = cube(ORIGIN, 1, &speck(&registry));
        cube.chunk_positions()
            .map(|pos| (pos, cube.chunk(pos).unwrap().clone()))
            .collect()
    };
    app.world_mut().resource_scope(
        |world, mut light: Mut<'_, crate::terrain::light::LightWorker>| {
            let mut voxels = world.resource_mut::<VoxelWorld>();
            for (pos, chunk) in chunks {
                light.store_chunk(
                    &mut voxels,
                    pos,
                    chunk,
                    None,
                    None,
                    game_voxel::ColumnMask::FULL,
                );
            }
        },
    );
    // Blocks stored, light not published: the edit shows nothing yet.
    app.world_mut()
        .run_system_once_with(remesh_edit, ORIGIN.block(LocalPos::new(5, 5, 5).unwrap()))
        .expect("the remesh system runs");
    assert!(
        shown_mesh(&app, ORIGIN).is_none(),
        "meshed with its light in flight"
    );
    // The light lands (inline): the chunk is queued and meshed.
    update_until_idle(&mut app);
    assert!(shown_mesh(&app, ORIGIN).is_some(), "meshed once lit");
}

/// Chunk entities are spawned without CPU culling when the GPU culls (`terrain::culling`),
/// and keep it otherwise: render world not answered yet, no GPU culling, or headless.
#[test]
fn chunk_entities_opt_out_of_cpu_culling_only_when_the_gpu_culls() {
    use bevy::camera::visibility::NoCpuCulling;

    use crate::terrain::chunks::TerrainChunk;

    let registry = registry();
    for answer in [None, Some(None), Some(Some(false)), Some(Some(true))] {
        // Only the centre chunk has its 26 neighbours: one mesh entity.
        let world = cube(ORIGIN, 1, &speck(&registry));
        let mut app = headless_app(&registry, world);
        if let Some(answer) = answer {
            let culling = GpuCulling::default();
            culling.record(answer);
            app.insert_resource(culling);
        }
        load_all(&mut app);
        update_until_idle(&mut app);
        let flags: Vec<bool> = app
            .world_mut()
            .query_filtered::<Has<NoCpuCulling>, With<TerrainChunk>>()
            .iter(app.world())
            .collect();
        assert_eq!(flags, [answer == Some(Some(true))], "{answer:?}");
    }
}

/// A chunk replaced by uniform stone inside uniform stone loses its mesh in one frame,
/// with no task for it or for its 26 neighbours (all buried too).
#[test]
fn a_buried_chunk_loses_its_mesh_without_a_task() {
    let registry = registry();
    let solid = ChunkStorage::Uniform(stone(&registry));
    let mut world = cube(ORIGIN, 2, &solid);
    let mut pocket = solid.clone();
    pocket.set(
        LocalPos::new(16, 16, 16).expect("in the chunk"),
        BlockId::AIR,
    );
    world.insert_chunk(ORIGIN, pocket);
    let mut app = headless_app(&registry, world);
    load_all(&mut app);
    update_until_idle(&mut app);
    assert!(shown_mesh(&app, ORIGIN).is_some(), "the pocket's faces");
    let skipped = app.world().resource::<MeshQueue>().skipped();

    app.world_mut()
        .resource_mut::<VoxelWorld>()
        .insert_chunk(ORIGIN, solid);
    app.world_mut()
        .resource_mut::<MeshQueue>()
        .chunk_loaded(ORIGIN);
    app.update();
    let queue = app.world().resource::<MeshQueue>();
    assert!(queue.is_idle(), "no task started");
    assert_eq!(queue.skipped() - skipped, 27);
    assert!(
        app.world()
            .resource::<ChunkEntities>()
            .handle(ORIGIN)
            .is_none()
    );
}
