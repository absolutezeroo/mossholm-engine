//! A chunk's mesh built from the world, and turned into Bevy's.

use bevy::asset::RenderAssetUsages;
use bevy::math::Vec3A;
use bevy::mesh::{Indices, MeshVertexAttribute, VertexAttributeValues};
use bevy::prelude::*;
use bevy::render::render_resource::PrimitiveTopology;
use bevy::shape::{Aabb3d, BoundingVolume};
use game_profiler::{Measure, now};
use game_voxel::{
    BlockRegistry, ChunkPos, ChunkStorage,
    appearance::{BlockAppearances, MovingRender},
    chunk::FaceConnectivity,
    light::LightHood,
    mesher::{ChunkBuckets, ChunkMesh, Neighbourhood, PaddedChunk, mesh_greedy},
};

use super::Picture;
use crate::terrain::facing::order::{Runs, arrange};
use crate::terrain::meshing::{BuiltMesh, Holes};
use crate::terrain::models::ModelMesh;
use crate::terrain::moving::quads::{CORNER_ORDER, PartQuads};
use crate::terrain::vertex::looks::{LIGHT_VERTEX, LookNumbers};
use crate::terrain::vertex::{TERRAIN_VERTEX, TerrainVertex, face_of, moved, sixteenths};

/// What is meshed of the centre chunk of `hood`: its cells and their border, with their second
/// `layers`, their `fluids` and their `light`, as `picture` shows them. Then, for a chunk whose
/// look changes with the distance, how the holes of its blocks are sampled.
pub(super) fn sample(
    hood: &Neighbourhood<&ChunkStorage>,
    layers: &Neighbourhood<&ChunkStorage>,
    fluids: &Neighbourhood<&ChunkStorage>,
    light: &LightHood,
    picture: &Picture,
    appearances: &BlockAppearances,
) -> (PaddedChunk, Option<Holes>) {
    // The light of the 34³ cells too (ADR 0042), read from the 27 chunks' shared light.
    let mut padded = PaddedChunk::from_neighbourhood(hood)
        .with_seconds(layers)
        .with_fluids(fluids)
        .with_light_hood(light)
        .showing(hood.center(), &picture.shown);
    if picture.flat_light {
        padded = padded.with_flat_light();
    }
    // Its own blocks alone say whether it changes with the distance: its neighbours' never close.
    let changes_afar = hood
        .chunk(hood.center())
        .is_some_and(|blocks| appearances.changes_afar(blocks));
    if changes_afar {
        padded = match picture.holes {
            Holes::Open => padded,
            Holes::Closed => padded.from_afar(appearances),
            Holes::ClosedEverywhere => padded.filled_everywhere(appearances),
        };
    }
    (padded, changes_afar.then_some(picture.holes))
}

static MESH_CHUNK: Measure = Measure::new("mesh.chunk");

/// The whole job of meshing the centre chunk of `hood`: sampling (34³ reads, and as many of
/// `layers`, the second layers, and of `fluids`, the fluid layers, when one of the 27 chunks has
/// one: ADR 0047), what `picture` shows in place of what they hold, greedy meshing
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
    let ChunkPos { x, y, z } = hood.center();
    let _scope = MESH_CHUNK.scope_of([x, y, z]);
    let began = now();
    let (padded, holes) = sample(hood, layers, fluids, light, picture, appearances);
    let ChunkBuckets {
        opaque,
        cutout,
        translucent,
        moving,
        models,
    } = mesh_greedy(&padded, registry, appearances).split_buckets(registry, appearances);
    if let Some(block) = models.left_out {
        bevy::log::warn_once!(
            block = registry.name(block).unwrap_or_default(),
            "a chunk has more models than can be drawn: some of its blocks show their selection \
             boxes instead (told once)"
        );
    }
    let pack = |mesh: ChunkMesh, render: MovingRender| {
        let parts = PartQuads::new(&moving, render, &picture.parts, appearances);
        packed(mesh, parts, appearances)
    };
    // What is blended keeps its order. It keeps its full vertices too: it has few, and is drawn one
    // mesh after the other from the farthest, where two layouts would change pipeline at each turn.
    let looks = picture.looks.as_ref();
    let turned = |mesh: ChunkMesh, render: MovingRender| {
        let Some(packed) = pack(mesh, render) else {
            return (None, None);
        };
        if picture.in_runs {
            let (mesh, runs) = packed.in_runs(looks);
            (Some(mesh), Some(runs))
        } else {
            (Some(packed.mesh(looks)), None)
        }
    };
    // Which faces see each other through the chunk (cave culling), from its own two layers.
    let center = hood.center();
    let sight = hood.chunk(center).map_or(FaceConnectivity::ALL, |blocks| {
        game_voxel::chunk::face_connectivity(blocks, layers.chunk(center), registry)
    });
    let (opaque, opaque_runs) = turned(opaque, MovingRender::Opaque);
    let (cutout, cutout_runs) = turned(cutout, MovingRender::Cutout);
    let translucent = pack(translucent, MovingRender::Translucent);
    BuiltMesh {
        opaque,
        opaque_runs,
        cutout,
        cutout_runs,
        translucent: translucent.map(|packed| packed.mesh(None)),
        models: ModelMesh::new(&models, appearances),
        sight: Some(sight),
        holes,
        parts: picture.parts.turn(),
        built: [began, now()],
    }
}

/// The Bevy mesh of `mesh`, meshed with `looks`, in the packed terrain layout
/// (`crate::terrain::vertex`: one `Uint32x3` attribute, 12 bytes a vertex; ADR 0022 amendment of
/// 2026-12-21), `None` for a mesh without faces. The layout is part of the pipeline key and of the
/// GPU buffer a mesh lives in, so each one splits the batch the chunks share: there are two, this one
/// and the lighter one [`build_mesh`] gives the opaque and cutout meshes no block light reaches
/// (`vertex::looks`, ADR 0090). [`indices`] are of two sizes.
pub fn to_bevy_mesh(mesh: ChunkMesh, looks: &BlockAppearances) -> Option<Mesh> {
    bucket_mesh(mesh, PartQuads::default(), looks)
}

/// [`to_bevy_mesh`] with the faces of the moving `parts` drawn with it (ADR 0059).
pub fn bucket_mesh(mesh: ChunkMesh, parts: PartQuads, looks: &BlockAppearances) -> Option<Mesh> {
    packed(mesh, parts, looks).map(|packed| packed.mesh(None))
}

/// A mesh in the terrain's layout, before it is Bevy's.
struct Packed {
    vertices: Vec<[u32; 3]>,
    indices: Vec<u32>,
    aabb: Option<Aabb3d>,
}

impl Packed {
    /// In lighter vertices where `looks` are given and all of it fits (`vertex::looks`).
    fn mesh(self, looks: Option<&LookNumbers>) -> Mesh {
        match looks.and_then(|looks| looks.lighten(&self.vertices)) {
            Some(vertices) => {
                let vertices = VertexAttributeValues::Uint32x2(vertices);
                mesh_of(LIGHT_VERTEX, vertices, self.indices, self.aabb)
            }
            None => packed_mesh(self.vertices, self.indices, self.aabb),
        }
    }

    /// Its faces grouped by the way they look, some twice (`terrain::facing`).
    fn in_runs(mut self, looks: Option<&LookNumbers>) -> (Mesh, Runs) {
        let (indices, runs) = arrange(&self.indices, &self.vertices);
        self.indices = indices;
        (self.mesh(looks), runs)
    }
}

fn packed(mesh: ChunkMesh, parts: PartQuads, looks: &BlockAppearances) -> Option<Packed> {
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
    Some(Packed {
        vertices,
        indices,
        aabb,
    })
}

/// The Bevy mesh of packed `vertices`, all of them inside `aabb`.
pub fn packed_mesh(vertices: Vec<[u32; 3]>, indices: Vec<u32>, aabb: Option<Aabb3d>) -> Mesh {
    let vertices = VertexAttributeValues::Uint32x3(vertices);
    mesh_of(TERRAIN_VERTEX, vertices, indices, aabb)
}

fn mesh_of(
    attribute: MeshVertexAttribute,
    vertices: VertexAttributeValues,
    indices: Vec<u32>,
    aabb: Option<Aabb3d>,
) -> Mesh {
    let vertex_count = vertices.len();
    let mut bevy_mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::RENDER_WORLD,
    )
    .with_inserted_attribute(attribute, vertices)
    .with_inserted_indices(self::indices(indices, vertex_count));
    // Bevy computes a mesh's bounds only from `Float32x3` positions (`MeshAabb::get_aabb`,
    // bevy_camera 0.20.1), so without this the chunk gets no `Aabb` and is never culled.
    // Whoever shows the mesh gives it to the entity first (`culling::fixed_bounds`): extraction
    // then resets it (`take_gpu_data` recomputes it from the positions), which only the sorting
    // of transparent draws reads.
    bevy_mesh.final_aabb = aabb;
    bevy_mesh
}

/// `indices` into `vertex_count` vertices, in 2 bytes each where they all fit (nearly every
/// chunk), else in 4: the indices were a third of the terrain's video memory. The two sizes are
/// in different GPU buffers, so a pass may draw the terrain in two batches (ADR 0022 amendment
/// of 2026-12-24).
pub(super) fn indices(indices: Vec<u32>, vertex_count: usize) -> Indices {
    if vertex_count <= usize::from(u16::MAX) {
        Indices::U16(indices.into_iter().map(|index| index as u16).collect())
    } else {
        Indices::U32(indices)
    }
}

/// The box around `positions`, `None` without any.
pub(super) fn bounds(positions: impl Iterator<Item = [f32; 3]>) -> Option<Aabb3d> {
    let mut points = positions.map(Vec3A::from_array);
    let first = points.next()?;
    let (min, max) = points.fold((first, first), |(min, max), p| (min.min(p), max.max(p)));
    Some(Aabb3d { min, max })
}
