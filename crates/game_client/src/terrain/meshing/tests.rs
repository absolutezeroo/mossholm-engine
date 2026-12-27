//! Tests of the chunk mesh pipeline: the queue's readiness and order, the pacing, and
//! headless apps that mesh whole worlds and edits.

mod app;
mod pacing;
mod together;
mod view;

use std::time::{Duration, Instant};

use bevy::asset::RenderAssetUsages;
use bevy::render::render_resource::PrimitiveTopology;
use bevy::tasks::{AsyncComputeTaskPool, Task, TaskPool};
use game_voxel::{BlockId, BlockPos, ChunkStorage, LocalPos, WORLD_MAX_Y};

use super::*;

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
        ..BuiltMesh::NONE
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
        self.requeue(pos, Reason::Arrival);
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

/// The limit follows the settings: more chunks are handed out in one go when it rises, and the
/// queue is behind only while one that could be meshed is left.
#[test]
fn a_raised_limit_hands_out_more_chunks_at_once() {
    let registry = registry();
    let world = cube(ORIGIN, 2, &speck(&registry));
    let mut queue = queue_for(&world, 1);
    for x in -1..=1 {
        queue.pend(ChunkPos::new(x, 0, 0));
    }
    let view = ViewPoint::nearest(ORIGIN);
    assert_eq!(take(&mut queue, &world, &registry, &view).len(), 1);
    assert!(queue.is_behind(), "two are left");
    queue.limit_in_flight(8);
    assert_eq!(take(&mut queue, &world, &registry, &view).len(), 2);
    assert!(!queue.is_behind());
    queue.limit_in_flight(0);
    queue.pend(ORIGIN);
    assert_eq!(
        take(&mut queue, &world, &registry, &view),
        [NextChunk::Mesh(ORIGIN)],
        "never none"
    );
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

    let looks = game_voxel::appearance::BlockAppearances::default().with_fluids(
        registry
            .ids()
            .map(|id| {
                Some(game_voxel::appearance::FluidLook {
                    translucent: registry.block_type(id) == registry.block_type(water),
                    ..game_voxel::appearance::FluidLook::default()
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
fn a_mesh_made_for_nothing_is_counted_with_its_cause() {
    let ended = |ending: Ending| MESHES.ended_as(ending as u8);
    let mut queue = MeshQueue::with_max_in_flight(4);
    queue.chunk_loaded(ORIGIN);
    queue.start(ORIGIN, task(some_mesh()));
    // Its light changed: the mesh being made is still shown.
    queue.mesh_again(ORIGIN, Reason::Light);
    assert_eq!(thrown_away(), 0);
    // Its blocks came again.
    queue.chunk_loaded(ORIGIN);
    assert_eq!(ended(Ending::Replaced), 1);
    queue.start(ORIGIN, task(some_mesh()));
    collect_until_finished(&mut queue);
    queue.chunk_unloaded(ORIGIN);
    assert_eq!((ended(Ending::Unloaded), thrown_away()), (1, 2));
    // Waiting only, then gone: nothing was lost.
    queue.chunk_loaded(ORIGIN);
    queue.chunk_unloaded(ORIGIN);
    assert_eq!((ended(Ending::NeverStarted), thrown_away()), (1, 2));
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

/// A chunk's faces put in runs are the ones it had, some named twice; what is blended keeps its
/// order, and nothing is put in runs unless asked.
#[test]
fn a_mesh_in_runs_has_the_same_faces() {
    let registry = registry();
    let looks = game_voxel::appearance::BlockAppearances::default();
    let mut chunk = ChunkStorage::default();
    for x in 5..12 {
        chunk.set(LocalPos::new(x, x, 9).unwrap(), stone(&registry));
    }
    let air = ChunkStorage::default();
    let hood = Neighbourhood::collect(ORIGIN, |pos| {
        Some(if pos == ORIGIN { &chunk } else { &air })
    });
    let none = Neighbourhood::collect(ORIGIN, |_| None);
    let light = crate::terrain::light::TerrainLight::default().around(ORIGIN);
    let built = |in_runs| {
        let picture = crate::terrain::chunks::Picture {
            in_runs,
            ..Default::default()
        };
        build_mesh(&hood, &none, &none, &light, &picture, &registry, &looks)
    };
    let (plain, turned) = (built(false), built(true));
    assert!(plain.opaque_runs.is_none() && turned.cutout_runs.is_none());
    let faces = |mesh: &Mesh| -> Vec<usize> {
        let indices: Vec<usize> = mesh.indices().unwrap().iter().collect();
        indices.chunks(6).map(|face| face[0] / 4).collect()
    };
    let (plain, runs) = (plain.opaque.unwrap(), turned.opaque_runs.unwrap());
    let turned = turned.opaque.unwrap();
    assert_eq!(
        crate::terrain::chunks::MeshSize::of(&plain),
        crate::terrain::chunks::MeshSize::of(&turned)
    );
    assert_eq!(faces(&turned).len() * 6, runs.total() as usize);
    let mut same = faces(&turned);
    same.sort_unstable();
    same.dedup();
    assert_eq!(same, faces(&plain));
    assert!(faces(&turned).len() > same.len());
}

/// A chunk no lamp reaches is in lighter vertices that say as much, its indices and bounds the same;
/// one lamp, and all of it is in full ones; nothing is lighter unless asked.
#[test]
fn a_mesh_without_lamp_light_has_lighter_vertices() {
    use crate::terrain::vertex::TERRAIN_VERTEX;
    use crate::terrain::vertex::looks::{LIGHT_VERTEX, LookNumbers};
    use bevy::mesh::VertexAttributeValues;
    use game_voxel::chunk::ColumnMask;
    use game_voxel::light::{ChunkCells, ChunkSource, LightHood, LightWorld};

    struct Alone(ChunkStorage);

    impl ChunkSource for Alone {
        fn chunk(&self, pos: ChunkPos) -> Option<ChunkCells<'_>> {
            (pos == ORIGIN).then_some(ChunkCells {
                blocks: &self.0,
                seconds: None,
                fluids: None,
            })
        }
    }

    let registry = registry();
    let looks = game_voxel::appearance::BlockAppearances::default();
    let mut chunk = ChunkStorage::default();
    for x in 5..12 {
        chunk.set(LocalPos::new(x, x, 9).unwrap(), stone(&registry));
    }
    let air = ChunkStorage::default();
    let hood = Neighbourhood::collect(ORIGIN, |pos| {
        Some(if pos == ORIGIN { &chunk } else { &air })
    });
    let none = Neighbourhood::collect(ORIGIN, |_| None);
    let lamp = registry
        .id_of("mossholm_survival:amber_lamp[lit=true]")
        .unwrap();
    // Under the open sky, a lamp by the blocks or none.
    let lit = |lamp: BlockId| {
        let mut blocks = chunk.clone();
        blocks.set(LocalPos::new(5, 7, 9).unwrap(), lamp);
        let mut light = LightWorld::default();
        light.arrive(ORIGIN, ColumnMask::FULL, &Alone(blocks), &registry);
        LightHood::collect(ORIGIN, |pos| light.shared_chunk(pos).cloned())
    };
    let (dark, bright) = (lit(BlockId::AIR), lit(lamp));
    let numbers = LookNumbers::default();
    let built = |light: &LightHood, looks_of: Option<&LookNumbers>, in_runs| {
        let picture = crate::terrain::chunks::Picture {
            in_runs,
            looks: looks_of.cloned(),
            ..Default::default()
        };
        let built = build_mesh(&hood, &none, &none, light, &picture, &registry, &looks);
        built.opaque.unwrap()
    };
    for in_runs in [false, true] {
        let (full, lighter) = (
            built(&dark, None, in_runs),
            built(&dark, Some(&numbers), in_runs),
        );
        assert!(!lighter.contains_attribute(TERRAIN_VERTEX));
        let (
            Some(VertexAttributeValues::Uint32x3(words)),
            Some(VertexAttributeValues::Uint32x2(light)),
        ) = (
            full.attribute(TERRAIN_VERTEX),
            lighter.attribute(LIGHT_VERTEX),
        )
        else {
            panic!("not the layouts expected");
        };
        let same: Vec<_> = light
            .iter()
            .filter_map(|&words| numbers.full(words))
            .collect();
        assert_eq!(&same, words);
        assert_eq!(lighter.indices(), full.indices());
        assert_eq!(lighter.final_aabb, full.final_aabb);
        assert_eq!(lighter.get_vertex_size(), 8);
        let lit = built(&bright, Some(&numbers), in_runs);
        assert_eq!(lit.get_vertex_size(), 12);
        assert!(lit.contains_attribute(TERRAIN_VERTEX));
    }
}
