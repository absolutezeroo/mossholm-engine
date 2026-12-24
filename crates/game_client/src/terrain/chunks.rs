//! Chunk meshes: one entity per non-empty chunk and render bucket (ADR 0022 stage D: opaque
//! faces, and cutout faces of leaves; ADR 0047: translucent fluids), each bucket's entities
//! sharing one material. Built off
//! the main thread as chunks load ([`super::meshing`]), rebuilt within the frame when an edit
//! touches them.

use super::moving::MovingParts;
use super::moving::passages::{CellWritten, LiveParts};
use super::moving::quads::{CORNER_ORDER, PartQuads};
use std::collections::HashMap;
use std::sync::Arc;

use bevy::{
    asset::RenderAssetUsages,
    camera::visibility::NoCpuCulling,
    ecs::system::SystemParam,
    math::Vec3A,
    mesh::{Indices, VertexAttributeValues},
    prelude::*,
    render::render_resource::PrimitiveTopology,
    shape::{Aabb3d, BoundingVolume},
    tasks::ComputeTaskPool,
};
use game_sim::VoxelWorld;
use game_voxel::{
    BlockAppearances, BlockId, BlockPos, BlockRegistry, ChunkBuckets, ChunkMesh, ChunkPos,
    ChunkStorage, FaceConnectivity, LightHood, MovingRender, Neighbourhood, PaddedChunk, RayCell,
    ShownCell, mesh_greedy,
};

use super::culling::GpuCulling;
use super::fall::columns::Drops;
use super::material::TerrainMaterial;
use super::meshing::{BuiltMesh, MeshQueue, known_empty};
use super::vertex::{TERRAIN_VERTEX, TerrainVertex, face_of, moved, sixteenths};
use crate::coords::chunk_origin;

/// Size of one mesh.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MeshSize {
    pub vertices: u64,
    pub triangles: u64,
}

impl MeshSize {
    /// `None` once the render world has taken the mesh's data: chunk meshes are
    /// `RenderAssetUsages::RENDER_WORLD` only, so the main world keeps no vertex after their
    /// extraction (`Mesh::take_gpu_data`, bevy_mesh 0.20.1).
    pub fn of(mesh: &Mesh) -> Option<Self> {
        let vertices = mesh.try_attribute(TERRAIN_VERTEX).ok()?.len();
        let indices = mesh.try_indices_option().ok()?;
        // Chunk meshes are indexed triangle lists; a non-indexed list has one triangle per
        // three vertices.
        let triangles = indices.map_or(vertices, |indices| indices.len()) / 3;
        Some(Self {
            vertices: vertices as u64,
            triangles: triangles as u64,
        })
    }

    pub fn add(&mut self, other: Self) {
        self.vertices += other.vertices;
        self.triangles += other.triangles;
    }

    pub fn subtract(&mut self, other: Self) {
        self.vertices = self.vertices.saturating_sub(other.vertices);
        self.triangles = self.triangles.saturating_sub(other.triangles);
    }
}

/// A render bucket (ADR 0022 stage D): a chunk has a mesh entity per bucket with faces.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Bucket {
    Opaque,
    /// Faces of cutout blocks (leaves), drawn with [`CutoutMaterial`].
    Cutout,
    /// Faces of translucent fluids (ADR 0047) and blocks, drawn with [`TranslucentMaterial`].
    Translucent,
}

/// Mesh entity of each chunk and bucket that has visible faces, with the running totals of their sizes
/// (read when each mesh is put in the scene, while it still holds its data: stage 3 of
/// `research_notes/Rendering performance/view_distance_scaling.md`, no walk of every chunk
/// entity per frame).
#[derive(Resource, Default)]
pub struct ChunkEntities {
    map: HashMap<(ChunkPos, Bucket), ChunkEntity>,
    /// Every chunk entity, in no order (removed by `swap_remove`, each entry's place kept in
    /// its `ChunkEntity::slot`): a per-frame diagnostic walks one slice of it, never all.
    order: Vec<((ChunkPos, Bucket), Entity)>,
    totals: MeshSize,
    /// Chunk mesh entities per chunk column (x, z): the far view's drawn mask
    /// (`terrain::far::mask`) hides far tiles where a column has any.
    columns: HashMap<(i32, i32), u32>,
    /// Changes when a column gains its first entity or loses its last one.
    columns_revision: u64,
}

/// A chunk's mesh entity.
struct ChunkEntity {
    entity: Entity,
    /// The mesh asset, kept alive by this handle.
    handle: Handle<Mesh>,
    size: MeshSize,
    /// Its place in `ChunkEntities::order`.
    slot: usize,
}

impl ChunkEntities {
    /// Number of chunk mesh entities (a chunk with leaves has two: one per bucket).
    pub fn len(&self) -> usize {
        self.map.len()
    }

    /// Vertices and triangles of every chunk mesh in the scene, drawn or not.
    pub fn totals(&self) -> MeshSize {
        self.totals
    }

    /// Chunks that currently have an opaque mesh entity.
    #[cfg(test)]
    pub fn positions(&self) -> impl Iterator<Item = ChunkPos> + '_ {
        self.map
            .keys()
            .filter(|(_, bucket)| *bucket == Bucket::Opaque)
            .map(|&(pos, _)| pos)
    }

    /// The opaque mesh of chunk `pos`, if it has one.
    #[cfg(test)]
    pub fn handle(&self, pos: ChunkPos) -> Option<&Handle<Mesh>> {
        self.bucket_handle(pos, Bucket::Opaque)
    }

    /// The mesh of chunk `pos` in `bucket`, if it has one.
    #[cfg(test)]
    pub fn bucket_handle(&self, pos: ChunkPos, bucket: Bucket) -> Option<&Handle<Mesh>> {
        self.map.get(&(pos, bucket)).map(|chunk| &chunk.handle)
    }

    /// The chunk columns (x, z) holding at least one chunk mesh entity, in no order.
    pub fn columns(&self) -> impl Iterator<Item = (i32, i32)> + '_ {
        self.columns.keys().copied()
    }

    /// Whether chunk column `(x, z)` holds a chunk mesh entity.
    #[cfg(test)]
    pub fn has_column(&self, x: i32, z: i32) -> bool {
        self.columns.contains_key(&(x, z))
    }

    /// A number that changes whenever [`Self::columns`] does (never the other way round).
    pub fn columns_revision(&self) -> u64 {
        self.columns_revision
    }

    /// Every chunk mesh entity with its chunk, in no order.
    pub fn entities(&self) -> impl Iterator<Item = (ChunkPos, Entity)> + '_ {
        self.order.iter().map(|&((pos, _), entity)| (pos, entity))
    }

    /// Every chunk mesh entity with its chunk, its bucket and its size, in no order.
    #[cfg(feature = "debug_remote")]
    pub fn meshes(&self) -> impl Iterator<Item = (ChunkPos, Bucket, Entity, MeshSize)> + '_ {
        self.map
            .iter()
            .map(|(&(pos, bucket), chunk)| (pos, bucket, chunk.entity, chunk.size))
    }

    /// The entities of slice `index` of `count`: every `count`-th one from `index`, without
    /// visiting the others (a slice iterator's `step_by` jumps). Over `count` calls with
    /// `index` from 0 to `count - 1`, each entity of an unchanged set comes once.
    pub fn slice(&self, index: usize, count: usize) -> impl Iterator<Item = Entity> + '_ {
        self.order
            .iter()
            .skip(index)
            .step_by(count.max(1))
            .map(|&(_, entity)| entity)
    }

    /// Records `entity` as the mesh entity of chunk `pos` in `bucket` (`ChunkMeshes::apply`,
    /// tests).
    pub fn insert(
        &mut self,
        (pos, bucket): (ChunkPos, Bucket),
        entity: Entity,
        handle: Handle<Mesh>,
        size: MeshSize,
    ) {
        let slot = self.order.len();
        self.order.push(((pos, bucket), entity));
        self.map.insert(
            (pos, bucket),
            ChunkEntity {
                entity,
                handle,
                size,
                slot,
            },
        );
        self.totals.add(size);
        let count = self.columns.entry((pos.x, pos.z)).or_default();
        *count += 1;
        if *count == 1 {
            self.columns_revision += 1;
        }
    }

    /// Forgets chunk `pos`'s entity in `bucket`, if any, and returns it for despawning.
    pub fn remove(&mut self, key: (ChunkPos, Bucket)) -> Option<Entity> {
        let removed = self.map.remove(&key)?;
        self.totals.subtract(removed.size);
        let column = (key.0.x, key.0.z);
        if let Some(count) = self.columns.get_mut(&column) {
            *count = count.saturating_sub(1);
            if *count == 0 {
                self.columns.remove(&column);
                self.columns_revision += 1;
            }
        }
        self.order.swap_remove(removed.slot);
        // The last entry moved into the freed place: record its new slot.
        if let Some(&(moved, _)) = self.order.get(removed.slot)
            && let Some(chunk) = self.map.get_mut(&moved)
        {
            chunk.slot = removed.slot;
        }
        Some(removed.entity)
    }
}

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

/// The local pack's appearances, by block name (step N8-6): resolved into [`Appearances`]
/// against the registry the pre-game handshake installs, so each block of the server's
/// registry gets its local look (or the tinted missing texture). Absent headless.
#[derive(Resource, Clone, Debug, Default)]
pub struct PackLooks(pub game_content::PackAppearances);

pub fn plugin(app: &mut App) {
    // `ChunkMeshes` writes the chunks' sight (cave culling) with their meshes.
    app.init_resource::<ChunkEntities>()
        .init_resource::<super::sight::ChunkSight>()
        .init_resource::<Drops>()
        .init_resource::<MovingParts>()
        .init_resource::<Appearances>();
    // Chunk entities carry `DespawnOnExit(AppState::Session)`; their table and the looks
    // (resolved against the session's registry) go too (ADR 0028, step M0-2).
    crate::session::reset_on_leave::<ChunkEntities>(app);
    crate::session::reset_on_leave::<Drops>(app);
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
    pub appearances: Res<'w, Appearances>,
    entities: ResMut<'w, ChunkEntities>,
    pub queue: ResMut<'w, MeshQueue>,
    sight: ResMut<'w, super::sight::ChunkSight>,
    /// Blocks on their way down: the cells they landed in are drawn as they were before.
    pub drops: ResMut<'w, Drops>,
    /// The blocks' parts on their way from a state to another (ADR 0059).
    pub moving: ResMut<'w, MovingParts>,
}

/// What the mesh of a chunk shows that its blocks do not say.
#[derive(Default)]
pub struct Picture {
    /// Cells drawn otherwise ([`Drops::around`]).
    pub shown: Vec<ShownCell>,
    /// Moving parts held by a slot of their own.
    pub parts: LiveParts,
}

impl Picture {
    /// Of chunk `pos`, now.
    pub fn of(pos: ChunkPos, drops: &Drops, moving: &MovingParts) -> Self {
        Self {
            shown: drops.around(pos),
            parts: moving.live_in(pos),
        }
    }
}

impl ChunkMeshes<'_, '_> {
    /// Whether anything is drawn: a headless client has no material.
    pub fn draws(&self) -> bool {
        self.material.is_some()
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
        // Borrowed like `world`: the scope ends before `apply` needs `self` again.
        let looks: &BlockAppearances = &self.appearances.0;
        let (drops, moving): (&Drops, &MovingParts) = (&self.drops, &self.moving);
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
                    let picture = Picture::of(pos, drops, moving);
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
        self.apply_bucket(pos, Bucket::Opaque, mesh.opaque);
        self.apply_bucket(pos, Bucket::Cutout, mesh.cutout);
        self.apply_bucket(pos, Bucket::Translucent, mesh.translucent);
        self.sight.set(pos, mesh.sight);
        self.moving.shown(pos, mesh.parts);
    }

    fn apply_bucket(&mut self, pos: ChunkPos, bucket: Bucket, mesh: Option<Mesh>) {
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
        let entities = &mut *self.entities;
        if let Some(chunk) = entities.map.get_mut(&key) {
            entities.totals.subtract(chunk.size);
            entities.totals.add(size);
            chunk.size = size;
            // An `Index` id from `Assets::add` is always accepted.
            let _ = self.meshes.insert(chunk.handle.id(), mesh);
            return;
        }
        let handle = self.meshes.add(mesh);
        let origin = chunk_origin(pos);
        let mut entity = self.commands.spawn((
            TerrainChunk,
            DespawnOnExit(crate::app_state::AppState::Session),
            Mesh3d(handle.clone()),
            Transform::from_translation(origin),
        ));
        // Created at startup, before any mesh is ready; absent headless.
        let material = match bucket {
            Bucket::Opaque => self.material.as_ref().map(|material| &material.0),
            Bucket::Cutout => self.cutout.as_ref().map(|material| &material.0),
            Bucket::Translucent => self.translucent.as_ref().map(|material| &material.0),
        };
        if let Some(material) = material {
            entity.insert(MeshMaterial3d(material.clone()));
        }
        // In the spawn frame, so the chunk is never CPU-culled nor extracted again for it;
        // chunks spawned before the render world answered get it from `super::culling`.
        if self.culling.as_ref().is_some_and(|c| c.is_supported()) {
            entity.insert(NoCpuCulling);
        }
        self.entities.insert(key, entity.id(), handle, size);
    }
}

/// The whole job of meshing the centre chunk of `hood`: sampling (34³ reads, and as many of
/// `layers`, the second layers, and of `fluids`, the fluid layers, when one of the 27 chunks
/// has one: step M6b, ADR 0047), what `picture` shows in place of what they hold, greedy meshing
/// and the Bevy mesh, off the main thread (an async task, or a scoped task for an edit).
pub fn build_mesh(
    hood: &Neighbourhood<&ChunkStorage>,
    layers: &Neighbourhood<&ChunkStorage>,
    fluids: &Neighbourhood<&ChunkStorage>,
    light: &LightHood,
    picture: &Picture,
    registry: &BlockRegistry,
    appearances: &BlockAppearances,
) -> BuiltMesh {
    // The light of the 34³ cells too (ADR 0042), read from the 27 chunks' shared light.
    let padded = PaddedChunk::from_neighbourhood(hood)
        .with_seconds(layers)
        .with_fluids(fluids)
        .with_light_hood(light)
        .showing(hood.center(), &picture.shown);
    let ChunkBuckets {
        opaque,
        cutout,
        translucent,
        moving,
    } = mesh_greedy(&padded, registry, appearances).split_buckets(registry, appearances);
    let mesh_of = |mesh: ChunkMesh, render: MovingRender| {
        let parts = PartQuads::new(&moving, render, &picture.parts, appearances);
        bucket_mesh(mesh, parts, appearances)
    };
    // Which faces see each other through the chunk (cave culling), from its own two layers.
    let center = hood.center();
    let sight = hood.chunk(center).map_or(FaceConnectivity::ALL, |blocks| {
        game_voxel::face_connectivity(blocks, layers.chunk(center), registry)
    });
    BuiltMesh {
        opaque: mesh_of(opaque, MovingRender::Opaque),
        cutout: mesh_of(cutout, MovingRender::Cutout),
        translucent: mesh_of(translucent, MovingRender::Translucent),
        sight: Some(sight),
        parts: picture.parts.turn(),
    }
}

/// Unloaded chunks read as air: only for chunks outside the world (meshing waits for loaded
/// neighbours), never for collision or aiming. The tests' reference for the meshing paths.
#[cfg(test)]
pub fn block_or_air(world: &VoxelWorld, pos: BlockPos) -> BlockId {
    world.block(pos).unwrap_or(BlockId::AIR)
}

/// What stops the camera in `pos` (step B3-3, ADR 0034): its block's collision shape, so the
/// camera sees past a half-cell block's empty half or a block without collision and stops at a
/// wall. `Unknown` in an unloaded chunk (the camera's ray stops there without a hit). A box
/// rising past its cell (a connected block's post) counts only within its own cell. A block forming corners stops it as the
/// corner its neighbours make (step B3-6c, the simulation's `collision_in`).
pub fn collision_cell<'r>(
    world: &VoxelWorld,
    registry: &'r BlockRegistry,
    pos: BlockPos,
) -> RayCell<'r> {
    let Some(cell) = world.cell(pos) else {
        return RayCell::Unknown;
    };
    // A mixed cell (step M6b): its halves fill it (a `half_cell` block's lower half doubled
    // fills the cell, a content rule), so it stops the camera as a whole cell.
    if cell.is_mixed() {
        return RayCell::Full;
    }
    let block = cell.first;
    let collision = game_sim::collision_in(world, registry, block, pos);
    if collision.is_full() {
        RayCell::Full
    } else if collision.is_empty() {
        RayCell::Empty
    } else {
        RayCell::Boxes(boxes_of(collision))
    }
}

/// A shape's boxes for a [`RayCell`]: borrowed from the registry's tables, or owned when the
/// shape was computed on read (a branching block, ADR 0034 amendment of 2026-12-21).
fn boxes_of(
    shape: std::borrow::Cow<'_, game_voxel::Shape>,
) -> std::borrow::Cow<'_, [game_voxel::Box16]> {
    match shape {
        std::borrow::Cow::Borrowed(shape) => std::borrow::Cow::Borrowed(shape.boxes()),
        std::borrow::Cow::Owned(shape) => std::borrow::Cow::Owned(shape.boxes().to_vec()),
    }
}

/// What the crosshair can select in `pos` (step B3-2a, ADR 0034): its block's selection shape
/// (any block but air, solid or not: a block without collision is selectable; a half-cell
/// block only in its own half). The fluid layer is not read: one aims through a fluid at the
/// block behind (ADR 0047, audit D06), and a block in a fluid is aimed at as itself.
/// `Unknown` in an unloaded chunk, so the ray stops there. A block forming corners is aimed at
/// as the corner its neighbours make (step B3-6c, the resolver's `selection_in`).
pub fn ray_cell<'r>(world: &VoxelWorld, registry: &'r BlockRegistry, pos: BlockPos) -> RayCell<'r> {
    let Some(cell) = world.cell(pos) else {
        return RayCell::Unknown;
    };
    let block = cell.first;
    if block == BlockId::AIR {
        return RayCell::Empty;
    }
    // A mixed cell (step M6b) is hit as its whole cell; the hit point names the part
    // (`game_sim::part_at`, read by the outline and a part's break).
    if cell.is_mixed() {
        return RayCell::Full;
    }
    let selection = game_sim::selection_in(world, registry, block, pos);
    if selection.is_full() {
        RayCell::Full
    } else if selection.is_empty() {
        RayCell::Empty
    } else {
        RayCell::Boxes(boxes_of(selection))
    }
}

/// The Bevy mesh of `mesh`, meshed with `looks`, in the packed terrain layout (`super::vertex`: one `Uint32x3`
/// attribute, 12 bytes a vertex; ADR 0022 amendment of 2026-12-21), `None` for a mesh without
/// faces. Every chunk mesh has exactly this layout: it is part of the pipeline key and of the
/// GPU buffer a mesh lives in, so a second one would split the batch every chunk shares.
/// [`indices`] are of two sizes.
pub fn to_bevy_mesh(mesh: ChunkMesh, looks: &BlockAppearances) -> Option<Mesh> {
    bucket_mesh(mesh, PartQuads::default(), looks)
}

/// [`to_bevy_mesh`] with the faces of the moving `parts` drawn with it (ADR 0059).
pub fn bucket_mesh(mesh: ChunkMesh, parts: PartQuads, looks: &BlockAppearances) -> Option<Mesh> {
    if mesh.is_empty() && parts.vertices.is_empty() {
        return None;
    }
    // The quads of the looks away from their place, nearly always none: where each is drawn.
    let drawn_away = mesh.moved.iter().flat_map(|&(quad, away)| {
        let at = quad as usize * 4;
        let corners = mesh.positions.get(at..at + 4).unwrap_or_default();
        corners.iter().map(move |&corner| away.place(corner))
    });
    let still = bounds(mesh.positions.iter().copied().chain(drawn_away));
    let aabb = match (still, parts.bounds) {
        (Some(still), Some(parts)) => Some(still.merge(&parts)),
        (still, parts) => still.or(parts),
    };
    let mut vertices: Vec<[u32; 3]> = mesh
        .positions
        .iter()
        .zip(&mesh.normals)
        .zip(&mesh.ao)
        .zip(&mesh.light)
        .zip(mesh.blocks.iter().zip(&mesh.textures))
        .map(
            |((((&position, &normal), &ao), &light), (&block, texture))| {
                TerrainVertex {
                    sixteenths: sixteenths(position),
                    face: face_of(normal),
                    ao,
                    flags: texture.flags.0,
                    layer: texture.layer,
                    tint: looks.tint_number(block),
                    light,
                }
                .pack()
            },
        )
        .collect();
    for &(quad, away) in &mesh.moved {
        let at = quad as usize * 4;
        for words in vertices.get_mut(at..at + 4).unwrap_or_default() {
            *words = moved(*words, away);
        }
    }
    // The parts come first: a blended one is then seen through its own block, nearly always
    // around it.
    let quads = (vertices.len() / 4..(vertices.len() + parts.vertices.len()) / 4)
        // A mesh has far less than 2³² vertices.
        .flat_map(|quad| CORNER_ORDER.map(|corner| quad as u32 * 4 + corner));
    let indices = if parts.vertices.is_empty() {
        mesh.indices
    } else {
        quads.chain(mesh.indices).collect()
    };
    vertices.extend(parts.vertices);
    let vertex_count = vertices.len();
    let mut bevy_mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::RENDER_WORLD,
    )
    .with_inserted_attribute(TERRAIN_VERTEX, VertexAttributeValues::Uint32x3(vertices))
    .with_inserted_indices(self::indices(indices, vertex_count));
    // Bevy computes a mesh's bounds only from `Float32x3` positions (`MeshAabb::get_aabb`,
    // bevy_camera 0.20.1), so without this the chunk gets no `Aabb` and is never culled.
    // `calculate_bounds` reads it in the frame the mesh is added or replaced (`PostUpdate`,
    // after `AssetEventSystems`, before extraction); extraction then resets it (`take_gpu_data`
    // recomputes it from the positions), which only the sorting of transparent draws reads.
    bevy_mesh.final_aabb = aabb;
    Some(bevy_mesh)
}

/// `indices` into `vertex_count` vertices, in 2 bytes each where they all fit (nearly every
/// chunk), else in 4: the indices were a third of the terrain's video memory. The two sizes are
/// in different GPU buffers, so a pass may draw the terrain in two batches (ADR 0022 amendment
/// of 2026-12-24).
fn indices(indices: Vec<u32>, vertex_count: usize) -> Indices {
    if vertex_count <= usize::from(u16::MAX) {
        Indices::U16(indices.into_iter().map(|index| index as u16).collect())
    } else {
        Indices::U32(indices)
    }
}

/// The box around `positions`, `None` without any.
fn bounds(positions: impl Iterator<Item = [f32; 3]>) -> Option<Aabb3d> {
    let mut points = positions.map(Vec3A::from_array);
    let first = points.next()?;
    let (min, max) = points.fold((first, first), |(min, max), p| (min.min(p), max.max(p)));
    Some(Aabb3d { min, max })
}

#[cfg(test)]
mod tests {
    use bevy::mesh::VertexFormat;
    use game_voxel::{Away, BlockAppearance, CHUNK_SIZE, FaceFlags, FaceTexture};

    use super::*;

    /// A chunk-like mesh: `quads` quads, 4 vertices and 6 indices each.
    fn quads(quads: usize) -> Mesh {
        Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::RENDER_WORLD,
        )
        .with_inserted_attribute(
            TERRAIN_VERTEX,
            VertexAttributeValues::Uint32x3(vec![[0; 3]; 4 * quads]),
        )
        .with_inserted_indices(Indices::U32(vec![0; 6 * quads]))
    }

    /// 2 bytes an index as long as the last vertex can be named (65,535 is left out: it means
    /// "a new strip" to some hardware).
    #[test]
    fn indices_take_two_bytes_where_they_fit() {
        let last = u32::from(u16::MAX) - 1;
        assert_eq!(
            indices(vec![0, last], usize::from(u16::MAX)),
            Indices::U16(vec![0, u16::MAX - 1])
        );
        let more = usize::from(u16::MAX) + 1;
        assert_eq!(
            indices(vec![0, last + 1], more),
            Indices::U32(vec![0, last + 1])
        );
    }

    #[test]
    fn mesh_size_counts_vertices_and_triangles_until_extraction() {
        let mut mesh = quads(3);
        assert_eq!(
            MeshSize::of(&mesh),
            Some(MeshSize {
                vertices: 12,
                triangles: 6
            })
        );
        // What the render world's extraction does to a `RENDER_WORLD` mesh.
        mesh.take_gpu_data().unwrap();
        assert_eq!(MeshSize::of(&mesh), None);
    }

    /// After removals (`swap_remove`), the slices still cover every chunk entity exactly once
    /// and each entry's slot is its place in the list.
    #[test]
    fn chunk_entity_slices_cover_each_entity_once_after_removals() {
        let mut world = World::new();
        let mut entities = ChunkEntities::default();
        let positions: Vec<ChunkPos> = (0..10).map(|x| ChunkPos::new(x, 0, 0)).collect();
        for &pos in &positions {
            let entity = world.spawn_empty().id();
            entities.insert(
                (pos, Bucket::Opaque),
                entity,
                Handle::default(),
                MeshSize::default(),
            );
        }
        for index in [0, 4, 9] {
            assert!(
                entities
                    .remove((positions[index], Bucket::Opaque))
                    .is_some()
            );
        }
        assert!(
            entities.remove((positions[0], Bucket::Opaque)).is_none(),
            "already removed"
        );
        let mut seen: Vec<Entity> = (0..3).flat_map(|index| entities.slice(index, 3)).collect();
        seen.sort();
        let mut all: Vec<Entity> = entities.map.values().map(|chunk| chunk.entity).collect();
        all.sort();
        assert_eq!(seen, all);
        assert_eq!(seen.len(), 7);
        for (slot, &(pos, entity)) in entities.order.iter().enumerate() {
            let chunk = &entities.map[&pos];
            assert_eq!((chunk.slot, chunk.entity), (slot, entity));
        }
    }

    /// The columns follow the entities: a column counts while any chunk of it, in any bucket,
    /// has an entity, and the revision changes only when a column comes or goes.
    #[test]
    fn chunk_columns_follow_their_entities() {
        let mut world = World::new();
        let mut entities = ChunkEntities::default();
        let mut add = |entities: &mut ChunkEntities, pos: ChunkPos, bucket| {
            let entity = world.spawn_empty().id();
            entities.insert(
                (pos, bucket),
                entity,
                Handle::default(),
                MeshSize::default(),
            );
        };
        let (low, high) = (ChunkPos::new(2, -1, -3), ChunkPos::new(2, 4, -3));
        add(&mut entities, low, Bucket::Opaque);
        let first = entities.columns_revision();
        assert!(entities.has_column(2, -3));
        add(&mut entities, high, Bucket::Opaque);
        add(&mut entities, high, Bucket::Cutout);
        assert_eq!(entities.columns_revision(), first, "the same column");
        assert_eq!(entities.columns().collect::<Vec<_>>(), [(2, -3)]);
        entities.remove((low, Bucket::Opaque));
        entities.remove((high, Bucket::Cutout));
        assert!(entities.has_column(2, -3), "one chunk left");
        assert_eq!(entities.columns_revision(), first);
        entities.remove((high, Bucket::Opaque));
        assert!(!entities.has_column(2, -3));
        assert_ne!(entities.columns_revision(), first);
        assert_eq!(entities.columns().count(), 0);
    }

    /// A chunk mesh's vertices as the shaders see them: its one attribute, unpacked.
    fn decode(mesh: &Mesh) -> Vec<TerrainVertex> {
        let Some(VertexAttributeValues::Uint32x3(words)) = mesh.attribute(TERRAIN_VERTEX) else {
            panic!("no packed terrain vertex");
        };
        words
            .iter()
            .map(|&words| TerrainVertex::unpack(words).expect("a known face"))
            .collect()
    }

    /// The position the shader unpacks, in blocks.
    fn position(vertex: &TerrainVertex) -> [f32; 3] {
        vertex.sixteenths.map(|c| f32::from(c) / 16.0)
    }

    /// The UV the shader derives (`vertex.wesl`): the position along the face's texture axes.
    fn derived_uv(vertex: &TerrainVertex) -> [f32; 2] {
        let (u, v) = game_voxel::texture_axes(vertex.face);
        let along = |axis: game_voxel::Face| {
            let p = position(vertex);
            let a = axis.offset().map(|c| c as f32);
            p[0] * a[0] + p[1] * a[1] + p[2] * a[2]
        };
        [along(u), along(v)]
    }

    /// Audit D06, step B3-4: positions in sixteenths of a block (box models: a slab's top at
    /// half height) go through the packed vertex exactly, every one from 0 to 32.
    #[test]
    fn sixteenths_go_through_the_packed_vertex_exactly() {
        let values: Vec<f32> = (0..=32 * 16).map(|k| k as f32 / 16.0).collect();
        let positions: Vec<[f32; 3]> = values
            .iter()
            .map(|&v| [v, 32.0 - v, (v * 8.0).floor() / 16.0])
            .collect();
        let count = positions.len();
        let mesh = ChunkMesh {
            positions: positions.clone(),
            normals: vec![[0.0, 1.0, 0.0]; count],
            uvs: vec![[0.0, 0.0]; count],
            ao: vec![3; count],
            light: vec![[u8::MAX; 4]; count],
            blocks: vec![BlockId::AIR; count],
            textures: vec![BlockAppearance::MISSING.faces[0]; count],
            indices: (0..u32::try_from(count).unwrap() / 3 * 3).collect(),
            moved: Vec::new(),
            moving: Vec::new(),
        };
        let decoded = decode(&to_bevy_mesh(mesh, &BlockAppearances::default()).expect("a mesh"));
        let unpacked: Vec<[f32; 3]> = decoded.iter().map(position).collect();
        assert_eq!(unpacked, positions);
    }

    /// Step B3-4 on the shipped packs: a cobblestone slab meshed by the greedy mesher and
    /// packed shows its top at half a block.
    #[test]
    fn a_shipped_slab_is_drawn_at_half_height() {
        let registry = crate::content::load_shipped_registry().expect("shipped content loads");
        let slab = registry
            .id_of("mossholm_survival:cobblestone_slab[half_cell=bottom]")
            .expect("the shipped slab");
        let padded = game_voxel::PaddedChunk::sample(game_voxel::ChunkPos::new(0, 0, 0), |p| {
            if (p.x, p.y, p.z) == (3, 4, 5) {
                slab
            } else {
                BlockId::AIR
            }
        });
        let looks = BlockAppearances::new(vec![BlockAppearance::MISSING]);
        let mesh = mesh_greedy(&padded, &registry, &looks);
        let decoded = decode(&to_bevy_mesh(mesh, &looks).expect("a mesh"));
        let top: Vec<_> = decoded
            .iter()
            .filter(|vertex| vertex.face == game_voxel::Face::PosY)
            .map(position)
            .collect();
        assert_eq!(top.len(), 4);
        assert!(top.iter().all(|p| p[1] == 4.5), "{top:?}");
    }

    /// A look away from its place (`offset`): its four vertices keep their position, face and
    /// light and say how far they are drawn, and the mesh's bounds hold where they are.
    #[test]
    fn a_look_away_from_its_place_is_drawn_there() {
        let corners = [
            [4.5, 8.0, 0.0],
            [4.5, 8.0, 1.0],
            [5.0, 8.0, 1.0],
            [5.0, 8.0, 0.0],
        ];
        let two = |values: [[f32; 3]; 4]| [values, values].concat();
        let mesh = ChunkMesh {
            positions: two(corners),
            normals: vec![[0.0, 1.0, 0.0]; 8],
            uvs: vec![[0.0, 0.0]; 8],
            ao: vec![3; 8],
            light: vec![[0, 17, 136, 255]; 8],
            blocks: vec![BlockId::AIR; 8],
            textures: vec![BlockAppearance::MISSING.faces[0]; 8],
            indices: vec![0, 1, 2, 0, 2, 3, 4, 5, 6, 4, 6, 7],
            moved: vec![(1, Away::By([-3, 2, -8]))],
            moving: Vec::new(),
        };
        let bevy_mesh = to_bevy_mesh(mesh, &BlockAppearances::default()).expect("a mesh");
        let Some(VertexAttributeValues::Uint32x3(words)) = bevy_mesh.attribute(TERRAIN_VERTEX)
        else {
            panic!("no packed vertices");
        };
        for (vertex, &words) in words.iter().enumerate() {
            let (look, away) = TerrainVertex::unpack_moved(words).expect("a known face");
            assert_eq!(away, (vertex >= 4).then_some(Away::By([-3, 2, -8])));
            assert_eq!(position(&look), corners[vertex % 4]);
            assert_eq!(look.face, game_voxel::Face::PosY);
            assert_eq!((look.ao, look.light), (3, [0, 17, 136, 255]));
        }
        assert_eq!(
            bevy_mesh.final_aabb,
            Some(Aabb3d::from_min_max([4.3125, 8.0, -0.5], [5.0, 8.125, 1.0]))
        );
    }

    /// A look turned out of its cell: the mesh's bounds hold its corners there.
    #[test]
    fn the_bounds_hold_a_turned_look() {
        let mesh = ChunkMesh {
            positions: vec![
                [4.0, 8.0, 2.0],
                [4.0, 8.0, 3.0],
                [5.0, 8.0, 3.0],
                [5.0, 8.0, 2.0],
            ],
            normals: vec![[0.0, 1.0, 0.0]; 4],
            uvs: vec![[0.0, 0.0]; 4],
            ao: vec![3; 4],
            light: vec![[255; 4]; 4],
            blocks: vec![BlockId::AIR; 4],
            textures: vec![BlockAppearance::MISSING.faces[0]; 4],
            indices: vec![0, 1, 2, 0, 2, 3],
            // An eighth of a turn: a corner points along each axis.
            moved: vec![(
                0,
                Away::Turned {
                    column: [4, 2],
                    sixteenths: -2,
                },
            )],
            moving: Vec::new(),
        };
        let mesh = to_bevy_mesh(mesh, &BlockAppearances::default()).expect("a mesh");
        let bounds = mesh.final_aabb.expect("bounds");
        let half = std::f32::consts::FRAC_1_SQRT_2;
        let near = |a: Vec3A, b: [f32; 3]| a.abs_diff_eq(Vec3A::from(b), 1e-5);
        assert!(
            near(bounds.min, [4.5 - half, 8.0, 2.5 - half]),
            "{bounds:?}"
        );
        assert!(
            near(bounds.max, [4.5 + half, 8.0, 2.5 + half]),
            "{bounds:?}"
        );
    }

    #[test]
    fn vertices_carry_their_face_layer_flags_tint_ao_and_light() {
        let flags = FaceFlags::TINTED.union(FaceFlags::RANDOM_ROTATION);
        let mesh = ChunkMesh {
            positions: vec![[0.0, 32.0, 17.0], [32.0, 0.0, 31.0]],
            normals: vec![[0.0, 1.0, 0.0], [-1.0, 0.0, 0.0]],
            uvs: vec![[0.0, 32.0], [31.0, 0.0]],
            ao: vec![3, 0],
            light: vec![[u8::MAX; 4], [0, 17, 34, 255]],
            blocks: vec![BlockId(1), BlockId(9)],
            textures: vec![
                FaceTexture { layer: 3000, flags },
                BlockAppearance::MISSING.faces[0],
            ],
            indices: vec![0, 1, 0],
            moved: Vec::new(),
            moving: Vec::new(),
        };
        // Block 1 white as air, block 9 of the second tint.
        let mut looks = vec![BlockAppearance::MISSING; 10];
        looks[9].tint = [1, 2, 3];
        let looks = BlockAppearances::new(looks);
        let bevy_mesh = to_bevy_mesh(mesh, &looks).expect("a mesh with a triangle");
        assert_eq!(
            decode(&bevy_mesh),
            [
                TerrainVertex {
                    sixteenths: [0, 512, 272],
                    face: game_voxel::Face::PosY,
                    ao: 3,
                    flags: flags.0,
                    layer: 3000,
                    tint: 0,
                    light: [255; 4],
                },
                TerrainVertex {
                    sixteenths: [512, 0, 496],
                    face: game_voxel::Face::NegX,
                    ao: 0,
                    flags: BlockAppearance::MISSING.faces[0].flags.0,
                    layer: 0,
                    tint: 1,
                    light: [0, 17, 34, 255],
                },
            ]
        );
        assert_eq!(
            bevy_mesh.final_aabb,
            Some(Aabb3d::from_min_max([0.0, 0.0, 17.0], [32.0, 32.0, 31.0]))
        );
    }

    /// ADR 0022 amendment of 2026-12-21: on real greedy meshes (a bumpy surface of three
    /// blocks in chunks of negative and positive coordinates, a full chunk with quads 32 wide,
    /// a single block, slabs drawn as boxes), the packed vertex is 12 bytes, its one attribute
    /// unpacks to exactly the mesher's position, face, AO, layer, flags, tint and light, and
    /// the UV the shader derives differs from the mesher's by one whole number per quad, the
    /// same for its four corners: a `Repeat` sampler draws the same texels with the same
    /// derivatives.
    #[test]
    fn the_packed_vertex_carries_what_the_mesher_gave() {
        let registry = crate::content::load_shipped_registry().expect("shipped content loads");
        let id = |name: &str| registry.id_of(name).expect("a shipped block");
        let (stone, dirt, grass, slab) = (
            id("mossholm_survival:stone"),
            id("mossholm_survival:dirt"),
            id("mossholm_survival:grass_block"),
            id("mossholm_survival:cobblestone_slab[half_cell=top]"),
        );
        let meshed = [stone, dirt, grass, slab];
        let looks = BlockAppearances::new(
            (0..registry.len())
                .map(|i| {
                    let rank = meshed.iter().position(|block| usize::from(block.0) == i);
                    BlockAppearance {
                        faces: std::array::from_fn(|face| FaceTexture {
                            layer: rank.map_or(0, |rank| {
                                u16::try_from(rank).unwrap_or(0) * 13 + face as u16 + 1
                            }),
                            flags: if i % 2 == 0 {
                                FaceFlags::TINTED
                            } else {
                                FaceFlags(0)
                            },
                        }),
                        tint: [u8::try_from(i % 5).unwrap(); 3],
                        random_rotation: [i % 3 == 0; 6],
                    }
                })
                .collect(),
        );
        let bumpy = |p: BlockPos| {
            let height = (p.x * 7 + p.z * 13).rem_euclid(9) - 4 + p.x.div_euclid(8);
            match p.y - height {
                ..=-3 => stone,
                -2 => dirt,
                -1 => grass,
                0 if (p.x + p.z).rem_euclid(5) == 0 => slab,
                _ => BlockId::AIR,
            }
        };
        let full = |p: BlockPos| {
            let inside = [p.x, p.y, p.z].iter().all(|c| (0..CHUNK_SIZE).contains(c));
            if inside { stone } else { BlockId::AIR }
        };
        let single = |p: BlockPos| {
            if p == BlockPos::new(5, 6, 7) {
                dirt
            } else {
                BlockId::AIR
            }
        };
        let chunks = [
            PaddedChunk::sample(ChunkPos::new(0, 0, 0), bumpy),
            PaddedChunk::sample(ChunkPos::new(-1, -1, 0), bumpy),
            PaddedChunk::sample(ChunkPos::new(0, -1, -1), bumpy),
            PaddedChunk::sample(ChunkPos::new(0, 0, 0), full),
            PaddedChunk::sample(ChunkPos::new(0, 0, 0), single),
        ];
        let (mut longest_uv, mut box_faces) = (0.0_f32, 0);
        for padded in &chunks {
            let reference = mesh_greedy(padded, &registry, &looks);
            assert!(!reference.is_empty());
            let bevy_mesh = to_bevy_mesh(reference.clone(), &looks).expect("faces");
            assert_eq!(bevy_mesh.get_vertex_size(), 12);
            let layout: Vec<_> = bevy_mesh
                .attributes()
                .map(|(attribute, _)| (attribute.id, attribute.format))
                .collect();
            assert_eq!(layout, [(TERRAIN_VERTEX.id, VertexFormat::Uint32x3)]);
            let drawn: Vec<usize> = bevy_mesh.indices().expect("indexed").iter().collect();
            let meshed: Vec<usize> = reference.indices.iter().map(|&i| i as usize).collect();
            assert_eq!(drawn, meshed);
            assert_eq!(
                bevy_mesh.final_aabb,
                bounds(reference.positions.iter().copied())
            );
            let decoded = decode(&bevy_mesh);
            for (i, vertex) in decoded.iter().enumerate() {
                assert_eq!(position(vertex), reference.positions[i], "vertex {i}");
                let normal = vertex.face.offset().map(|c| c as f32);
                assert_eq!(normal, reference.normals[i], "vertex {i}");
                assert_eq!(vertex.ao, reference.ao[i]);
                assert_eq!(vertex.light, reference.light[i]);
                assert_eq!(
                    looks.tints()[usize::from(vertex.tint)],
                    looks.get(reference.blocks[i]).tint
                );
                let texture = reference.textures[i];
                assert_eq!(
                    (vertex.layer, vertex.flags),
                    (texture.layer, texture.flags.0)
                );
            }
            // Four vertices a quad, in order (both meshers).
            for (quad, vertices) in decoded.chunks(4).enumerate() {
                let offsets: Vec<[f32; 2]> = vertices
                    .iter()
                    .enumerate()
                    .map(|(k, vertex)| {
                        let [u, v] = derived_uv(vertex);
                        let [mu, mv] = reference.uvs[quad * 4 + k];
                        [u - mu, v - mv]
                    })
                    .collect();
                for offset in &offsets {
                    assert_eq!(
                        offset, &offsets[0],
                        "quad {quad}: one offset for its corners"
                    );
                    assert!(
                        offset.iter().all(|c| c.fract() == 0.0),
                        "quad {quad}: a whole offset, not {offset:?}"
                    );
                }
                box_faces += usize::from(
                    vertices
                        .iter()
                        .any(|v| v.sixteenths.iter().any(|c| c % 16 != 0)),
                );
            }
            longest_uv = reference
                .uvs
                .iter()
                .flatten()
                .fold(longest_uv, |longest, &c| longest.max(c));
        }
        assert!(longest_uv >= 32.0, "a quad spans a whole chunk");
        assert!(box_faces > 10, "{box_faces} faces of boxes");
    }

    #[test]
    fn a_mesh_without_faces_is_none() {
        assert!(to_bevy_mesh(ChunkMesh::default(), &BlockAppearances::default()).is_none());
    }
}
