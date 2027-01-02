//! Chunk meshes: one entity per non-empty chunk and render bucket (ADR 0022 stage D: opaque
//! faces, and cutout faces of leaves; ADR 0047: translucent fluids), each bucket's entities
//! sharing one material. Built off
//! the main thread as chunks load ([`super::meshing`]), rebuilt within the frame when an edit
//! touches them.

mod build;
mod cells;
mod count;
mod entities;

use std::collections::HashSet;
use std::sync::Arc;

use bevy::camera::visibility::NoCpuCulling;
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy::tasks::ComputeTaskPool;
use game_profiler::Measure;
use game_sim::VoxelWorld;
use game_voxel::{
    BlockRegistry, ChunkPos,
    appearance::BlockAppearances,
    mesher::{Neighbourhood, ShownCell},
};

use super::culling::{GpuCulling, fixed_bounds};
use super::facing::{Sides, SkipsTurned, order::Runs};
use super::fall::columns::Drops;
use super::material::TerrainMaterial;
use super::meshing::{BuiltMesh, Holes, MeshQueue, MeshingSettings, Reason, SeenAfar, known_empty};
use super::models::ModelMesh;
use super::moving::MovingParts;
use super::moving::passages::{CellWritten, LiveParts};
use super::vertex::looks::LookNumbers;
use crate::coords::chunk_origin;
use crate::session::land::OfLand;

pub use build::{bucket_mesh, build_mesh, packed_mesh, to_bevy_mesh};
#[cfg(test)]
pub use cells::block_or_air;
pub use cells::collision_cell;
pub use count::{ChunkCounter, Counted};
pub use entities::{Bucket, ChunkEntities, Makeup, MeshSize};
/// What the crosshair can select in a cell: the server aims by it too.
pub use game_sim::ray_cell;

/// The meshes made within the frame, for the blocks the player changed.
static MESH_NOW: Measure = Measure::new("mesh.now");

/// The material shared by every chunk, so draws can be batched. Created at startup by
/// [`super::material`] in the windowed app; absent headless, where meshes are not drawn.
#[derive(Resource)]
pub struct ChunkMaterial(pub Handle<TerrainMaterial>);

/// The material shared by every chunk's cutout faces (ADR 0022 stage D: leaves), the
/// terrain's with `AlphaMode::Mask`: one batch for them too. Created with [`ChunkMaterial`].
#[derive(Resource)]
pub struct CutoutMaterial(pub Handle<TerrainMaterial>);

/// The material shared by every chunk's translucent faces, of fluids (ADR 0047) and of blocks
/// (ADR 0022), the terrain's with `AlphaMode::Blend`. Bevy sorts blended entities by distance, a chunk's mesh as one; inside
/// it the faces keep their index order (`ChunkMesh::split_buckets`). Created with
/// [`ChunkMaterial`].
#[derive(Resource)]
pub struct TranslucentMaterial(pub Handle<TerrainMaterial>);

/// Marks a chunk's mesh entity (one per chunk with visible faces, [`ChunkEntities`]).
#[derive(Component, Debug, Default)]
pub struct TerrainChunk;

/// On a [`TerrainChunk`] whose faces are blended ([`Bucket::Translucent`]): the CPU culls it, not
/// the GPU alone (`super::culling`).
#[derive(Component, Debug, Default)]
pub struct Blended;

/// What each block looks like (the packs' texture layer and flags per face, and tint), shared
/// with the meshing tasks. Empty by default: every block then shows the missing texture
/// (headless tests); [`build_app`](crate::build_app) inserts the packs' appearances.
#[derive(Resource, Default, Clone)]
pub struct Appearances(pub Arc<BlockAppearances>);

impl Appearances {
    pub fn new(appearances: BlockAppearances) -> Self {
        Self(Arc::new(appearances))
    }
}

/// The local pack's appearances, by block name: resolved into [`Appearances`]
/// against the registry the pre-game handshake installs, so each block of the server's
/// registry gets its local look (or the tinted missing texture). Absent headless.
#[derive(Resource, Clone, Debug, Default)]
pub struct PackLooks(pub game_content::appearance::PackAppearances);

pub fn plugin(app: &mut App) {
    // `ChunkMeshes` writes the chunks' sight (cave culling) with their meshes.
    app.init_resource::<ChunkEntities>()
        .init_resource::<super::sight::ChunkSight>()
        .init_resource::<Drops>()
        .init_resource::<MovingParts>()
        .init_resource::<SeenAfar>()
        .init_resource::<MeshingSettings>()
        .init_resource::<Appearances>();
    // Chunk entities carry `DespawnOnExit(AppState::Session)`; their table and the looks
    // (resolved against the session's registry) go too (ADR 0028).
    crate::session::land::reset_with_land::<ChunkEntities>(app);
    crate::session::land::reset_with_land::<Drops>(app);
    crate::session::land::reset_with_land::<SeenAfar>(app);
    crate::session::reset_on_leave::<Appearances>(app);
}

/// Everything that puts chunk meshes in the scene: used by the async upload and by edits.
#[derive(SystemParam)]
pub struct ChunkMeshes<'w, 's> {
    commands: Commands<'w, 's>,
    meshes: ResMut<'w, Assets<Mesh>>,
    material: Option<Res<'w, ChunkMaterial>>,
    cutout: Option<Res<'w, CutoutMaterial>>,
    translucent: Option<Res<'w, TranslucentMaterial>>,
    /// Whether the GPU frustum-culls meshes; absent headless (`super::culling`).
    culling: Option<Res<'w, GpuCulling>>,
    /// Whether the faces turned away are to be skipped (`super::facing`).
    turned: Option<Res<'w, SkipsTurned>>,
    /// The numbers of the lighter vertices' looks; absent headless, where every vertex is full.
    looks: Option<Res<'w, LookNumbers>>,
    pub appearances: Res<'w, Appearances>,
    entities: ResMut<'w, ChunkEntities>,
    pub queue: ResMut<'w, MeshQueue>,
    sight: ResMut<'w, super::sight::ChunkSight>,
    /// Blocks on their way down: the cells they landed in are drawn as they were before.
    pub drops: ResMut<'w, Drops>,
    /// The blocks' parts on their way from a state to another (ADR 0059).
    pub moving: ResMut<'w, MovingParts>,
    /// The chunks drawn with the holes of their blocks closed.
    pub afar: ResMut<'w, SeenAfar>,
    settings: Res<'w, MeshingSettings>,
}

/// What the mesh of a chunk shows that its blocks do not say.
#[derive(Default)]
pub struct Picture {
    /// Cells drawn otherwise ([`Drops::around`]).
    pub shown: Vec<ShownCell>,
    /// Moving parts held by a slot of their own.
    pub parts: LiveParts,
    /// Whether the holes of some blocks are closed ([`SeenAfar`]).
    pub holes: Holes,
    /// Each face has one light and no darkened corner (not [`MeshingSettings::smooth_light`]).
    pub flat_light: bool,
    /// Its indices are put in runs, one of which is drawn (`super::facing`).
    pub in_runs: bool,
    /// Its meshes are in lighter vertices where they can be ([`super::vertex::looks`]).
    pub looks: Option<LookNumbers>,
}

impl Picture {
    /// Of chunk `pos`, now.
    pub fn of(
        pos: ChunkPos,
        settings: &MeshingSettings,
        drops: &Drops,
        moving: &MovingParts,
        afar: &SeenAfar,
    ) -> Self {
        Self {
            shown: drops.around(pos),
            parts: moving.live_in(pos),
            holes: afar.holes(pos),
            flat_light: !settings.smooth_light,
            in_runs: false,
            looks: None,
        }
    }
}

impl ChunkMeshes<'_, '_> {
    /// Whether anything is drawn: a headless client has no material.
    pub fn draws(&self) -> bool {
        self.material.is_some()
    }

    /// Whether the meshes built now have their indices in runs: once the card is known to cull, as
    /// it then builds the instances itself, and something chooses the run.
    pub fn in_runs(&self) -> bool {
        self.turned.is_some() && self.culls()
    }

    /// The numbers the meshes built now find their looks' in.
    pub fn look_numbers(&self) -> Option<LookNumbers> {
        self.looks.as_deref().cloned()
    }

    fn culls(&self) -> bool {
        self.culling.as_ref().is_some_and(|c| c.is_supported())
    }

    /// Every chunk drawn, or about to be, is meshed again, its old mesh shown meanwhile. Those with
    /// nothing to draw are left alone, and those that wait for a mesh are made as asked by then.
    pub fn mesh_all_again(&mut self, reason: Reason) {
        let on_their_way = self.queue.on_their_way();
        let all: HashSet<ChunkPos> = self.entities.drawn().chain(on_their_way).collect();
        for pos in all {
            self.queue.mesh_again(pos, reason);
        }
    }

    /// The moving parts of the blocks `written` set off for where their new state holds them.
    pub fn follow(&mut self, written: &[CellWritten], registry: &BlockRegistry) {
        self.moving.follow(written, &self.appearances, registry);
    }

    /// Rebuilds the meshes of the chunks `positions` now and shows them in this frame: an edit
    /// remeshes its chunk and the neighbours it touches (up to 8) together, so they never show
    /// a seam. They are meshed in parallel on the `ComputeTaskPool` (Bevy's pool for work
    /// that must end within the frame; this call waits for it, and the calling thread helps),
    /// each task reading its 27 chunks straight from `world`, borrowed: the scope ends before
    /// the world can change, so nothing is copied. Cancels any async mesh of these chunks,
    /// sampled before the edit. A chunk [`known_empty`] loses its mesh without meshing; any
    /// other chunk is meshed only when it and its 26 neighbours are loaded with their
    /// arrival's light published (the queue's counters, `terrain::light`), else left as it is
    /// (a neighbour's light in flight would read dark; its arrival queues it again).
    pub fn remesh_now(
        &mut self,
        positions: impl IntoIterator<Item = ChunkPos>,
        world: &VoxelWorld,
        registry: &BlockRegistry,
        light: &super::light::TerrainLight,
    ) {
        let mut jobs = Vec::new();
        for pos in positions {
            if known_empty(world, registry, pos) {
                self.queue.meshed_now(pos);
                self.queue.count_skipped();
                let sight = super::sight::sight_of_unmeshed(world, registry, pos);
                self.apply(pos, BuiltMesh::empty(sight));
            } else if self.queue.neighbours_loaded(pos) {
                self.queue.meshed_now(pos);
                jobs.push(pos);
            }
        }
        if jobs.is_empty() {
            return;
        }
        let _scope = MESH_NOW.scope();
        // Borrowed like `world`: the scope ends before `apply` needs `self` again.
        let looks: &BlockAppearances = &self.appearances.0;
        let (drops, moving): (&Drops, &MovingParts) = (&self.drops, &self.moving);
        let afar: &SeenAfar = &self.afar;
        let settings: &MeshingSettings = &self.settings;
        let in_runs = self.in_runs();
        let numbers = &self.look_numbers();
        let built = ComputeTaskPool::get().scope(|scope| {
            for &pos in &jobs {
                scope.spawn(async move {
                    let hood = Neighbourhood::collect(pos, |p| world.chunk(p));
                    let layers = Neighbourhood::collect(pos, |p| {
                        world.second_layer(p).map(|layer| &**layer)
                    });
                    let fluids =
                        Neighbourhood::collect(pos, |p| world.fluid_layer(p).map(|layer| &**layer));
                    let light = light.around(pos);
                    let picture = Picture {
                        in_runs,
                        looks: numbers.clone(),
                        ..Picture::of(pos, settings, drops, moving, afar)
                    };
                    let mesh =
                        build_mesh(&hood, &layers, &fluids, &light, &picture, registry, looks);
                    (pos, mesh)
                });
            }
        });
        for (pos, mesh) in built {
            self.apply(pos, mesh);
        }
    }

    /// Chunk `pos` was unloaded: removes its mesh and drops its queued or running work.
    /// Neighbours keep their meshes (their faces against it stay drawn).
    // ponytail: a kept neighbour mesh can no longer be rebuilt (edits and async results need
    // all 26 neighbours), so an edit there stays invisible; drop neighbour meshes on unload if
    // streaming (S1, S2) makes it visible.
    pub fn unload(&mut self, pos: ChunkPos) {
        self.queue.chunk_unloaded(pos);
        self.apply(pos, BuiltMesh::NONE);
        self.moving.unload(pos);
    }

    /// Shows `mesh`'s buckets as the meshes of chunk `pos`, replacing the previous ones in
    /// place; a bucket's `None` removes its mesh. Only asset inserts and entity spawns or
    /// despawns: the meshes were built off the main thread.
    pub fn apply(&mut self, pos: ChunkPos, mesh: BuiltMesh) {
        self.apply_bucket(pos, Bucket::Opaque, mesh.opaque, mesh.opaque_runs);
        self.apply_bucket(pos, Bucket::Cutout, mesh.cutout, mesh.cutout_runs);
        self.apply_bucket(pos, Bucket::Translucent, mesh.translucent, None);
        self.apply_models(pos, mesh.models);
        self.sight.set(pos, mesh.sight);
        self.moving.shown(pos, mesh.parts);
        if self.afar.show(pos, mesh.holes) {
            self.queue.mesh_again(pos, Reason::Distance);
        }
    }

    fn apply_models(&mut self, pos: ChunkPos, models: Option<ModelMesh>) {
        let (mesh, until) = models.map(|models| (models.mesh, models.until)).unzip();
        self.apply_bucket(pos, Bucket::Models, mesh, None);
        let entity = self.entities.map.get(&(pos, Bucket::Models));
        if let (Some(chunk), Some(until)) = (entity, until) {
            self.commands.entity(chunk.entity).insert(until);
        }
    }

    fn apply_bucket(
        &mut self,
        pos: ChunkPos,
        bucket: Bucket,
        mesh: Option<Mesh>,
        runs: Option<Runs>,
    ) {
        let key = (pos, bucket);
        let Some(mesh) = mesh else {
            if let Some(entity) = self.entities.remove(key) {
                // The mesh asset goes with the last handle, dropped with the map entry.
                self.commands.entity(entity).despawn();
            }
            return;
        };
        // Built off the main thread, not extracted yet: the data is there.
        let size = MeshSize::of(&mesh).unwrap_or_default();
        let makeup = Makeup::of(&mesh);
        let bounds = fixed_bounds(&mesh);
        let sides = runs.map(|runs| Sides { chunk: pos, runs });
        let culls = self.culls();
        let entities = &mut *self.entities;
        if let Some(chunk) = entities.map.get_mut(&key) {
            entities.totals.subtract(chunk.size);
            entities.totals.add(size);
            chunk.size = size;
            let (entity, id) = (chunk.entity, chunk.handle.id());
            entities.made_of(key, makeup);
            // An `Index` id from `Assets::add` is always accepted.
            let _ = self.meshes.insert(id, mesh);
            let mut entity = self.commands.entity(entity);
            if let Some(bounds) = bounds {
                entity.try_insert(bounds);
            }
            // With the mesh, in the same frame: they are of this one alone.
            match sides {
                Some(sides) => entity.try_insert(sides),
                None => entity.try_remove::<Sides>(),
            };
            return;
        }
        let handle = self.meshes.add(mesh);
        let origin = chunk_origin(pos);
        let mut entity = self.commands.spawn((
            TerrainChunk,
            (OfLand, DespawnOnExit(crate::app_state::AppState::Session)),
            Mesh3d(handle.clone()),
            Transform::from_translation(origin),
        ));
        if let Some(bounds) = bounds {
            entity.insert(bounds);
        }
        if let Some(sides) = sides {
            entity.insert(sides);
        }
        // Created at startup, before any mesh is ready; absent headless.
        let material = match bucket {
            Bucket::Opaque => self.material.as_ref().map(|material| &material.0),
            Bucket::Cutout | Bucket::Models => self.cutout.as_ref().map(|material| &material.0),
            Bucket::Translucent => self.translucent.as_ref().map(|material| &material.0),
        };
        if let Some(material) = material {
            entity.insert(MeshMaterial3d(material.clone()));
        }
        // In the spawn frame, so the chunk is never CPU-culled nor extracted again for it;
        // chunks spawned before the render world answered get it from `super::culling`.
        if bucket == Bucket::Translucent {
            entity.insert(Blended);
        } else if culls {
            entity.insert(NoCpuCulling);
        }
        self.entities.insert(key, entity.id(), handle, size);
        self.entities.made_of(key, makeup);
    }
}

#[cfg(test)]
mod tests;
