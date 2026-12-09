//! The grass around the camera: one mesh entity per loaded chunk within
//! [`GrassSettings::radius`], built on the `AsyncComputeTaskPool` ([`build_cards`] and the
//! Bevy mesh), nearest first, at most [`GrassSettings::max_builds_in_flight`] at once.
//!
//! A chunk's grass depends on the chunk and the chunk above it, so the field keeps the two
//! shared snapshots (`Arc`) each mesh was built from and compares them by pointer with the
//! world's every frame: while a snapshot is held, an edit copies the chunk
//! (`VoxelWorld::set_block` goes through `Arc::make_mut`) and a reload inserts a new one, so a
//! different pointer means different blocks. No hook into the terrain pipeline is needed;
//! the cost is a pointer comparison per chunk in range. An edited chunk shows its new grass
//! one or two frames after its new terrain (an async build); step G1 rebuilds it in the
//! terrain's synchronous edit pass instead.
//!
//! Grass is dropped when its chunk leaves `radius + hysteresis`, unloads, or changes while
//! outside `radius`.

use std::collections::HashMap;
use std::sync::Arc;

use bevy::{
    light::NotShadowCaster,
    prelude::*,
    tasks::{AsyncComputeTaskPool, Task, futures::check_ready},
};
use game_sim::VoxelWorld;
use game_voxel::{CHUNK_SIZE, ChunkPos, ChunkStorage};

use super::GrassSettings;
use super::cards::{Above, CardParams, build_cards};
use super::material::{GrassLooks, GrassMaterial, GrassMaterialHandle};
use crate::player::camera::OrbitCamera;

/// Largest radius used, in blocks. A sanity bound, not a tunable: the chunks in range grow
/// with its cube, and the server streams less than that around the player anyway.
pub const MAX_RADIUS: f32 = 256.0;

/// Marks a chunk's grass mesh entity.
#[derive(Component, Debug, Default)]
pub struct GrassChunk;

/// A finished build: the mesh and its vertex count (read before the render world takes the
/// vertex data), `None` when the chunk has no site.
type BuiltMesh = Option<(Mesh, usize)>;

/// The grass meshes shown and being built.
#[derive(Resource, Default)]
pub struct GrassField {
    built: HashMap<ChunkPos, Built>,
    building: HashMap<ChunkPos, Building>,
}

/// The blocks a grass mesh is built from.
#[derive(Clone)]
struct Source {
    chunk: Arc<ChunkStorage>,
    /// The chunk above, whose bottom layer covers the top layer; `None` if not loaded.
    above: Option<Arc<ChunkStorage>>,
}

impl Source {
    /// Whether the world still holds these very snapshots (see the module docs).
    fn matches(&self, chunk: &Arc<ChunkStorage>, above: Option<&Arc<ChunkStorage>>) -> bool {
        Arc::ptr_eq(&self.chunk, chunk)
            && match (&self.above, above) {
                (Some(held), Some(current)) => Arc::ptr_eq(held, current),
                (None, None) => true,
                _ => false,
            }
    }
}

/// A chunk's grass as built, with its entity if it has cards.
struct Built {
    source: Source,
    shown: Option<Shown>,
}

struct Shown {
    entity: Entity,
    mesh: Handle<Mesh>,
    vertices: usize,
}

struct Building {
    source: Source,
    /// Dropping it cancels the build.
    task: Task<BuiltMesh>,
}

impl GrassField {
    /// Vertices of every grass mesh in the scene (drawn or not).
    pub fn vertices(&self) -> usize {
        self.shown().map(|shown| shown.vertices).sum()
    }

    /// Chunks with a grass mesh entity.
    pub fn chunks(&self) -> usize {
        self.shown().count()
    }

    fn shown(&self) -> impl Iterator<Item = &Shown> {
        self.built.values().filter_map(|built| built.shown.as_ref())
    }

    /// No build running.
    #[cfg(test)]
    fn is_idle(&self) -> bool {
        self.building.is_empty()
    }

    /// Removes every grass entity and cancels every build.
    fn clear(&mut self, commands: &mut Commands<'_, '_>) {
        for (_, built) in self.built.drain() {
            if let Some(shown) = built.shown {
                commands.entity(shown.entity).despawn();
            }
        }
        self.building.clear();
    }

    /// Removes chunk `pos`'s grass and cancels its build.
    fn remove(&mut self, pos: ChunkPos, commands: &mut Commands<'_, '_>) {
        if let Some(shown) = self.built.remove(&pos).and_then(|built| built.shown) {
            // The mesh asset goes with its last handle, dropped here.
            commands.entity(shown.entity).despawn();
        }
        self.building.remove(&pos);
    }

    /// Shows the builds that finished, without waiting for the others.
    fn collect_finished(&mut self, scene: &mut Scene<'_, '_, '_>) {
        let mut finished = Vec::new();
        self.building
            .retain(|&pos, building| match check_ready(&mut building.task) {
                Some(mesh) => {
                    finished.push((pos, building.source.clone(), mesh));
                    false
                }
                None => true,
            });
        for (pos, source, mesh) in finished {
            self.show(pos, source, mesh, scene);
        }
    }

    /// Records `mesh` as chunk `pos`'s grass built from `source`: replaces the previous mesh
    /// in place, spawns the entity, or despawns it when there are no more cards.
    fn show(
        &mut self,
        pos: ChunkPos,
        source: Source,
        mesh: BuiltMesh,
        scene: &mut Scene<'_, '_, '_>,
    ) {
        let previous = self.built.remove(&pos).and_then(|built| built.shown);
        let shown = match (previous, mesh) {
            (Some(shown), Some((mesh, vertices))) => {
                // An `Index` id from `Assets::add` is always accepted.
                let _ = scene.meshes.insert(shown.mesh.id(), mesh);
                Some(Shown { vertices, ..shown })
            }
            (None, Some((mesh, vertices))) => {
                let handle = scene.meshes.add(mesh);
                let origin =
                    Vec3::new(pos.x as f32, pos.y as f32, pos.z as f32) * CHUNK_SIZE as f32;
                let entity = scene
                    .commands
                    .spawn((
                        GrassChunk,
                        Mesh3d(handle.clone()),
                        MeshMaterial3d(scene.material.clone()),
                        Transform::from_translation(origin),
                        NotShadowCaster,
                    ))
                    .id();
                Some(Shown {
                    entity,
                    mesh: handle,
                    vertices,
                })
            }
            (Some(shown), None) => {
                scene.commands.entity(shown.entity).despawn();
                None
            }
            (None, None) => None,
        };
        self.built.insert(pos, Built { source, shown });
    }
}

/// What putting grass meshes in the scene needs.
struct Scene<'a, 'w, 's> {
    commands: &'a mut Commands<'w, 's>,
    meshes: &'a mut Assets<Mesh>,
    material: &'a Handle<GrassMaterial>,
}

pub fn plugin(app: &mut App) {
    app.init_resource::<GrassField>()
        .add_systems(Update, update_field);
}

/// Shows finished builds, drops the grass that left the radius, starts builds for the chunks
/// in range whose grass is missing or stale.
fn update_field(
    mut commands: Commands<'_, '_>,
    world: Res<'_, VoxelWorld>,
    settings: Res<'_, GrassSettings>,
    looks: Option<Res<'_, GrassLooks>>,
    material: Option<Res<'_, GrassMaterialHandle>>,
    cameras: Query<'_, '_, &Transform, With<OrbitCamera>>,
    mut meshes: ResMut<'_, Assets<Mesh>>,
    mut field: ResMut<'_, GrassField>,
) {
    // Toggled off, or new card values: start over.
    if settings.is_changed() || !settings.enabled {
        field.clear(&mut commands);
    }
    let (true, Some(looks), Some(material)) = (settings.enabled, looks, material) else {
        return;
    };
    let mut scene = Scene {
        commands: &mut commands,
        meshes: &mut meshes,
        material: &material.0,
    };
    field.collect_finished(&mut scene);
    // The orbit camera, or the F4 free camera (the same entity).
    let Ok(camera) = cameras.single() else {
        return;
    };
    let center = camera.translation;
    let radius = sane_radius(settings.radius);
    let keep = sane_radius(radius + settings.hysteresis.max(0.0));

    // Out of range, unloaded, or changed while outside the build radius.
    let stale: Vec<ChunkPos> = field
        .built
        .iter()
        .filter(|&(&pos, built)| {
            let distance = distance_to_chunk(center, pos);
            match world.shared_chunk(pos) {
                None => true,
                Some(chunk) => {
                    distance > keep
                        || (distance > radius
                            && !built.source.matches(chunk, world.shared_chunk(above(pos))))
                }
            }
        })
        .map(|(&pos, _)| pos)
        .chain(
            field
                .building
                .keys()
                .filter(|&&pos| distance_to_chunk(center, pos) > radius)
                .copied(),
        )
        .collect();
    for pos in stale {
        field.remove(pos, scene.commands);
    }

    let params = CardParams::new(&settings);
    let max_in_flight = settings.max_builds_in_flight.max(1);
    for pos in chunks_in_range(center, radius) {
        let Some(chunk) = world.shared_chunk(pos) else {
            continue;
        };
        let up = above(pos);
        let chunk_above = world.shared_chunk(up);
        let current = |source: &Source| source.matches(chunk, chunk_above);
        if field.built.get(&pos).is_some_and(|b| current(&b.source))
            || field.building.get(&pos).is_some_and(|b| current(&b.source))
        {
            continue;
        }
        let source = Source {
            chunk: Arc::clone(chunk),
            above: chunk_above.cloned(),
        };
        if !looks.0.may_grow(chunk) {
            // All air or buried: no task.
            field.building.remove(&pos);
            field.show(pos, source, None, &mut scene);
            continue;
        }
        if field.building.len() >= max_in_flight {
            continue;
        }
        let task_source = source.clone();
        let task_looks = Arc::clone(&looks.0);
        let task = AsyncComputeTaskPool::get().spawn(async move {
            let above = match &task_source.above {
                Some(chunk) => Above::Loaded(chunk),
                None if up.is_in_world() => Above::Unknown,
                None => Above::OutsideWorld,
            };
            let cards = build_cards(pos, &task_source.chunk, above, &task_looks, &params);
            let vertices = cards.vertex_count();
            cards.into_mesh().map(|mesh| (mesh, vertices))
        });
        field.building.insert(pos, Building { source, task });
    }
}

fn above(pos: ChunkPos) -> ChunkPos {
    ChunkPos::new(pos.x, pos.y + 1, pos.z)
}

/// `radius` within `0..=MAX_RADIUS`, 0 for a NaN.
pub(super) fn sane_radius(radius: f32) -> f32 {
    if radius > 0.0 {
        radius.min(MAX_RADIUS)
    } else {
        0.0
    }
}

/// Distance from `point` to the box of chunk `pos`, 0 inside it.
pub fn distance_to_chunk(point: Vec3, pos: ChunkPos) -> f32 {
    let min = Vec3::new(pos.x as f32, pos.y as f32, pos.z as f32) * CHUNK_SIZE as f32;
    point.distance(point.clamp(min, min + CHUNK_SIZE as f32))
}

/// The chunks whose box comes within `radius` blocks of `point` (`radius` already sane),
/// nearest first, ties by position.
pub fn chunks_in_range(point: Vec3, radius: f32) -> Vec<ChunkPos> {
    // Chunks whose box `[32 c, 32 c + 32]` meets `[low, high]` on each axis. `as` saturates
    // (then `saturating_sub`): a far point gives far chunks, never a panic.
    let first = |v: f32| ((v / CHUNK_SIZE as f32).ceil() as i32).saturating_sub(1);
    let last = |v: f32| (v / CHUNK_SIZE as f32).floor() as i32;
    let (low, high) = (point - radius, point + radius);
    let mut chunks = Vec::new();
    for y in first(low.y)..=last(high.y) {
        for z in first(low.z)..=last(high.z) {
            for x in first(low.x)..=last(high.x) {
                let pos = ChunkPos::new(x, y, z);
                let distance = distance_to_chunk(point, pos);
                if distance <= radius {
                    chunks.push((distance, pos));
                }
            }
        }
    }
    chunks.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    chunks.into_iter().map(|(_, pos)| pos).collect()
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use game_voxel::{BlockId, BlockPos, LocalPos};

    use super::*;
    use crate::terrain::grass::cards::{CoverLooks, Sprite};

    const GRASS: BlockId = BlockId(1);
    const STONE: BlockId = BlockId(2);

    #[test]
    fn chunks_in_range_are_those_within_the_radius_nearest_first() {
        let point = Vec3::new(16.0, 16.0, 16.0);
        assert_eq!(chunks_in_range(point, 0.0), [ChunkPos::new(0, 0, 0)]);
        // 16 blocks from each face: the 6 face neighbours at 16, the edges at 22.6.
        let near = chunks_in_range(point, 16.0);
        assert_eq!(near.len(), 7);
        assert_eq!(near[0], ChunkPos::new(0, 0, 0));
        assert!(near.contains(&ChunkPos::new(-1, 0, 0)));
        assert!(!near.contains(&ChunkPos::new(1, 1, 0)));
        assert_eq!(chunks_in_range(point, 23.0).len(), 19);
        // Negative coordinates: the chunk of -0.5 is -1.
        assert_eq!(
            chunks_in_range(Vec3::new(-0.5, 3.0, 40.0), 0.0),
            [ChunkPos::new(-1, 0, 1)]
        );
        assert_eq!(distance_to_chunk(point, ChunkPos::new(2, 0, 0)), 48.0);
        assert_eq!(sane_radius(f32::NAN), 0.0);
        assert_eq!(sane_radius(1e9), MAX_RADIUS);
    }

    fn looks() -> GrassLooks {
        let sprite = Sprite {
            layer: 1,
            uv_min: [0.0, 0.5],
            uv_max: [1.0, 1.0],
        };
        GrassLooks(Arc::new(CoverLooks::new(
            vec![None, Some([0.2, 0.6, 0.1]), None],
            sprite,
        )))
    }

    /// A grass meadow at y = 10 in chunk (0, 0, 0), air above, the camera over it.
    fn app() -> App {
        let mut world = VoxelWorld::default();
        let mut chunk = ChunkStorage::default();
        for x in 0..32 {
            for z in 0..32 {
                chunk.set(LocalPos::new(x, 10, z).unwrap(), GRASS);
            }
        }
        world.insert_chunk(ChunkPos::new(0, 0, 0), chunk);
        world.insert_chunk(ChunkPos::new(0, 1, 0), ChunkStorage::default());
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .init_resource::<Assets<Mesh>>()
            .insert_resource(world)
            .init_resource::<GrassSettings>()
            .insert_resource(looks())
            .insert_resource(GrassMaterialHandle(Handle::default()))
            .add_plugins(plugin);
        app.world_mut().spawn((
            OrbitCamera::default(),
            Transform::from_xyz(16.0, 20.0, 16.0),
        ));
        app
    }

    fn update_until_idle(app: &mut App) {
        let start = Instant::now();
        app.update();
        while !app.world().resource::<GrassField>().is_idle() {
            assert!(
                start.elapsed() < Duration::from_secs(30),
                "builds never end"
            );
            app.update();
        }
        // The spawns and despawns of the last frame's commands are applied.
        app.update();
    }

    fn entities(app: &mut App) -> usize {
        app.world_mut()
            .query_filtered::<(), With<GrassChunk>>()
            .iter(app.world())
            .count()
    }

    fn field(app: &App) -> &GrassField {
        app.world().resource::<GrassField>()
    }

    /// Built in range, rebuilt after an edit, dropped out of range, cleared when disabled.
    #[test]
    fn the_field_follows_the_camera_edits_and_the_toggle() {
        let cards = usize::from(GrassSettings::default().cards_per_block);
        let mut app = app();
        update_until_idle(&mut app);
        // The air chunk above has no grass and no entity.
        assert_eq!(field(&app).chunks(), 1);
        assert_eq!(field(&app).vertices(), 1024 * cards * 4);
        assert_eq!(entities(&mut app), 1);

        // A block on one grass block: its cards go, after a rebuild.
        app.world_mut()
            .resource_mut::<VoxelWorld>()
            .set_block(BlockPos::new(5, 11, 7), STONE);
        update_until_idle(&mut app);
        assert_eq!(field(&app).vertices(), 1023 * cards * 4);
        assert_eq!(entities(&mut app), 1);

        // Far away: dropped.
        app.world_mut()
            .query_filtered::<&mut Transform, With<OrbitCamera>>()
            .single_mut(app.world_mut())
            .unwrap()
            .translation = Vec3::new(5000.0, 20.0, 16.0);
        update_until_idle(&mut app);
        assert_eq!(field(&app).chunks(), 0);
        assert_eq!(entities(&mut app), 0);

        // Back, then toggled off.
        app.world_mut()
            .query_filtered::<&mut Transform, With<OrbitCamera>>()
            .single_mut(app.world_mut())
            .unwrap()
            .translation = Vec3::new(16.0, 20.0, 16.0);
        update_until_idle(&mut app);
        assert_eq!(entities(&mut app), 1);
        app.world_mut().resource_mut::<GrassSettings>().enabled = false;
        update_until_idle(&mut app);
        assert_eq!(field(&app).chunks(), 0);
        assert_eq!(entities(&mut app), 0);
    }

    /// The top layer waits for the chunk above: unknown, it grows nothing; once loaded, the
    /// chunk is rebuilt with it.
    #[test]
    fn grass_on_the_top_layer_waits_for_the_chunk_above() {
        let mut app = app();
        let mut top = ChunkStorage::default();
        top.set(LocalPos::new(3, 31, 3).unwrap(), GRASS);
        let mut world = app.world_mut().resource_mut::<VoxelWorld>();
        world.insert_chunk(ChunkPos::new(0, 0, 0), top);
        world.remove_chunk(ChunkPos::new(0, 1, 0));
        update_until_idle(&mut app);
        assert_eq!(field(&app).chunks(), 0);

        app.world_mut()
            .resource_mut::<VoxelWorld>()
            .insert_chunk(ChunkPos::new(0, 1, 0), ChunkStorage::default());
        update_until_idle(&mut app);
        assert_eq!(field(&app).chunks(), 1);
    }
}
