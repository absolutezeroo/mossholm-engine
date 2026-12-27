//! Headless apps that mesh whole worlds and edits.

use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use bevy::ecs::system::RunSystemOnce;
use game_voxel::{
    BlockId, BlockPos, ChunkStorage, LocalPos,
    mesher::{PaddedChunk, mesh_greedy},
};

use super::{ORIGIN, cube, registry, some_mesh, speck, stone};
use crate::terrain::chunks::{self, Appearances, ChunkEntities, block_or_air, to_bevy_mesh};
use crate::terrain::culling::GpuCulling;
use crate::terrain::meshing::*;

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

/// A block that came down shows where it landed when its copy gets there, not before:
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
                let sky = game_voxel::chunk::ColumnMask::FULL;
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
            light.show_copies(drops.leaving().iter().copied());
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
        .mesh_again(ORIGIN, Reason::Light);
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

/// Failed before: a block the server changed was meshed in its frame, up to 8 chunks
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
                let sky = game_voxel::chunk::ColumnMask::FULL;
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
                    game_voxel::chunk::ColumnMask::FULL,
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

/// What is blended stays culled on the CPU: Bevy sorts and draws one by one all it is not told to
/// leave out (`terrain::culling`).
#[test]
fn a_chunks_blended_faces_are_culled_on_the_cpu() {
    use bevy::camera::visibility::NoCpuCulling;

    use crate::terrain::chunks::{Blended, TerrainChunk};

    fn show(In(mesh): In<BuiltMesh>, mut chunks: ChunkMeshes<'_, '_>) {
        chunks.apply(ORIGIN, mesh);
    }
    let registry = registry();
    let mut app = headless_app(&registry, cube(ORIGIN, 1, &speck(&registry)));
    let culling = GpuCulling::default();
    culling.record(Some(true));
    app.insert_resource(culling);
    let mesh = BuiltMesh {
        translucent: some_mesh().opaque,
        cutout: some_mesh().opaque,
        ..some_mesh()
    };
    app.world_mut()
        .run_system_once_with(show, mesh)
        .expect("the system runs");
    app.update();
    let mut flags: Vec<(bool, bool)> = app
        .world_mut()
        .query_filtered::<(Has<Blended>, Has<NoCpuCulling>), With<TerrainChunk>>()
        .iter(app.world())
        .collect();
    flags.sort_unstable();
    assert_eq!(flags, [(false, true), (false, true), (true, false)]);
}

/// A chunk's entity is given its mesh's bounds with it, and those of the mesh an edit replaces it
/// by, without Bevy looking for them: else the card culls it by the bounds it had before.
#[test]
fn a_chunks_bounds_are_its_meshs_also_after_an_edit() {
    use bevy::camera::primitives::{Aabb, MeshAabb};
    use bevy::camera::visibility::NoAutoAabb;

    use crate::terrain::chunks::TerrainChunk;

    let registry = registry();
    // Only the centre chunk has its 26 neighbours: one mesh entity.
    let mut app = headless_app(&registry, cube(ORIGIN, 1, &speck(&registry)));
    load_all(&mut app);
    update_until_idle(&mut app);
    let bounds = |app: &mut App| {
        let mut chunks = app
            .world_mut()
            .query_filtered::<&Aabb, (With<TerrainChunk>, With<NoAutoAabb>)>();
        *chunks.single(app.world()).expect("one chunk, with bounds")
    };
    let before = bounds(&mut app);
    let drawn = shown_mesh(&app, ORIGIN).and_then(|mesh| mesh.get_aabb());
    assert_eq!(Some(before), drawn);

    let edit = ORIGIN.block(LocalPos::new(20, 25, 9).expect("in the chunk"));
    app.world_mut()
        .resource_mut::<VoxelWorld>()
        .set_block(edit, stone(&registry));
    app.world_mut()
        .run_system_once_with(remesh_edit, edit)
        .expect("the remesh system runs");
    let after = bounds(&mut app);
    let drawn = shown_mesh(&app, ORIGIN).and_then(|mesh| mesh.get_aabb());
    assert_eq!(Some(after), drawn);
    assert!(after.max().y >= 26.0 && before.max().y < 26.0, "{after:?}");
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

/// Seen from afar, the holes of a chunk's blocks are closed, and open again when the player comes
/// back; a chunk that holds no such block is left alone.
#[test]
fn holes_close_and_open_with_the_distance() {
    let registry = registry();
    let leaves = registry
        .ids()
        .find(|&id| {
            registry
                .name(id)
                .is_some_and(|name| name.starts_with("mossholm_survival:oak_leaves"))
        })
        .expect("the shipped pack has oak leaves");
    let mut world = cube(ORIGIN, 2, &speck(&registry));
    let mut canopy = ChunkStorage::default();
    for local in LocalPos::all().filter(|p| (8..24).contains(&p.y())) {
        canopy.set(local, leaves);
    }
    world.insert_chunk(ORIGIN, canopy);
    let mut app = headless_app(&registry, world);
    let filled = registry.ids().map(|id| id == leaves).collect();
    app.insert_resource(Appearances::new(
        game_voxel::appearance::BlockAppearances::default().with_filled_afar(filled),
    ));
    app.world_mut()
        .resource_mut::<MeshingSettings>()
        .fill_holes_from = 4;
    let middle = |chunk: i32| (chunk * 32 + 16) * game_voxel::SUB_BLOCK_UNITS;
    let at = |x: i32| {
        SimPos(game_voxel::SubBlockPos::new(
            middle(x),
            middle(0),
            middle(0),
        ))
    };
    let player = app.world_mut().spawn((LocalPlayer, at(0))).id();
    load_all(&mut app);
    update_until_idle(&mut app);
    let closed = |app: &App| shown_mesh(app, ORIGIN).is_some();
    assert!(
        !closed(&app),
        "near, its leaves are among the faces with holes"
    );
    // The mesh of the chunk beside is taken away: only meshing it again would put one back.
    let beside = ChunkPos::new(1, 0, 0);
    let handle = app
        .world()
        .resource::<ChunkEntities>()
        .handle(beside)
        .cloned()
        .expect("a mesh");
    app.world_mut()
        .resource_mut::<Assets<Mesh>>()
        .remove(&handle);

    // One chunk past the distance before the holes close, and at it they stay so.
    for (x, expected) in [(4, false), (5, true), (4, true), (3, false)] {
        *app.world_mut().get_mut::<SimPos>(player).expect("a player") = at(x);
        app.update();
        update_until_idle(&mut app);
        assert_eq!(closed(&app), expected, "{x} chunks away");
    }
    // A player who sees through none has them closed right here, and open again when they say so.
    for open in [false, true] {
        app.world_mut().resource_mut::<MeshingSettings>().open_holes = open;
        app.update();
        update_until_idle(&mut app);
        assert_eq!(closed(&app), !open, "see-through: {open}");
    }
    assert!(
        shown_mesh(&app, beside).is_none(),
        "the chunk beside is left alone"
    );
}

/// A player who turns the smooth light off sees every chunk drawn again in a flat one, and as it was
/// once they turn it on; a chunk with nothing to draw is left alone, and an edit made meanwhile is
/// drawn in the light chosen.
#[test]
fn the_smooth_light_goes_and_comes_back_in_the_running_game() {
    let registry = registry();
    let mut app = headless_app(&registry, bumpy_world(&registry));
    load_all(&mut app);
    update_until_idle(&mut app);
    let drawn: Vec<ChunkPos> = app
        .world()
        .resource::<ChunkEntities>()
        .positions()
        .collect();
    assert!(!drawn.is_empty());
    let meshes = |app: &App| -> Vec<Option<Mesh>> {
        drawn.iter().map(|&pos| shown_mesh(app, pos)).collect()
    };
    let smooth = meshes(&app);
    let empty = |app: &App| app.world().resource::<MeshQueue>().skipped();
    let empty_before = empty(&app);

    let choose = |app: &mut App, smooth: bool| {
        app.world_mut()
            .resource_mut::<MeshingSettings>()
            .smooth_light = smooth;
        app.update();
    };
    choose(&mut app, false);
    // Changed again before the first ones are done: the last word counts.
    choose(&mut app, true);
    update_until_idle(&mut app);
    assert!(meshes(&app) == smooth);
    choose(&mut app, false);
    update_until_idle(&mut app);
    let flat = meshes(&app);
    assert!(flat.iter().all(Option::is_some));
    assert!(flat != smooth, "no corner is dark any more");
    assert_eq!(empty(&app), empty_before, "an empty chunk is not looked at");

    // The way of an edit, within the frame.
    app.world_mut()
        .run_system_once_with(remesh_edit, BlockPos::new(0, 0, 0))
        .unwrap();
    assert!(meshes(&app) == flat);

    choose(&mut app, true);
    update_until_idle(&mut app);
    assert!(meshes(&app) == smooth);
}
