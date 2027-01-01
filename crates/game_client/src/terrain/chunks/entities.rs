//! The mesh entities of each chunk: found by chunk and bucket, with their columns and sizes.

use std::collections::HashMap;

use bevy::mesh::Indices;
use bevy::prelude::*;
use game_voxel::ChunkPos;

use crate::terrain::vertex::TERRAIN_VERTEX;
use crate::terrain::vertex::looks::LIGHT_VERTEX;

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
        let vertices = mesh
            .try_attribute(TERRAIN_VERTEX)
            .or_else(|_| mesh.try_attribute(LIGHT_VERTEX))
            .ok()?
            .len();
        // Faces of four corners, two triangles each: not counted by the indices, which may name a
        // face twice (`terrain::facing`).
        Some(Self {
            vertices: vertices as u64,
            triangles: vertices as u64 / 2,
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

/// What the card holds of one mesh or of several beside their size: how much of it is in the lighter
/// of its two formats (ADR 0090).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Makeup {
    /// Vertices of 8 bytes (`vertex::looks`); the others take 12.
    pub light_vertices: u64,
    /// Indices, a face named twice counted twice (`terrain::facing`).
    pub indices: u64,
    /// Those of them that take 4 bytes, not 2.
    pub wide_indices: u64,
}

impl Makeup {
    /// Of `mesh`, still holding its data.
    pub fn of(mesh: &Mesh) -> Self {
        let light_vertices = mesh
            .try_attribute(LIGHT_VERTEX)
            .map_or(0, |v| v.len() as u64);
        let (indices, wide_indices) = match mesh.try_indices() {
            Ok(Indices::U16(indices)) => (indices.len() as u64, 0),
            Ok(Indices::U32(indices)) => (indices.len() as u64, indices.len() as u64),
            Err(_) => (0, 0),
        };
        Self {
            light_vertices,
            indices,
            wide_indices,
        }
    }

    /// This one, `before` taken from it and `after` added.
    fn replaced(self, before: Self, after: Self) -> Self {
        let change = |of: fn(&Self) -> u64| (of(&self) + of(&after)).saturating_sub(of(&before));
        Self {
            light_vertices: change(|makeup| makeup.light_vertices),
            indices: change(|makeup| makeup.indices),
            wide_indices: change(|makeup| makeup.wide_indices),
        }
    }
}

/// A render bucket (ADR 0022 stage D): a chunk has a mesh entity per bucket with faces.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Bucket {
    Opaque,
    /// Faces of cutout blocks (leaves), drawn with [`CutoutMaterial`](super::CutoutMaterial).
    Cutout,
    /// Faces of translucent fluids (ADR 0047) and blocks, drawn with
    /// [`TranslucentMaterial`](super::TranslucentMaterial).
    Translucent,
    /// The free models of the blocks' looks (ADR 0076), drawn with
    /// [`CutoutMaterial`](super::CutoutMaterial).
    Models,
}

impl Bucket {
    pub const ALL: [Self; 4] = [Self::Opaque, Self::Cutout, Self::Translucent, Self::Models];

    /// Whether a mesh of it stands for the chunk's land, which the far view then leaves out: not
    /// models, which stop being drawn before the chunk does.
    fn is_land(self) -> bool {
        self != Self::Models
    }
}

/// Mesh entity of each chunk and bucket that has visible faces, with the running totals of their sizes
/// (read when each mesh is put in the scene, while it still holds its data: stage 3 of
/// `research_notes/Rendering performance/view_distance_scaling.md`, no walk of every chunk
/// entity per frame).
#[derive(Resource, Default)]
pub struct ChunkEntities {
    pub(super) map: HashMap<(ChunkPos, Bucket), ChunkEntity>,
    /// Every chunk entity, in no order (removed by `swap_remove`, each entry's place kept in
    /// its `ChunkEntity::slot`): a per-frame diagnostic walks one slice of it, never all.
    pub(super) order: Vec<((ChunkPos, Bucket), Entity)>,
    pub(super) totals: MeshSize,
    makeup: Makeup,
    /// Chunk mesh entities, but for the models', per chunk column (x, z): the far view's drawn mask
    /// (`terrain::far::mask`) hides far tiles where a column has any.
    columns: HashMap<(i32, i32), u32>,
    /// Changes when a column gains its first entity or loses its last one.
    columns_revision: u64,
    /// How many meshes were put in the scene so far.
    made: u64,
}

/// A chunk's mesh entity.
pub(super) struct ChunkEntity {
    pub(super) entity: Entity,
    /// The mesh asset, kept alive by this handle.
    pub(super) handle: Handle<Mesh>,
    pub(super) size: MeshSize,
    makeup: Makeup,
    /// The number of its mesh, among all those put in the scene.
    made: u64,
    /// Its place in `ChunkEntities::order`.
    pub(super) slot: usize,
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

    /// What every chunk mesh in the scene is made of, drawn or not.
    pub fn makeup(&self) -> Makeup {
        self.makeup
    }

    /// The mesh at `key`, just inserted or replaced, is made of `makeup`.
    pub(super) fn made_of(&mut self, key: (ChunkPos, Bucket), makeup: Makeup) {
        if let Some(chunk) = self.map.get_mut(&key) {
            let before = std::mem::replace(&mut chunk.makeup, makeup);
            self.made += 1;
            chunk.made = self.made;
            self.makeup = self.makeup.replaced(before, makeup);
        }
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

    /// The chunks that have a mesh, one time for each bucket, in no order.
    pub fn drawn(&self) -> impl Iterator<Item = ChunkPos> + '_ {
        self.map.keys().map(|&(pos, _)| pos)
    }

    /// The chunk columns (x, z) holding at least one chunk mesh entity, in no order.
    pub fn columns(&self) -> impl Iterator<Item = (i32, i32)> + '_ {
        self.columns.keys().copied()
    }

    /// How many columns there are in [`Self::columns`].
    pub fn column_count(&self) -> usize {
        self.columns.len()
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

    /// The meshes of chunk `pos`, in the order of [`Bucket::ALL`].
    pub fn meshes_of(
        &self,
        pos: ChunkPos,
    ) -> impl Iterator<Item = (Bucket, Entity, MeshSize)> + '_ {
        Bucket::ALL.into_iter().filter_map(move |bucket| {
            let chunk = self.map.get(&(pos, bucket))?;
            Some((bucket, chunk.entity, chunk.size))
        })
    }

    /// The numbers of the meshes of chunk `pos`, in the order of [`Bucket::ALL`], 0 for none: others once one is
    /// made again, comes or goes.
    pub fn versions_of(&self, pos: ChunkPos) -> [u64; Bucket::ALL.len()] {
        Bucket::ALL.map(|bucket| self.map.get(&(pos, bucket)).map_or(0, |chunk| chunk.made))
    }

    /// The chunks of slice `index` of `count`, as [`Self::slice`] cuts the entities: over `count`
    /// calls, each chunk of an unchanged set comes once, with the first of its meshes.
    pub fn chunks_in_slice(
        &self,
        index: usize,
        count: usize,
    ) -> impl Iterator<Item = ChunkPos> + '_ {
        let entries = self.order.iter().skip(index).step_by(count.max(1));
        entries.filter_map(|&((pos, bucket), _)| {
            let (first, ..) = self.meshes_of(pos).next()?;
            (first == bucket).then_some(pos)
        })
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
        self.made += 1;
        self.order.push(((pos, bucket), entity));
        self.map.insert(
            (pos, bucket),
            ChunkEntity {
                entity,
                handle,
                size,
                makeup: Makeup::default(),
                made: self.made,
                slot,
            },
        );
        self.totals.add(size);
        if !bucket.is_land() {
            return;
        }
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
        self.makeup = self.makeup.replaced(removed.makeup, Makeup::default());
        let column = (key.0.x, key.0.z);
        if key.1.is_land()
            && let Some(count) = self.columns.get_mut(&column)
        {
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
