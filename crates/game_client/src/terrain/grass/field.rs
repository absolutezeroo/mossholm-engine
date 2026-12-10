//! The grass around the camera: one mesh entity per loaded chunk within the radius of
//! [`GrassReach`] (a share of the view distance, `super::reach`), built on the
//! `AsyncComputeTaskPool` ([`build_cards`] and the Bevy mesh), nearest first, at most
//! [`GrassSettings::max_builds_in_flight`] at once.
//!
//! A chunk's grass depends on the chunk and the chunk above it; blades also on the 8 chunks
//! beside it at the same level and the chunk above each (the openings of the sites on its
//! border, `super::blades`). The field keeps the shared snapshots (`Arc`) each mesh was built
//! from and compares them by pointer with the world's every frame: while a snapshot is held,
//! an edit copies the chunk (`VoxelWorld::set_block` goes through `Arc::make_mut`) and a
//! reload inserts a new one, so a different pointer means different blocks. No hook into
//! the terrain pipeline is needed; the cost is up to 18 lookups and pointer comparisons per
//! chunk in range (blades; 2 for cards).
//!
//! **Edits show in their frame.** The field runs in `PostUpdate`, after every system that
//! edits the world and remeshes the terrain at once (`ChunkMeshes::remesh_now`, in `Update`
//! and `RunFixedMainLoop`), and before transform propagation and bounds. A shown chunk whose
//! own snapshot was replaced (an edit, or the server sending it again) is rebuilt right
//! there, in parallel on the `ComputeTaskPool` (the frame waits, as for the terrain's
//! edits), at most [`GrassSettings::max_sync_builds`] per frame, the rest asynchronously. A
//! chunk whose chunk above was replaced is rebuilt the same way only if the air of that
//! chunk's bottom layer changed ([`same_openings_below`]), and one whose chunk beside (or the
//! chunk above it) was replaced only if the blocks along the shared border changed
//! ([`same_border`]): an edit anywhere else changes nothing here, and the field just takes
//! the new snapshot. A chunk above or beside loading or unloading (streaming) goes through
//! the async builds.
//!
//! Grass is dropped when its chunk leaves `radius + hysteresis`, unloads, or changes while
//! outside `radius`. The shader shrinks every card and blade to nothing at `radius` (from
//! [`GrassReach::fade_start`]), so grass never pops at the edge. The reach is not part of
//! [`MeshParams`]: when it follows a new view distance, nothing is rebuilt as a whole
//! (chunks come and go at the edge, blade sections change density step by step).
//!
//! **Blade density** (step G5): each mesh holds, per 8×8-column section, the blades per block
//! the shader can show there ([`BladeParams::lod`]); a section whose step changes rebuilds its
//! chunk asynchronously (a step is chosen a few blocks early and kept a few blocks late, so
//! no blade appears late and no section flips back and forth). While the grass holds more
//! than [`GrassSettings::max_total_vertices`], no section gets denser and new chunks get the
//! thinnest step.

use std::collections::HashMap;
use std::sync::Arc;

use bevy::{
    camera::{
        primitives::Aabb,
        visibility::{NoAutoAabb, VisibilitySystems},
    },
    light::NotShadowCaster,
    prelude::*,
    tasks::{AsyncComputeTaskPool, ComputeTaskPool, Task, futures::check_ready},
    transform::TransformSystems,
};
use game_sim::VoxelWorld;
use game_voxel::{CHUNK_SIZE, ChunkPos, ChunkStorage};

use super::blades::{
    BladeParams, BorderLayers, Lod, SECTIONS, SIDE_OFFSETS, Sides, build_blades, same_border,
};
use super::cards::{Above, CardParams, CoverLooks, build_cards, same_openings_below};
use super::material::{GrassLooks, GrassMaterial, GrassMaterialHandle};
use super::reach::GrassReach;
use super::{GrassSettings, GrassStyle};
use crate::player::camera::OrbitCamera;

/// Largest radius used, in blocks. A sanity bound, not a tunable: the chunks in range grow
/// with its cube, and the server streams less than that around the player anyway.
pub const MAX_RADIUS: f32 = 256.0;

/// The density of a card mesh: cards have no density steps.
const NO_LOD: Lod = [0; SECTIONS];

/// Marks a chunk's grass mesh entity.
#[derive(Component, Debug, Default)]
pub struct GrassChunk;

/// What the meshes are built with, from [`GrassSettings`]: a change rebuilds them all. Not
/// the reach ([`GrassReach`]), which only picks the chunks and the blade density.
#[derive(Clone, Copy, Debug, PartialEq)]
#[expect(
    clippy::large_enum_variant,
    reason = "one value, rebuilt only when the settings change and compared each frame: boxing would lose `Copy` for nothing"
)]
pub enum MeshParams {
    Cards(CardParams),
    Blades(BladeParams),
}

impl MeshParams {
    pub fn new(settings: &GrassSettings) -> Self {
        match settings.style {
            GrassStyle::Cards => Self::Cards(CardParams::new(settings)),
            GrassStyle::Blades => Self::Blades(BladeParams::new(settings)),
        }
    }

    /// The density chunk `pos` should be built with, seen from `camera` with `reach`,
    /// `current` being what its mesh holds (if built); held back while `over_budget`.
    fn lod(
        &self,
        reach: GrassReach,
        camera: Vec3,
        pos: ChunkPos,
        current: Option<&Lod>,
        over_budget: bool,
    ) -> Lod {
        match self {
            Self::Cards(_) => NO_LOD,
            Self::Blades(params) => {
                let lod = params.lod(reach, camera, pos, current);
                if over_budget {
                    params.capped(lod, current)
                } else {
                    lod
                }
            }
        }
    }
}

/// A finished build: the mesh, its vertex count (read before the render world takes the
/// vertex data), its bounds with room for the bent grass and whether the chunk's vertex
/// budget cut it.
struct BuiltGrass {
    mesh: Mesh,
    vertices: usize,
    aabb: Aabb,
    clamped: bool,
}

/// The grass meshes shown and being built.
#[derive(Resource, Default)]
pub struct GrassField {
    built: HashMap<ChunkPos, Built>,
    building: HashMap<ChunkPos, Building>,
    /// The style and shape the meshes were built with: a change rebuilds them all.
    params: Option<MeshParams>,
    /// Builds started since the start, in the frame or async.
    builds: u64,
}

/// The blocks a grass mesh is built from.
#[derive(Clone)]
struct Source {
    chunk: Arc<ChunkStorage>,
    /// The chunk above, whose bottom layer covers the top layer; `None` if not loaded.
    above: Option<Arc<ChunkStorage>>,
    /// Blades only (cards read nothing beside): the chunks beside, by `SIDE_OFFSETS` index,
    /// `None` if not loaded.
    sides: [Option<Arc<ChunkStorage>>; 8],
    /// The chunk above each loaded chunk beside, for its top layer.
    sides_above: [Option<Arc<ChunkStorage>>; 8],
}

/// The world's current snapshots of what the grass of a chunk reads (see [`Source`]),
/// borrowed: comparing them costs no reference count.
struct Current<'w> {
    chunk: &'w Arc<ChunkStorage>,
    above: Option<&'w Arc<ChunkStorage>>,
    sides: [Option<&'w Arc<ChunkStorage>>; 8],
    sides_above: [Option<&'w Arc<ChunkStorage>>; 8],
}

impl<'w> Current<'w> {
    /// `None` when chunk `pos` is not loaded. The chunks beside are looked up for blades
    /// only, and the chunk above one of them only if it is loaded.
    fn of(world: &'w VoxelWorld, pos: ChunkPos, params: &MeshParams) -> Option<Self> {
        let chunk = world.shared_chunk(pos)?;
        let mut sides = [None; 8];
        let mut sides_above = [None; 8];
        if matches!(params, MeshParams::Blades(_)) {
            for ((side, side_above), &offset) in
                sides.iter_mut().zip(&mut sides_above).zip(&SIDE_OFFSETS)
            {
                let beside = beside(pos, offset);
                *side = world.shared_chunk(beside);
                if side.is_some() {
                    *side_above = world.shared_chunk(above(beside));
                }
            }
        }
        Some(Self {
            chunk,
            above: world.shared_chunk(above(pos)),
            sides,
            sides_above,
        })
    }

    /// These snapshots, held.
    fn to_source(&self) -> Source {
        Source {
            chunk: Arc::clone(self.chunk),
            above: self.above.cloned(),
            sides: self.sides.map(Option::<&Arc<ChunkStorage>>::cloned),
            sides_above: self.sides_above.map(Option::<&Arc<ChunkStorage>>::cloned),
        }
    }
}

/// How the world's blocks differ from those a grass mesh was built from, from the least to
/// the most work (a mesh reading several chunks takes the most).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Change {
    /// The same snapshots.
    None,
    /// A chunk above or beside was replaced, with the same blocks where the grass reads
    /// them: the same grass, only the snapshots to take.
    SameOpenings,
    /// A chunk above or beside loaded or unloaded.
    Streamed,
    /// The chunk was replaced (an edit or a reload), or blocks the grass reads above or
    /// beside it changed.
    Edited,
}

impl Change {
    /// The change of one chunk read beside or above the mesh's own: `same` says whether two
    /// different snapshots hold the same blocks where the grass reads them.
    fn of(
        held: Option<&Arc<ChunkStorage>>,
        current: Option<&Arc<ChunkStorage>>,
        same: impl FnOnce(&ChunkStorage, &ChunkStorage) -> bool,
    ) -> Self {
        match (held, current) {
            (None, None) => Self::None,
            (Some(held), Some(current)) if Arc::ptr_eq(held, current) => Self::None,
            (Some(held), Some(current)) if same(held, current) => Self::SameOpenings,
            (Some(_), Some(_)) => Self::Edited,
            _ => Self::Streamed,
        }
    }
}

impl Source {
    /// How `now`, the world's snapshots, differ from these.
    fn change(&self, now: &Current<'_>) -> Change {
        if !Arc::ptr_eq(&self.chunk, now.chunk) {
            return Change::Edited;
        }
        let mut change = Change::of(self.above.as_ref(), now.above, same_openings_below);
        for (i, &offset) in SIDE_OFFSETS.iter().enumerate() {
            change = change.max(Change::of(self.sides[i].as_ref(), now.sides[i], |a, b| {
                same_border(a, b, offset, BorderLayers::All)
            }));
            change = change.max(Change::of(
                self.sides_above[i].as_ref(),
                now.sides_above[i],
                |a, b| same_border(a, b, offset, BorderLayers::Bottom),
            ));
        }
        change
    }

    /// Whether the world still holds these very snapshots (see the module docs).
    fn matches(&self, now: &Current<'_>) -> bool {
        self.change(now) == Change::None
    }

    /// The grass of chunk `pos` built from these blocks with the density `lod` (blades
    /// only), `None` without any. A pure function: run in a task, async or within the frame.
    fn build(
        &self,
        pos: ChunkPos,
        looks: &CoverLooks,
        params: &MeshParams,
        lod: &Lod,
    ) -> Option<BuiltGrass> {
        let over = above_of(self.above.as_deref(), above(pos));
        match params {
            MeshParams::Cards(params) => {
                let cards = build_cards(pos, &self.chunk, over, looks, params);
                let vertices = cards.vertex_count();
                let aabb = cards.aabb(params.bend_margin())?;
                let mesh = cards.into_mesh()?;
                Some(BuiltGrass {
                    mesh,
                    vertices,
                    aabb,
                    clamped: false,
                })
            }
            MeshParams::Blades(params) => {
                let sides = Sides {
                    chunks: std::array::from_fn(|i| {
                        let chunk = self.sides.get(i)?.as_deref()?;
                        let side_above = self.sides_above.get(i)?.as_deref();
                        let beside = beside(pos, *SIDE_OFFSETS.get(i)?);
                        Some((chunk, above_of(side_above, above(beside))))
                    }),
                };
                let blades = build_blades(pos, &self.chunk, over, &sides, looks, params, lod);
                let vertices = blades.vertex_count();
                let clamped = blades.clamped;
                let aabb = blades.aabb(params.bend_margin())?;
                let mesh = blades.into_mesh()?;
                Some(BuiltGrass {
                    mesh,
                    vertices,
                    aabb,
                    clamped,
                })
            }
        }
    }
}

/// A chunk's grass as built, with its entity if it has any.
struct Built {
    source: Source,
    /// The density it was built with.
    lod: Lod,
    shown: Option<Shown>,
}

struct Shown {
    entity: Entity,
    mesh: Handle<Mesh>,
    vertices: usize,
    clamped: bool,
}

struct Building {
    source: Source,
    lod: Lod,
    /// Dropping it cancels the build.
    task: Task<Option<BuiltGrass>>,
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

    /// Chunks whose blades their vertex budget cut
    /// ([`GrassSettings::max_chunk_vertices`]).
    pub fn clamped(&self) -> usize {
        self.shown().filter(|shown| shown.clamped).count()
    }

    /// Grass meshes built since the start (a running total), within the frame of an edit
    /// or async.
    pub fn builds(&self) -> u64 {
        self.builds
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
                Some(grass) => {
                    finished.push((pos, building.source.clone(), building.lod, grass));
                    false
                }
                None => true,
            });
        for (pos, source, lod, grass) in finished {
            self.show(pos, source, lod, grass, scene);
        }
    }

    /// Rebuilds now, in parallel, the shown chunks in range whose blocks were edited (at
    /// most `budget`), and takes the new snapshot of the chunk above where it changed
    /// nothing; see the module docs. The others are left to the async builds. `lod_of`
    /// gives the density of a chunk from the density it holds.
    fn rebuild_edited(
        &mut self,
        in_range: &[ChunkPos],
        world: &VoxelWorld,
        looks: &CoverLooks,
        params: &MeshParams,
        lod_of: impl Fn(ChunkPos, &Lod) -> Lod,
        budget: usize,
        scene: &mut Scene<'_, '_, '_>,
    ) {
        let mut jobs = Vec::new();
        for &pos in in_range {
            let (Some(built), Some(now)) =
                (self.built.get_mut(&pos), Current::of(world, pos, params))
            else {
                continue;
            };
            match built.source.change(&now) {
                // Same chunk, same blocks where the grass reads the others.
                Change::SameOpenings => built.source = now.to_source(),
                Change::Edited if jobs.len() < budget => {
                    let lod = lod_of(pos, &built.lod);
                    jobs.push((pos, now.to_source(), lod));
                }
                Change::None | Change::Edited | Change::Streamed => {}
            }
        }
        if jobs.is_empty() {
            return;
        }
        self.builds += jobs.len() as u64;
        let built = ComputeTaskPool::get().scope(|scope| {
            for (pos, source, lod) in &jobs {
                scope.spawn(async move {
                    let grass = source.build(*pos, looks, params, lod);
                    (*pos, source.clone(), *lod, grass)
                });
            }
        });
        for (pos, source, lod, grass) in built {
            // A build of older blocks still running is cancelled.
            self.building.remove(&pos);
            self.show(pos, source, lod, grass, scene);
        }
    }

    /// Records `grass` as chunk `pos`'s grass built from `source` with density `lod`:
    /// replaces the previous mesh in place, spawns the entity, or despawns it when there is
    /// no more grass.
    fn show(
        &mut self,
        pos: ChunkPos,
        source: Source,
        lod: Lod,
        grass: Option<BuiltGrass>,
        scene: &mut Scene<'_, '_, '_>,
    ) {
        let previous = self.built.remove(&pos).and_then(|built| built.shown);
        let shown = match (previous, grass) {
            (Some(shown), Some(grass)) => {
                // An `Index` id from `Assets::add` is always accepted.
                let _ = scene.meshes.insert(shown.mesh.id(), grass.mesh);
                // `NoAutoAabb`: Bevy would not update it.
                scene.commands.entity(shown.entity).insert(grass.aabb);
                Some(Shown {
                    vertices: grass.vertices,
                    clamped: grass.clamped,
                    ..shown
                })
            }
            (None, Some(grass)) => {
                let handle = scene.meshes.add(grass.mesh);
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
                        // The bounds of the bent cards, not of the still mesh.
                        grass.aabb,
                        NoAutoAabb,
                    ))
                    .id();
                Some(Shown {
                    entity,
                    mesh: handle,
                    vertices: grass.vertices,
                    clamped: grass.clamped,
                })
            }
            (Some(shown), None) => {
                scene.commands.entity(shown.entity).despawn();
                None
            }
            (None, None) => None,
        };
        self.built.insert(pos, Built { source, lod, shown });
    }
}

/// What putting grass meshes in the scene needs.
struct Scene<'a, 'w, 's> {
    commands: &'a mut Commands<'w, 's>,
    meshes: &'a mut Assets<Mesh>,
    material: &'a Handle<GrassMaterial>,
}

pub fn plugin(app: &mut App) {
    app.init_resource::<GrassField>().add_systems(
        PostUpdate,
        // After the frame's edits (`Update`); before the new entities' transforms and the
        // bounds are computed, so they are drawn in this frame at their place.
        update_field
            .before(TransformSystems::Propagate)
            .before(VisibilitySystems::CalculateBounds),
    );
}

/// Shows finished builds, drops the grass that left the radius, rebuilds edited chunks now,
/// starts async builds for the chunks in range whose grass is missing or stale.
fn update_field(
    mut commands: Commands<'_, '_>,
    world: Res<'_, VoxelWorld>,
    settings: Res<'_, GrassSettings>,
    reach: Res<'_, GrassReach>,
    looks: Option<Res<'_, GrassLooks>>,
    material: Option<Res<'_, GrassMaterialHandle>>,
    cameras: Query<'_, '_, &Transform, With<OrbitCamera>>,
    mut meshes: ResMut<'_, Assets<Mesh>>,
    mut field: ResMut<'_, GrassField>,
) {
    let reach = *reach;
    // Toggled off, or a new style or shape: start over. Colours, fade, lean, wind and
    // interaction are uniforms (`super::material`): no rebuild.
    let params = MeshParams::new(&settings);
    if !settings.enabled || field.params != Some(params) {
        field.clear(&mut commands);
        field.params = Some(params);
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
    let radius = sane_radius(reach.radius);
    let keep = sane_radius(radius + settings.hysteresis.max(0.0));

    // Out of range, unloaded, or changed while outside the build radius.
    let stale: Vec<ChunkPos> = field
        .built
        .iter()
        .filter(|&(&pos, built)| {
            let distance = distance_to_chunk(center, pos);
            match Current::of(&world, pos, &params) {
                None => true,
                Some(now) => distance > keep || (distance > radius && !built.source.matches(&now)),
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

    let in_range = chunks_in_range(center, radius);
    // Measured once per frame: the meshes of this frame's builds count from the next one.
    let over_budget = field.vertices() > settings.max_total_vertices;
    field.rebuild_edited(
        &in_range,
        &world,
        &looks.0,
        &params,
        |pos, current| params.lod(reach, center, pos, Some(current), over_budget),
        settings.max_sync_builds,
        &mut scene,
    );

    let max_in_flight = settings.max_builds_in_flight.max(1);
    for pos in in_range {
        let Some(now) = Current::of(&world, pos, &params) else {
            continue;
        };
        let built = field.built.get(&pos);
        let lod = params.lod(
            reach,
            center,
            pos,
            built.map(|built| &built.lod),
            over_budget,
        );
        let current = |source: &Source, built_lod: &Lod| source.matches(&now) && *built_lod == lod;
        if built.is_some_and(|b| current(&b.source, &b.lod))
            || field
                .building
                .get(&pos)
                .is_some_and(|b| current(&b.source, &b.lod))
        {
            continue;
        }
        let source = now.to_source();
        if !looks.0.may_grow(now.chunk) {
            // All air or buried: no task.
            field.building.remove(&pos);
            field.show(pos, source, lod, None, &mut scene);
            continue;
        }
        if field.building.len() >= max_in_flight {
            continue;
        }
        field.builds += 1;
        let task_source = source.clone();
        let task_looks = Arc::clone(&looks.0);
        let task = AsyncComputeTaskPool::get()
            .spawn(async move { task_source.build(pos, &task_looks, &params, &lod) });
        field.building.insert(pos, Building { source, lod, task });
    }
}

fn above(pos: ChunkPos) -> ChunkPos {
    ChunkPos::new(pos.x, pos.y + 1, pos.z)
}

/// The chunk beside `pos` at chunk offset `(dx, dz)`, at the same level.
fn beside(pos: ChunkPos, (dx, dz): (i32, i32)) -> ChunkPos {
    ChunkPos::new(pos.x + dx, pos.y, pos.z + dz)
}

/// What lies above a chunk's top layer: `chunk`, the chunk at `pos` above it, if loaded.
fn above_of(chunk: Option<&ChunkStorage>, pos: ChunkPos) -> Above<'_> {
    match chunk {
        Some(chunk) => Above::Loaded(chunk),
        None if pos.is_in_world() => Above::Unknown,
        None => Above::OutsideWorld,
    }
}

/// `radius` within `0..=MAX_RADIUS`, 0 for a NaN. Also where the cards finish fading out
/// (`super::material::GrassShape`).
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

    /// Grass blocks covering the whole layer `y` of a chunk, air elsewhere.
    fn meadow(y: u16) -> ChunkStorage {
        let mut chunk = ChunkStorage::default();
        for x in 0..32 {
            for z in 0..32 {
                chunk.set(LocalPos::new(x, y, z).unwrap(), GRASS);
            }
        }
        chunk
    }

    /// A grass meadow at y = 10 in chunk (0, 0, 0), air above, the camera over it.
    fn app() -> App {
        app_with(meadow(10), Vec3::new(16.0, 20.0, 16.0))
    }

    /// `chunk` at (0, 0, 0), an air chunk above it, the camera at `camera`, cards (their
    /// counts are the simplest to check: the lifecycle is the same for blades).
    fn app_with(chunk: ChunkStorage, camera: Vec3) -> App {
        let cards = GrassSettings {
            style: GrassStyle::Cards,
            ..GrassSettings::default()
        };
        app_with_settings(chunk, camera, cards)
    }

    fn app_with_settings(chunk: ChunkStorage, camera: Vec3, settings: GrassSettings) -> App {
        let mut world = VoxelWorld::default();
        world.insert_chunk(ChunkPos::new(0, 0, 0), chunk);
        world.insert_chunk(ChunkPos::new(0, 1, 0), ChunkStorage::default());
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .init_resource::<Assets<Mesh>>()
            .insert_resource(world)
            .insert_resource(settings)
            .init_resource::<GrassReach>()
            .insert_resource(looks())
            .insert_resource(GrassMaterialHandle(Handle::default()))
            .add_plugins(plugin);
        app.world_mut()
            .spawn((OrbitCamera::default(), Transform::from_translation(camera)));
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

    fn set_block(app: &mut App, pos: BlockPos, block: BlockId) {
        app.world_mut()
            .resource_mut::<VoxelWorld>()
            .set_block(pos, block);
    }

    fn cards() -> usize {
        usize::from(GrassSettings::default().cards_per_block)
    }

    /// An edit's grass changes in the frame of the edit (one update), like its terrain
    /// (`ChunkMeshes::remesh_now`), with no async build left behind.
    #[test]
    fn an_edit_rebuilds_its_grass_in_the_same_frame() {
        let mut app = app();
        update_until_idle(&mut app);
        assert_eq!(field(&app).vertices(), 1024 * cards() * 4);
        let builds = field(&app).builds();

        set_block(&mut app, BlockPos::new(5, 11, 7), STONE);
        app.update();
        assert_eq!(field(&app).vertices(), 1023 * cards() * 4);
        assert!(field(&app).is_idle());
        assert_eq!(field(&app).builds(), builds + 1);
        assert_eq!(entities(&mut app), 1);

        // Removed again: the cards come back, in the frame.
        set_block(&mut app, BlockPos::new(5, 11, 7), BlockId::AIR);
        app.update();
        assert_eq!(field(&app).vertices(), 1024 * cards() * 4);
        assert!(field(&app).is_idle());
    }

    /// Grass on a chunk's top layer depends on the chunk above's bottom layer: an edit there
    /// rebuilds the chunk below in the same frame; an edit higher up does not rebuild it.
    #[test]
    fn an_edit_of_the_chunk_above_rebuilds_below_only_if_it_opens_or_closes_it() {
        let mut app = app_with(meadow(31), Vec3::new(16.0, 40.0, 16.0));
        update_until_idle(&mut app);
        assert_eq!(field(&app).vertices(), 1024 * cards() * 4);
        let builds = field(&app).builds();

        // On the bottom layer of the chunk above (y = 32): the grass under it goes. Both
        // chunks are rebuilt in the frame (the chunk above has no cards).
        set_block(&mut app, BlockPos::new(5, 32, 7), STONE);
        app.update();
        assert_eq!(field(&app).vertices(), 1023 * cards() * 4);
        assert!(field(&app).is_idle());
        assert_eq!(field(&app).builds(), builds + 2);

        // Higher in the chunk above: only that chunk is rebuilt, the one below keeps its
        // mesh and takes the new snapshot (no async build either).
        set_block(&mut app, BlockPos::new(9, 40, 9), STONE);
        app.update();
        assert_eq!(field(&app).builds(), builds + 3);
        assert_eq!(field(&app).vertices(), 1023 * cards() * 4);
        update_until_idle(&mut app);
        assert_eq!(field(&app).builds(), builds + 3);
    }

    /// Past `max_sync_builds` in a frame, edited chunks are rebuilt by async builds.
    #[test]
    fn edits_past_the_frame_budget_go_async() {
        let mut app = app();
        app.world_mut()
            .resource_mut::<GrassSettings>()
            .max_sync_builds = 0;
        update_until_idle(&mut app);
        set_block(&mut app, BlockPos::new(5, 11, 7), STONE);
        app.update();
        assert!(!field(&app).is_idle(), "an async build");
        assert_eq!(field(&app).vertices(), 1024 * cards() * 4);
        update_until_idle(&mut app);
        assert_eq!(field(&app).vertices(), 1023 * cards() * 4);
    }

    /// Fade, lean, wind, interaction and colours are uniforms: changing them rebuilds
    /// nothing; changing the card shape rebuilds everything.
    #[test]
    fn only_the_card_shape_rebuilds_the_meshes() {
        let mut app = app();
        update_until_idle(&mut app);
        let builds = field(&app).builds();
        {
            app.world_mut().resource_mut::<GrassReach>().fade_start = 10.0;
            let mut settings = app.world_mut().resource_mut::<GrassSettings>();
            settings.gust_strength = 0.1;
            settings.wind_direction = Vec2::new(0.0, 1.0);
            settings.tip_value = 0.5;
            settings.interact_radius = 2.0;
            settings.interact_strength = 0.3;
            settings.max_interactors = 2;
        }
        update_until_idle(&mut app);
        assert_eq!(field(&app).builds(), builds);
        assert_eq!(field(&app).chunks(), 1);

        app.world_mut()
            .resource_mut::<GrassSettings>()
            .cards_per_block = 2;
        update_until_idle(&mut app);
        assert_eq!(field(&app).builds(), builds + 1);
        assert_eq!(field(&app).vertices(), 1024 * 2 * 4);
        assert_eq!(entities(&mut app), 1);
    }

    /// Blades on the meadow at y = 10, the camera at `camera`.
    fn blade_app(camera: Vec3, settings: GrassSettings) -> App {
        app_with_settings(meadow(10), camera, settings)
    }

    /// Blades read the chunks beside them (their border sites' openings): a chunk loading
    /// beside rebuilds the grass asynchronously, an edit along the shared border rebuilds it
    /// in the frame, an edit away from the border only takes the new snapshot.
    #[test]
    fn blades_follow_the_chunks_beside() {
        let mut app = blade_app(Vec3::new(16.0, 20.0, 16.0), GrassSettings::default());
        update_until_idle(&mut app);
        let builds = field(&app).builds();

        // A meadow loads at +x (with air above): its own grass, and (0, 0, 0) again.
        {
            let mut world = app.world_mut().resource_mut::<VoxelWorld>();
            world.insert_chunk(ChunkPos::new(1, 0, 0), meadow(10));
            world.insert_chunk(ChunkPos::new(1, 1, 0), ChunkStorage::default());
        }
        update_until_idle(&mut app);
        assert_eq!(field(&app).builds(), builds + 2);
        assert_eq!(field(&app).chunks(), 2);

        // Away from the border (x = 40 is column 8 of the chunk beside): only it rebuilds.
        set_block(&mut app, BlockPos::new(40, 11, 5), STONE);
        app.update();
        assert!(field(&app).is_idle());
        assert_eq!(field(&app).builds(), builds + 3);
        update_until_idle(&mut app);
        assert_eq!(field(&app).builds(), builds + 3);

        // On the border (x = 32, its column 0): the site there goes, which closes the +x side
        // of (31, 10, 4..=6): both chunks rebuild in the frame.
        set_block(&mut app, BlockPos::new(32, 11, 5), STONE);
        app.update();
        assert!(field(&app).is_idle());
        assert_eq!(field(&app).builds(), builds + 5);
    }

    /// Vertices of the meadow's blades at full density (1024 blocks × 20 blades × 7).
    const FULL_BLADES: usize = 143_360;

    /// Blades: built with the density of each section, edited in the frame, rebuilt with
    /// fewer blades when the camera goes away and with all of them when it comes back.
    #[test]
    fn blade_meshes_follow_the_camera_and_the_edits() {
        let near = Vec3::new(16.0, 20.0, 16.0);
        let mut app = blade_app(near, GrassSettings::default());
        update_until_idle(&mut app);
        assert_eq!(field(&app).vertices(), FULL_BLADES);
        assert_eq!(entities(&mut app), 1);

        set_block(&mut app, BlockPos::new(5, 11, 7), STONE);
        app.update();
        assert_eq!(field(&app).vertices(), FULL_BLADES - 20 * 7);
        assert!(field(&app).is_idle());

        // 40 blocks away: thinner sections, the farthest ones empty.
        let builds = field(&app).builds();
        app.world_mut()
            .query_filtered::<&mut Transform, With<OrbitCamera>>()
            .single_mut(app.world_mut())
            .unwrap()
            .translation = Vec3::new(16.0, 20.0, -40.0);
        update_until_idle(&mut app);
        assert_eq!(field(&app).builds(), builds + 1);
        let far = field(&app).vertices();
        assert!(far > 0 && far < FULL_BLADES / 4, "{far}");

        // Back: every blade again (the edited block's still missing).
        app.world_mut()
            .query_filtered::<&mut Transform, With<OrbitCamera>>()
            .single_mut(app.world_mut())
            .unwrap()
            .translation = near;
        update_until_idle(&mut app);
        assert_eq!(field(&app).vertices(), FULL_BLADES - 20 * 7);
        // A small move: no rebuild.
        let builds = field(&app).builds();
        app.world_mut()
            .query_filtered::<&mut Transform, With<OrbitCamera>>()
            .single_mut(app.world_mut())
            .unwrap()
            .translation = near + Vec3::new(0.5, 0.0, 0.5);
        update_until_idle(&mut app);
        assert_eq!(field(&app).builds(), builds);
    }

    /// Over the total vertex budget, no section gets denser: coming back does not rebuild
    /// the thinned chunk.
    #[test]
    fn the_total_budget_holds_the_density_back() {
        let far = Vec3::new(16.0, 20.0, -40.0);
        let settings = GrassSettings {
            max_total_vertices: 1,
            ..GrassSettings::default()
        };
        let mut app = blade_app(far, settings);
        update_until_idle(&mut app);
        let thin = field(&app).vertices();
        assert!(thin > 0 && thin < FULL_BLADES / 4, "{thin}");
        let builds = field(&app).builds();
        app.world_mut()
            .query_filtered::<&mut Transform, With<OrbitCamera>>()
            .single_mut(app.world_mut())
            .unwrap()
            .translation = Vec3::new(16.0, 20.0, 16.0);
        update_until_idle(&mut app);
        assert_eq!(field(&app).builds(), builds);
        assert_eq!(field(&app).vertices(), thin);
    }

    /// A new reach (the view distance changed) never clears the field: the chunk keeps its
    /// grass while the radius shrinks past it, sections rebuild with the new density, and
    /// the grass goes only once the chunk is past the radius and its hysteresis.
    #[test]
    fn a_new_reach_moves_the_edge_without_clearing() {
        let camera = Vec3::new(16.0, 20.0, -20.0);
        let mut app = blade_app(camera, GrassSettings::default());
        update_until_idle(&mut app);
        let before = field(&app).vertices();
        assert!(before > 0);
        // Nearer edge: the chunk, 20 blocks away, is within the new radius; its far
        // sections now hold nothing.
        app.world_mut().insert_resource(GrassReach {
            radius: 30.0,
            fade_start: 22.5,
        });
        app.update();
        assert_eq!(field(&app).chunks(), 1, "kept while rebuilding");
        update_until_idle(&mut app);
        assert_eq!(field(&app).chunks(), 1);
        assert!(field(&app).vertices() < before);
        // Farther edge: denser again.
        app.world_mut().insert_resource(GrassReach {
            radius: 72.0,
            fade_start: 54.0,
        });
        update_until_idle(&mut app);
        assert!(field(&app).vertices() > before);
        // Too short for the chunk (past the radius and its hysteresis): dropped.
        app.world_mut().insert_resource(GrassReach {
            radius: 10.0,
            fade_start: 7.5,
        });
        update_until_idle(&mut app);
        assert_eq!(field(&app).chunks(), 0);
    }

    /// The chunk budget's cuts are counted; the style switch rebuilds everything.
    #[test]
    fn chunk_budget_cuts_are_counted_and_the_style_rebuilds() {
        let settings = GrassSettings {
            max_chunk_vertices: 50_000,
            ..GrassSettings::default()
        };
        let mut app = blade_app(Vec3::new(16.0, 20.0, 16.0), settings);
        update_until_idle(&mut app);
        assert_eq!(field(&app).clamped(), 1);
        assert!(field(&app).vertices() <= 50_000);

        let builds = field(&app).builds();
        app.world_mut().resource_mut::<GrassSettings>().style = GrassStyle::Cards;
        update_until_idle(&mut app);
        assert_eq!(field(&app).builds(), builds + 1);
        assert_eq!(field(&app).vertices(), 1024 * cards() * 4);
        assert_eq!(field(&app).clamped(), 0);
        assert_eq!(entities(&mut app), 1);
    }

    /// The entity's bounds hold the bent cards (not Bevy's box of the still mesh).
    #[test]
    fn grass_entities_carry_the_bent_bounds() {
        let mut app = app();
        update_until_idle(&mut app);
        let margin = CardParams::new(&GrassSettings::default()).bend_margin();
        let aabb = *app
            .world_mut()
            .query_filtered::<&Aabb, (With<GrassChunk>, With<NoAutoAabb>)>()
            .single(app.world())
            .unwrap();
        // Roots at most `jitter` from the block centres, cards half a card wide either way:
        // the box reaches past the cards of the first column by the margin, and no further.
        let settings = GrassSettings::default();
        let reach = settings.jitter + settings.card_width / 2.0 + margin;
        assert!(aabb.min().x >= 0.5 - reach - 1e-4, "{aabb:?}");
        assert!(aabb.min().x <= 0.5 - margin, "{aabb:?}");
        assert!(aabb.max().y <= 11.0 + settings.max_height + 1e-4);
        assert!((aabb.min().y - 11.0).abs() < 1e-4);
    }

    /// Built in range, rebuilt after an edit, dropped out of range, cleared when disabled.
    #[test]
    fn the_field_follows_the_camera_edits_and_the_toggle() {
        let cards = cards();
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
