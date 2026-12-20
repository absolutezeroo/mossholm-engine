//! Chunk meshes: one entity per non-empty chunk and render bucket (ADR 0022 stage D: opaque
//! faces, and cutout faces of leaves), each bucket's entities sharing one material. Built off
//! the main thread as chunks load ([`super::meshing`]), rebuilt within the frame when an edit
//! touches them.

use super::light::LightHood;
use game_voxel::LightWorld;
use std::collections::HashMap;
use std::sync::Arc;

use bevy::{
    asset::RenderAssetUsages,
    camera::visibility::NoCpuCulling,
    ecs::system::SystemParam,
    math::Vec3A,
    mesh::{Indices, MeshVertexAttribute, VertexAttributeValues, VertexFormat},
    prelude::*,
    render::render_resource::PrimitiveTopology,
    shape::Aabb3d,
    tasks::ComputeTaskPool,
};
use game_sim::VoxelWorld;
use game_voxel::{
    BlockAppearances, BlockId, BlockPos, BlockRegistry, ChunkMesh, ChunkPos, ChunkStorage,
    FaceConnectivity, Neighbourhood, PaddedChunk, RayCell, mesh_greedy,
};

use super::culling::GpuCulling;
use super::material::TerrainMaterial;
use super::meshing::{BuiltMesh, MeshQueue, known_empty, neighbours_ready};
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
        let vertices = mesh.try_attribute(Mesh::ATTRIBUTE_POSITION).ok()?.len();
        let indices = mesh.try_indices_option().ok()?;
        // Chunk meshes are indexed triangle lists; a non-indexed list has one triangle per
        // three vertices.
        let triangles = indices.map_or(vertices, |indices| indices.len()) / 3;
        Some(Self {
            vertices: vertices as u64,
            triangles: triangles as u64,
        })
    }

    fn add(&mut self, other: Self) {
        self.vertices += other.vertices;
        self.triangles += other.triangles;
    }

    fn subtract(&mut self, other: Self) {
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

    /// Every chunk mesh entity with its chunk, in no order.
    pub fn entities(&self) -> impl Iterator<Item = (ChunkPos, Entity)> + '_ {
        self.order.iter().map(|&((pos, _), entity)| (pos, entity))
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
    }

    /// Forgets chunk `pos`'s entity in `bucket`, if any, and returns it for despawning.
    fn remove(&mut self, key: (ChunkPos, Bucket)) -> Option<Entity> {
        let removed = self.map.remove(&key)?;
        self.totals.subtract(removed.size);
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
        .init_resource::<Appearances>();
    // Chunk entities carry `DespawnOnExit(AppState::Session)`; their table and the looks
    // (resolved against the session's registry) go too (ADR 0028, step M0-2).
    crate::session::reset_on_leave::<ChunkEntities>(app);
    crate::session::reset_on_leave::<Appearances>(app);
}

/// Everything that puts chunk meshes in the scene: used by the async upload and by edits.
#[derive(SystemParam)]
pub struct ChunkMeshes<'w, 's> {
    commands: Commands<'w, 's>,
    meshes: ResMut<'w, Assets<Mesh>>,
    material: Option<Res<'w, ChunkMaterial>>,
    cutout: Option<Res<'w, CutoutMaterial>>,
    /// Whether the GPU frustum-culls meshes; absent headless (`super::culling`).
    culling: Option<Res<'w, GpuCulling>>,
    pub appearances: Res<'w, Appearances>,
    entities: ResMut<'w, ChunkEntities>,
    pub queue: ResMut<'w, MeshQueue>,
    sight: ResMut<'w, super::sight::ChunkSight>,
}

impl ChunkMeshes<'_, '_> {
    /// Rebuilds the meshes of the chunks `positions` now and shows them in this frame: an edit
    /// remeshes its chunk and the neighbours it touches (up to 8) together, so they never show
    /// a seam. They are meshed in parallel on the `ComputeTaskPool` (Bevy's pool for work
    /// that must end within the frame; this call waits for it, and the calling thread helps),
    /// each task reading its 27 chunks straight from `world`, borrowed: the scope ends before
    /// the world can change, so nothing is copied. Cancels any async mesh of these chunks,
    /// sampled before the edit. A chunk [`known_empty`] loses its mesh without meshing; any
    /// other chunk whose neighbours are not all loaded is left as it is (its border faces and
    /// AO would be wrong).
    pub fn remesh_now(
        &mut self,
        positions: impl IntoIterator<Item = ChunkPos>,
        world: &VoxelWorld,
        registry: &BlockRegistry,
        light: &LightWorld,
    ) {
        let mut jobs = Vec::new();
        for pos in positions {
            if known_empty(world, registry, pos) {
                self.queue.meshed_now(pos);
                self.queue.count_skipped();
                let sight = super::sight::sight_of_unmeshed(world, registry, pos);
                self.apply(pos, BuiltMesh::empty(sight));
            } else if neighbours_ready(world, pos) {
                self.queue.meshed_now(pos);
                jobs.push(pos);
            }
        }
        if jobs.is_empty() {
            return;
        }
        // Borrowed like `world`: the scope ends before `apply` needs `self` again.
        let looks: &BlockAppearances = &self.appearances.0;
        let built = ComputeTaskPool::get().scope(|scope| {
            for &pos in &jobs {
                scope.spawn(async move {
                    let hood = Neighbourhood::collect(pos, |p| world.chunk(p));
                    let layers = Neighbourhood::collect(pos, |p| {
                        world.second_layer(p).map(|layer| &**layer)
                    });
                    let light = LightHood::collect(light, pos);
                    (pos, build_mesh(&hood, &layers, &light, registry, looks))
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
    }

    /// Shows `mesh`'s buckets as the meshes of chunk `pos`, replacing the previous ones in
    /// place; a bucket's `None` removes its mesh. Only asset inserts and entity spawns or
    /// despawns: the meshes were built off the main thread.
    pub fn apply(&mut self, pos: ChunkPos, mesh: BuiltMesh) {
        self.apply_bucket(pos, Bucket::Opaque, mesh.opaque);
        self.apply_bucket(pos, Bucket::Cutout, mesh.cutout);
        self.sight.set(pos, mesh.sight);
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
/// `layers`, the second layers, when one of the 27 chunks has one: step M6b), greedy meshing
/// and the Bevy mesh, off the main thread (an async task, or a scoped task for an edit).
pub fn build_mesh(
    hood: &Neighbourhood<&ChunkStorage>,
    layers: &Neighbourhood<&ChunkStorage>,
    light: &LightHood,
    registry: &BlockRegistry,
    appearances: &BlockAppearances,
) -> BuiltMesh {
    // The light of the 34³ cells too (ADR 0042), read from the 27 chunks' shared light.
    let padded = PaddedChunk::from_neighbourhood(hood)
        .with_seconds(layers)
        .with_light(hood.center(), |p| light.light_at(p));
    let (opaque, cutout) = mesh_greedy(&padded, registry, appearances).split_cutout(registry);
    // Which faces see each other through the chunk (cave culling), from its own two layers.
    let center = hood.center();
    let sight = hood.chunk(center).map_or(FaceConnectivity::ALL, |blocks| {
        game_voxel::face_connectivity(blocks, layers.chunk(center), registry)
    });
    BuiltMesh {
        opaque: to_bevy_mesh(opaque, appearances),
        cutout: to_bevy_mesh(cutout, appearances),
        sight: Some(sight),
    }
}

/// Unloaded chunks read as air: only for chunks outside the world (meshing waits for loaded
/// neighbours), never for collision or aiming. The tests' reference for the meshing paths.
#[cfg(test)]
pub fn block_or_air(world: &VoxelWorld, pos: BlockPos) -> BlockId {
    world.block(pos).unwrap_or(BlockId::AIR)
}

/// What stops the camera in `pos` (step B3-3, ADR 0034): its block's collision shape, so the
/// camera sees past a slab's empty half or a plant and stops at a wall. `Unknown` in an
/// unloaded chunk (the camera's ray stops there without a hit). A box rising past its cell
/// (a fence's post) counts only within its own cell. A block forming corners stops it as the
/// corner its neighbours make (step B3-6c, the simulation's `collision_in`).
pub fn collision_cell<'r>(
    world: &VoxelWorld,
    registry: &'r BlockRegistry,
    pos: BlockPos,
) -> RayCell<'r> {
    let Some(cell) = world.cell(pos) else {
        return RayCell::Unknown;
    };
    // A mixed cell (step M6b): its halves fill it (a slab's lower half doubled fills the
    // cell, a content rule), so it stops the camera as a whole cell.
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
        RayCell::Boxes(collision.boxes())
    }
}

/// What the crosshair can select in `pos` (step B3-2a, ADR 0034): its block's selection shape
/// (any block but air, solid or not: a flower is selectable; a slab only in its own half).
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
        RayCell::Boxes(selection.boxes())
    }
}

// The terrain vertex layout, 28 bytes per vertex (56 before step P6 of
// `reports/Rendering performance.md`, ADR 0022 amendment of 2026-12-09; 24 until ADR 0042's
// light). Bevy's attribute ids with smaller formats: Bevy's own prepass and shadow vertex
// shaders read them unchanged, as `vec3`/`vec2`/`vec4<f32>` (a vertex input only has to be a
// float when the format is a float or normalized format; WebGPU drops or fills the components
// that differ, wgpu-core 30 `validation.rs`); the main pass's vertex shader is the terrain's
// own, which also reads [`LIGHT`]. Every chunk mesh has exactly this
// layout and `u32` indices: the vertex layout is part of the pipeline key and of the GPU slab
// a mesh lives in, so a second layout would split the one batch every chunk shares.

/// `Float16x4` (8 bytes): chunk-local corners, integers in `0..=32`, exact in a half float
/// (every integer up to 2048 is). `w` = 1 is never read. Exact on both sides of a chunk border
/// (no crack), unlike Bevy's `COMPRESS_POSITION`, which scales each mesh by its own bounds.
const POSITION: MeshVertexAttribute = MeshVertexAttribute {
    format: VertexFormat::Float16x4,
    ..Mesh::ATTRIBUTE_POSITION
};
/// `Snorm8x4` (4 bytes): axis-aligned unit normals, ±127 decodes to ±1 exactly. `w` = 0.
const NORMAL: MeshVertexAttribute = MeshVertexAttribute {
    format: VertexFormat::Snorm8x4,
    ..Mesh::ATTRIBUTE_NORMAL
};
/// `Float16x2` (4 bytes): the mesher's tiling coordinates in blocks, integers in `0..=32`,
/// exact; never rotated (the shader turns the faces flagged `RANDOM_ROTATION`).
const UV_0: MeshVertexAttribute = MeshVertexAttribute {
    format: VertexFormat::Float16x2,
    ..Mesh::ATTRIBUTE_UV_0
};
/// `Float16x2` (4 bytes): (texture layer, face flags), integers in `0..=255`, exact.
const UV_1: MeshVertexAttribute = MeshVertexAttribute {
    format: VertexFormat::Float16x2,
    ..Mesh::ATTRIBUTE_UV_1
};
/// `Unorm8x4` (4 bytes): rgb = the block's tint as its sRGB bytes, which the shader converts to
/// linear light (exact, where a linear tint in 8 bits would band dark tints), applied only to
/// faces flagged tinted; a = ambient occlusion level `ao / 3` (0 fully occluded .. 1 open),
/// which the shader maps to a light factor.
const COLOR: MeshVertexAttribute = MeshVertexAttribute {
    format: VertexFormat::Unorm8x4,
    ..Mesh::ATTRIBUTE_COLOR
};

/// `Unorm8x4` (4 bytes, ADR 0042): the vertex's smooth light, red, green and blue block light
/// and sky light, each 0..=255 (17 a level, `ChunkMesh::light`). Not one of Bevy's attributes:
/// only the terrain's own vertex shader reads it, at [`LIGHT_LOCATION`] of the main pass
/// (`material::TerrainExtension::specialize`); Bevy's prepass and shadow shaders never do.
/// With it a chunk vertex is 28 bytes.
pub const LIGHT: MeshVertexAttribute = MeshVertexAttribute::new(
    "Mossholm_Light",
    0x4d4f_5353_4c49_4748,
    VertexFormat::Unorm8x4,
);

/// The shader location of [`LIGHT`] in the terrain's vertex shader (`terrain.wesl`), past
/// Bevy's (0 to 7).
pub const LIGHT_LOCATION: u32 = 8;

// Texture layers travel as `u8` (converted exactly to a half float): packs have at most 256.
const _: () = assert!(game_content::MAX_TEXTURE_LAYERS <= 256);

/// The Bevy mesh of `mesh` in the terrain vertex layout (the constants above), `None` for a
/// mesh without faces.
pub fn to_bevy_mesh(mesh: ChunkMesh, appearances: &BlockAppearances) -> Option<Mesh> {
    if mesh.is_empty() {
        return None;
    }
    let aabb = bounds(&mesh.positions);
    let positions = VertexAttributeValues::Float16x4(
        mesh.positions
            .iter()
            .map(|&[x, y, z]| half_floats([x, y, z, 1.0]))
            .collect(),
    );
    let normals = VertexAttributeValues::Snorm8x4(
        mesh.normals
            .iter()
            .map(|&[x, y, z]| [x, y, z, 0.0].map(snorm8))
            .collect(),
    );
    let uvs =
        VertexAttributeValues::Float16x2(mesh.uvs.iter().map(|&uv| half_floats(uv)).collect());
    let textures = VertexAttributeValues::Float16x2(
        mesh.textures
            .iter()
            .map(|texture| {
                // Never past 255 (asserted above); the missing texture if it ever were.
                let layer = u8::try_from(texture.layer).unwrap_or(0);
                [layer, texture.flags.0].map(From::from)
            })
            .collect(),
    );
    let colors = VertexAttributeValues::Unorm8x4(
        mesh.blocks
            .iter()
            .zip(&mesh.ao)
            .map(|(&block, &ao)| {
                let [r, g, b] = appearances.get(block).tint;
                [r, g, b, ao_level(ao)]
            })
            .collect(),
    );
    let mut bevy_mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::RENDER_WORLD,
    )
    .with_inserted_attribute(POSITION, positions)
    .with_inserted_attribute(NORMAL, normals)
    .with_inserted_attribute(UV_0, uvs)
    .with_inserted_attribute(UV_1, textures)
    .with_inserted_attribute(COLOR, colors)
    .with_inserted_attribute(LIGHT, VertexAttributeValues::Unorm8x4(mesh.light))
    .with_inserted_indices(Indices::U32(mesh.indices));
    // Bevy computes a mesh's bounds only from `Float32x3` positions (`MeshAabb::get_aabb`,
    // bevy_camera 0.20.1), so without this the chunk gets no `Aabb` and is never culled.
    // `calculate_bounds` reads it in the frame the mesh is added or replaced (`PostUpdate`,
    // after `AssetEventSystems`, before extraction); extraction then resets it (`take_gpu_data`
    // recomputes it from the positions), which only the sorting of transparent draws reads.
    bevy_mesh.final_aabb = aabb;
    Some(bevy_mesh)
}

/// `values`, non-negative multiples of a sixteenth below 128 (the mesher's corners and tiling
/// UVs: whole blocks, or sixteenths for blocks drawn as boxes, step B3-4), as half floats: the
/// whole part through `u8`, plus the sixteenths divided by 16. Exact: below 128 a half float
/// steps by at most 1/16, so every such value is one, and each operation's result is too
/// (audit D06: the current layout holds box models, no new layout needed). `T` is `half::f16`,
/// which converts from `u8` and is not a dependency of this crate.
fn half_floats<T, const N: usize>(values: [f32; N]) -> [T; N]
where
    T: From<u8> + std::ops::Add<Output = T> + std::ops::Div<Output = T>,
{
    values.map(|value| {
        // Exact for the values allowed: a multiple of 1/16 times 16 is an integer below 2048.
        let sixteenths = (value * 16.0) as u16;
        debug_assert!(
            f32::from(sixteenths) / 16.0 == value && value < 128.0,
            "{value} is not a multiple of 1/16 in 0..128: the terrain vertex layout cannot hold it"
        );
        // Below 128: the whole part fits a `u8`, the fraction is 0..16.
        let (whole, fraction) = ((sixteenths / 16) as u8, (sixteenths % 16) as u8);
        if fraction == 0 {
            T::from(whole)
        } else {
            T::from(whole) + T::from(fraction) / T::from(16)
        }
    })
}

/// A component of a unit normal as a `Snorm8`: -1, 0 and 1 are exact (∓127 / 127).
fn snorm8(component: f32) -> i8 {
    (component * 127.0).round() as i8
}

/// Ambient occlusion `ao` (0 fully occluded .. 3 open) as a `Unorm8`: 85 × `ao`, which decodes
/// to `ao / 3`.
fn ao_level(ao: u8) -> u8 {
    85 * ao.min(3)
}

/// The box around `positions`, `None` without any.
fn bounds(positions: &[[f32; 3]]) -> Option<Aabb3d> {
    let mut points = positions.iter().map(|&p| Vec3A::from_array(p));
    let first = points.next()?;
    let (min, max) = points.fold((first, first), |(min, max), p| (min.min(p), max.max(p)));
    Some(Aabb3d { min, max })
}

#[cfg(test)]
mod tests {
    use game_voxel::{BlockAppearance, CHUNK_SIZE, FaceFlags, FaceTexture};

    use super::*;

    /// A chunk-like mesh: `quads` quads, 4 vertices and 6 indices each.
    fn quads(quads: usize) -> Mesh {
        Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::RENDER_WORLD,
        )
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, vec![[0.0_f32; 3]; 4 * quads])
        .with_inserted_indices(Indices::U32(vec![0; 6 * quads]))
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

    /// A chunk mesh's vertices as the shaders see them, decoded from the terrain layout.
    struct Decoded {
        positions: Vec<[f32; 3]>,
        normals: Vec<[f32; 3]>,
        uvs: Vec<[f32; 2]>,
        textures: Vec<[f32; 2]>,
        colors: Vec<[u8; 4]>,
        light: Vec<[u8; 4]>,
    }

    /// Decodes `mesh` as the GPU does: half floats widened, `Snorm8` as `c / 127` (at least
    /// -1), the `Unorm8` colour kept as bytes. Panics on any other format.
    /// Audit D06, step B3-4: positions and UVs in sixteenths of a block (box models: a slab's
    /// top at half height) go through the 24-byte layout exactly, every one from 0 to 32.
    #[test]
    fn sixteenths_go_through_the_compact_layout_exactly() {
        let values: Vec<f32> = (0..=32 * 16).map(|k| k as f32 / 16.0).collect();
        let positions: Vec<[f32; 3]> = values
            .iter()
            .map(|&v| [v, 32.0 - v, (v * 8.0).floor() / 16.0])
            .collect();
        let count = positions.len();
        let mesh = ChunkMesh {
            positions: positions.clone(),
            normals: vec![[0.0, 1.0, 0.0]; count],
            uvs: values.iter().map(|&v| [v, 1.0 - v.fract()]).collect(),
            ao: vec![3; count],
            light: vec![[u8::MAX; 4]; count],
            blocks: vec![BlockId::AIR; count],
            textures: vec![BlockAppearance::MISSING.faces[0]; count],
            indices: (0..u32::try_from(count).unwrap() / 3 * 3).collect(),
        };
        let uvs = mesh.uvs.clone();
        let looks = BlockAppearances::new(vec![BlockAppearance::MISSING]);
        let decoded = decode(&to_bevy_mesh(mesh, &looks).expect("a mesh"));
        assert_eq!(decoded.positions, positions);
        assert_eq!(decoded.uvs, uvs);
    }

    /// Step B3-4 on the shipped pack: a cobblestone slab meshed by the greedy mesher and
    /// encoded in the vertex layout shows its top at half a block.
    #[test]
    fn a_shipped_slab_is_drawn_at_half_height() {
        let registry = crate::content::load_core_registry().expect("core content loads");
        let slab = registry
            .id_of("mossholm_survival:cobblestone_slab[slab=bottom]")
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
            .positions
            .iter()
            .zip(&decoded.normals)
            .filter(|(_, normal)| **normal == [0.0, 1.0, 0.0])
            .map(|(position, _)| *position)
            .collect();
        assert_eq!(top.len(), 4);
        assert!(top.iter().all(|p| p[1] == 4.5), "{top:?}");
    }

    fn decode(mesh: &Mesh) -> Decoded {
        let attribute = |attribute: MeshVertexAttribute| {
            mesh.attribute(attribute)
                .unwrap_or_else(|| panic!("no {}", attribute.name))
        };
        let VertexAttributeValues::Float16x4(positions) = attribute(Mesh::ATTRIBUTE_POSITION)
        else {
            panic!("POSITION is not Float16x4");
        };
        let VertexAttributeValues::Snorm8x4(normals) = attribute(Mesh::ATTRIBUTE_NORMAL) else {
            panic!("NORMAL is not Snorm8x4");
        };
        let VertexAttributeValues::Float16x2(uvs) = attribute(Mesh::ATTRIBUTE_UV_0) else {
            panic!("UV_0 is not Float16x2");
        };
        let VertexAttributeValues::Float16x2(textures) = attribute(Mesh::ATTRIBUTE_UV_1) else {
            panic!("UV_1 is not Float16x2");
        };
        let VertexAttributeValues::Unorm8x4(colors) = attribute(Mesh::ATTRIBUTE_COLOR) else {
            panic!("COLOR is not Unorm8x4");
        };
        let VertexAttributeValues::Unorm8x4(light) = attribute(LIGHT) else {
            panic!("LIGHT is not Unorm8x4");
        };
        Decoded {
            positions: positions
                .iter()
                .map(|&[x, y, z, _]| [x, y, z].map(f32::from))
                .collect(),
            normals: normals
                .iter()
                .map(|&[x, y, z, _]| [x, y, z].map(|c| (f32::from(c) / 127.0).max(-1.0)))
                .collect(),
            uvs: uvs.iter().map(|&uv| uv.map(f32::from)).collect(),
            textures: textures.iter().map(|&t| t.map(f32::from)).collect(),
            colors: colors.clone(),
            light: light.clone(),
        }
    }

    /// The vertex colour the terrain carried before P6: the tint in linear light and the AO
    /// light factor.
    fn colour_before(looks: &BlockAppearances, block: BlockId, ao: u8) -> [f32; 4] {
        let [r, g, b, _] = Color::srgb_u8(
            looks.get(block).tint[0],
            looks.get(block).tint[1],
            looks.get(block).tint[2],
        )
        .to_linear()
        .to_f32_array();
        [r, g, b, 0.55 + 0.45 * f32::from(ao) / 3.0]
    }

    /// What `terrain.wesl` makes of a vertex colour: Bevy's `srgb_to_linear` (the formula of
    /// `Color::to_linear`) on the tint, and its AO light factor.
    fn colour_in_shader([r, g, b, a]: [u8; 4]) -> [f32; 4] {
        let [lr, lg, lb, _] = Color::srgb_u8(r, g, b).to_linear().to_f32_array();
        [lr, lg, lb, 0.55 + 0.45 * f32::from(a) / 255.0]
    }

    #[test]
    fn vertices_carry_uvs_layer_flags_tint_and_ao() {
        let grass = BlockAppearance {
            faces: [FaceTexture {
                layer: 255,
                flags: FaceFlags::TINTED.union(FaceFlags::RANDOM_ROTATION),
            }; 6],
            tint: [255, 0, 7],
            random_rotation: [false; 6],
        };
        let looks = BlockAppearances::new(vec![BlockAppearance::MISSING, grass]);
        let mesh = ChunkMesh {
            positions: vec![[0.0, 32.0, 17.0], [32.0, 0.0, 31.0]],
            normals: vec![[0.0, 1.0, 0.0], [-1.0, 0.0, 0.0]],
            uvs: vec![[0.0, 32.0], [31.0, 0.0]],
            ao: vec![3, 0],
            light: vec![[u8::MAX; 4], [0, 17, 34, 255]],
            blocks: vec![BlockId(1), BlockId(9)],
            textures: vec![grass.faces[0], BlockAppearance::MISSING.faces[0]],
            indices: vec![0, 1, 0],
        };
        let bevy_mesh = to_bevy_mesh(mesh, &looks).expect("a mesh with a triangle");
        let decoded = decode(&bevy_mesh);
        assert_eq!(decoded.positions, [[0.0, 32.0, 17.0], [32.0, 0.0, 31.0]]);
        assert_eq!(decoded.normals, [[0.0, 1.0, 0.0], [-1.0, 0.0, 0.0]]);
        assert_eq!(decoded.uvs, [[0.0, 32.0], [31.0, 0.0]]);
        assert_eq!(decoded.textures, [[255.0, 3.0], [0.0, 0.0]]);
        // The sRGB tint bytes, open corner; an unknown id is untinted white, fully occluded.
        assert_eq!(decoded.colors, [[255, 0, 7, 255], [255, 255, 255, 0]]);
        // ADR 0042: the light goes through as its bytes.
        assert_eq!(decoded.light, [[255; 4], [0, 17, 34, 255]]);
        assert_eq!(
            bevy_mesh.final_aabb,
            Some(Aabb3d::from_min_max([0.0, 0.0, 17.0], [32.0, 32.0, 31.0]))
        );
    }

    /// Step P6: the 24-byte layout decodes to exactly what the 56-byte one carried (positions,
    /// normals, UVs, layers and flags bit for bit; tint and AO as the shader computes them,
    /// within 1e-6, well inside the 1/255 a byte could lose) on real greedy meshes: a bumpy
    /// surface of three blocks in chunks of negative and positive coordinates, a full chunk
    /// (32 × 32 quads on its six borders, UVs up to 32) and a single block.
    #[test]
    fn the_compact_layout_decodes_to_the_values_before_p6() {
        let registry = crate::content::load_core_registry().expect("core content loads");
        let id = |name: &str| registry.id_of(name).expect("a core block");
        let (stone, dirt, grass) = (
            id("mossholm_survival:stone"),
            id("mossholm_survival:dirt"),
            id("mossholm_survival:grass_block"),
        );
        // The three blocks the meshes hold get their own layer per face (`rank × 13 + face + 1`:
        // distinct, and within a byte whatever the registry's size), every id a dark tint
        // channel and some flags.
        let meshed = [stone, dirt, grass];
        let looks = BlockAppearances::new(
            (0..registry.len())
                .map(|i| {
                    let i = u8::try_from(i).expect("a small registry");
                    let rank = meshed.iter().position(|block| block.0 == u16::from(i));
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
                        tint: [i.wrapping_mul(37), 3, 255 - i],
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
        let expected_layout = [
            (Mesh::ATTRIBUTE_POSITION.id, VertexFormat::Float16x4),
            (Mesh::ATTRIBUTE_NORMAL.id, VertexFormat::Snorm8x4),
            (Mesh::ATTRIBUTE_UV_0.id, VertexFormat::Float16x2),
            (Mesh::ATTRIBUTE_UV_1.id, VertexFormat::Float16x2),
            (Mesh::ATTRIBUTE_COLOR.id, VertexFormat::Unorm8x4),
            (LIGHT.id, VertexFormat::Unorm8x4),
        ];
        let mut longest_uv = 0.0_f32;
        for padded in &chunks {
            let reference = mesh_greedy(padded, &registry, &looks);
            assert!(!reference.is_empty());
            let bevy_mesh = to_bevy_mesh(reference.clone(), &looks).expect("faces");
            // 24 bytes, and the light's 4 since ADR 0042.
            assert_eq!(bevy_mesh.get_vertex_size(), 28);
            let layout: Vec<_> = bevy_mesh
                .attributes()
                .map(|(attribute, _)| (attribute.id, attribute.format))
                .collect();
            assert_eq!(layout, expected_layout);
            assert_eq!(
                bevy_mesh.indices(),
                Some(&Indices::U32(reference.indices.clone()))
            );
            assert_eq!(bevy_mesh.final_aabb, bounds(&reference.positions));

            let decoded = decode(&bevy_mesh);
            assert_eq!(decoded.positions, reference.positions);
            assert_eq!(decoded.normals, reference.normals);
            assert_eq!(decoded.uvs, reference.uvs);
            let textures: Vec<[f32; 2]> = reference
                .textures
                .iter()
                .map(|t| [f32::from(t.layer), f32::from(t.flags.0)])
                .collect();
            assert_eq!(decoded.textures, textures);
            for (i, &colour) in decoded.colors.iter().enumerate() {
                let (block, ao) = (reference.blocks[i], reference.ao[i]);
                let [r, g, b, _] = colour;
                assert_eq!([r, g, b], looks.get(block).tint);
                let before = colour_before(&looks, block, ao);
                let now = colour_in_shader(colour);
                for (now, before) in now.into_iter().zip(before) {
                    assert!(
                        (now - before).abs() <= 1e-6,
                        "vertex {i}: {now} != {before}"
                    );
                }
            }
            longest_uv = reference
                .uvs
                .iter()
                .flatten()
                .fold(longest_uv, |longest, &c| longest.max(c));
        }
        assert!(longest_uv >= 32.0, "a quad spans a whole chunk");
    }

    #[test]
    fn a_mesh_without_faces_is_none() {
        assert!(to_bevy_mesh(ChunkMesh::default(), &BlockAppearances::default()).is_none());
    }
}
