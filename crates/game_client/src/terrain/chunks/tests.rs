//! The chunks' entities and columns, and what a mesh and its packed vertices hold.

use bevy::asset::RenderAssetUsages;
use bevy::mesh::{Indices, VertexAttributeValues, VertexFormat};
use bevy::render::render_resource::PrimitiveTopology;
use game_voxel::{
    BlockId, BlockPos, CHUNK_SIZE,
    appearance::{Away, BlockAppearance, FaceFlags, FaceTexture},
    mesher::{ChunkMesh, PaddedChunk, mesh_greedy},
};

use super::build::{bounds, indices};
use super::*;
use crate::terrain::vertex::looks::LIGHT_VERTEX;
use crate::terrain::vertex::{TERRAIN_VERTEX, TerrainVertex};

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

/// The same in lighter vertices, with narrow indices, half of its faces named twice.
fn lighter(count: usize) -> Mesh {
    let mut mesh = quads(count);
    mesh.remove_attribute(TERRAIN_VERTEX);
    let vertices = VertexAttributeValues::Uint32x2(vec![[0; 2]; 4 * count]);
    mesh.insert_attribute(LIGHT_VERTEX, vertices);
    mesh.insert_indices(Indices::U16(vec![0; 9 * count]));
    mesh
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
    let light = lighter(3);
    assert_eq!(MeshSize::of(&light), MeshSize::of(&mesh));
    // What the render world's extraction does to a `RENDER_WORLD` mesh.
    mesh.take_gpu_data().unwrap();
    assert_eq!(MeshSize::of(&mesh), None);
}

/// What the meshes are made of follows them as they come, are replaced and go.
#[test]
fn the_makeup_follows_the_meshes() {
    let (key, other) = (
        (ChunkPos::new(0, 0, 0), Bucket::Opaque),
        (ChunkPos::new(0, 0, 0), Bucket::Cutout),
    );
    let mut entities = ChunkEntities::default();
    for (key, mesh) in [(key, quads(3)), (other, lighter(2))] {
        entities.insert(
            key,
            Entity::PLACEHOLDER,
            Handle::default(),
            MeshSize::default(),
        );
        entities.made_of(key, Makeup::of(&mesh));
    }
    let both = Makeup {
        light_vertices: 8,
        indices: 36,
        wide_indices: 18,
    };
    assert_eq!(entities.makeup(), both);
    entities.made_of(key, Makeup::of(&lighter(1)));
    let after = Makeup {
        light_vertices: 12,
        indices: 27,
        wide_indices: 0,
    };
    assert_eq!(entities.makeup(), after);
    entities.remove(key);
    entities.remove(other);
    assert_eq!(entities.makeup(), Makeup::default());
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
    // A chunk of two meshes comes once, with the first of them.
    entities.insert(
        (positions[1], Bucket::Cutout),
        world.spawn_empty().id(),
        Handle::default(),
        MeshSize::default(),
    );
    let mut chunks: Vec<ChunkPos> = (0..3)
        .flat_map(|index| entities.chunks_in_slice(index, 3))
        .collect();
    chunks.sort_by_key(|pos| (pos.x, pos.y, pos.z));
    let mut kept: Vec<ChunkPos> = entities.positions().collect();
    kept.sort_by_key(|pos| (pos.x, pos.y, pos.z));
    assert_eq!(chunks, kept);
    let buckets: Vec<Bucket> = entities.meshes_of(positions[1]).map(|m| m.0).collect();
    assert_eq!(buckets, [Bucket::Opaque, Bucket::Cutout]);
    entities.remove((positions[1], Bucket::Cutout));
    for (slot, &(pos, entity)) in entities.order.iter().enumerate() {
        let chunk = &entities.map[&pos];
        assert_eq!((chunk.slot, chunk.entity), (slot, entity));
    }
}

/// The columns follow the entities: a column counts while any chunk of it, in any bucket,
/// has an entity, and the revision changes only when a column comes or goes. The models' alone do
/// not count: they go before the far view comes.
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
    add(&mut entities, high, Bucket::Models);
    entities.remove((high, Bucket::Opaque));
    assert!(!entities.has_column(2, -3));
    let gone = entities.columns_revision();
    add(&mut entities, low, Bucket::Models);
    entities.remove((high, Bucket::Models));
    assert_eq!(entities.columns_revision(), gone);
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
    let (u, v) = game_voxel::appearance::texture_axes(vertex.face);
    let along = |axis: game_voxel::Face| {
        let p = position(vertex);
        let a = axis.offset().map(|c| c as f32);
        p[0] * a[0] + p[1] * a[1] + p[2] * a[2]
    };
    [along(u), along(v)]
}

/// Positions in sixteenths of a block (box models: a slab's top at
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
        models: game_voxel::mesher::ChunkModels::default(),
        from_afar: false,
    };
    let decoded = decode(&to_bevy_mesh(mesh, &BlockAppearances::default()).expect("a mesh"));
    let unpacked: Vec<[f32; 3]> = decoded.iter().map(position).collect();
    assert_eq!(unpacked, positions);
}

/// On the shipped packs: a cobblestone slab meshed by the greedy mesher and
/// packed shows its top at half a block.
#[test]
fn a_shipped_slab_is_drawn_at_half_height() {
    let registry = crate::content::load_shipped_registry().expect("shipped content loads");
    let slab = registry
        .id_of("mossholm_survival:cobblestone_slab[half_cell=bottom]")
        .expect("the shipped slab");
    let padded = game_voxel::mesher::PaddedChunk::sample(game_voxel::ChunkPos::new(0, 0, 0), |p| {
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
        models: game_voxel::mesher::ChunkModels::default(),
        from_afar: false,
    };
    let bevy_mesh = to_bevy_mesh(mesh, &BlockAppearances::default()).expect("a mesh");
    let Some(VertexAttributeValues::Uint32x3(words)) = bevy_mesh.attribute(TERRAIN_VERTEX) else {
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
        models: game_voxel::mesher::ChunkModels::default(),
        from_afar: false,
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
        models: game_voxel::mesher::ChunkModels::default(),
        from_afar: false,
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
