//! The texture of a face: its layer and flags, upright and unmirrored, turned at random only where
//! its look says so.

use super::*;

fn face_of(normal: [f32; 3]) -> Face {
    let n = normal.map(|c| c as i32);
    FACES
        .iter()
        .map(|axes| axes.face)
        .find(|face| face.offset() == n)
        .unwrap()
}

#[test]
fn each_face_samples_its_own_layer_and_flags() {
    let mesh = mesh_of(&[[5, 5, 5]]);
    assert_eq!(mesh.textures.len(), mesh.positions.len());
    for (i, texture) in mesh.textures.iter().enumerate() {
        let face = face_of(mesh.normals[i]);
        assert_eq!(texture.layer, 10 + face as u16, "{face:?}");
        assert_eq!(
            texture.flags.contains(FaceFlags::TINTED),
            face == Face::PosY,
            "{face:?}"
        );
    }
}

#[test]
fn unknown_ids_show_the_missing_texture() {
    let mesh = mesh_blocks(&[([5, 5, 5], UNKNOWN)]);
    assert!(!mesh.is_empty());
    assert!(
        mesh.textures
            .iter()
            .all(|&t| t == BlockAppearance::MISSING.faces[0])
    );
}

/// For every face of a lone block: UVs cover the unit square, the texture is not mirrored
/// seen from outside (image right × image down points into the block), and side faces
/// have image down = world down (upright textures).
#[test]
fn textures_are_upright_and_unmirrored_on_every_face() {
    let mesh = mesh_of(&[[5, 5, 5]]);
    assert_unmirrored(&mesh, true);
    // Up: image right is east (+X), image top is north (-Z).
    let top: Vec<_> = (0..mesh.positions.len())
        .filter(|&i| mesh.normals[i] == [0.0, 1.0, 0.0])
        .map(|i| (mesh.uvs[i], mesh.positions[i]))
        .collect();
    assert!(top.contains(&([0.0, 0.0], [5.0, 6.0, 5.0])), "{top:?}");
    assert!(top.contains(&([1.0, 1.0], [6.0, 6.0, 6.0])), "{top:?}");
}

/// For every quad: UVs cover the unit square and the texture is not mirrored seen from
/// outside; with `upright`, side faces also have image down = world down.
fn assert_unmirrored(mesh: &ChunkMesh, upright: bool) {
    for quad in 0..quads(mesh) {
        let range = quad * 4..quad * 4 + 4;
        let at_uv = |uv: [f32; 2]| {
            let i = range.clone().find(|&i| mesh.uvs[i] == uv).unwrap();
            mesh.positions[i]
        };
        let sub = |a: [f32; 3], b: [f32; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
        let origin = at_uv([0.0, 0.0]);
        let (right, down) = (
            sub(at_uv([1.0, 0.0]), origin),
            sub(at_uv([0.0, 1.0]), origin),
        );
        assert_eq!(
            sub(at_uv([1.0, 1.0]), origin),
            [right[0] + down[0], right[1] + down[1], right[2] + down[2]]
        );
        let cross = [
            right[1] * down[2] - right[2] * down[1],
            right[2] * down[0] - right[0] * down[2],
            right[0] * down[1] - right[1] * down[0],
        ];
        let normal = mesh.normals[quad * 4];
        let face = face_of(normal);
        assert_eq!(cross, normal.map(|c| -c), "{face:?} is mirrored");
        if upright && normal[1] == 0.0 {
            assert_eq!(down, [0.0, -1.0, 0.0], "{face:?} is not upright");
        }
    }
}

/// Random rotation is a flag for the shader (ADR 0022, amendment of 2026-12-09): the
/// listed faces get [`FaceFlags::RANDOM_ROTATION`], and nothing else changes, UVs
/// included (still upright and unmirrored).
#[test]
fn random_rotation_only_flags_the_listed_faces() {
    // Blocks in a negative chunk, a few apart (no shared faces or AO).
    let chunk = ChunkPos::new(-1, 0, 2);
    let origin = chunk.block(LocalPos::default());
    let blocks: Vec<_> = (0..8)
        .map(|i| {
            let p = [origin.x + 3 * i, origin.y + 4, origin.z + (5 * i) % 31];
            (p, STONE)
        })
        .collect();

    let rotating = [Face::PosY, Face::PosX];
    let plain = mesh_chunk(chunk, &blocks, &appearances(&[]));
    let turned = mesh_chunk(chunk, &blocks, &appearances(&rotating));
    // Only the flags change: same geometry, UVs, AO, diagonals and layers.
    assert_eq!(
        ChunkMesh {
            textures: plain.textures.clone(),
            ..turned.clone()
        },
        plain
    );
    assert!(
        plain
            .textures
            .iter()
            .all(|t| !t.flags.contains(FaceFlags::RANDOM_ROTATION))
    );
    for (i, (&before, &after)) in plain.textures.iter().zip(&turned.textures).enumerate() {
        let face = face_of(plain.normals[i]);
        let expected = if rotating.contains(&face) {
            before.flags.union(FaceFlags::RANDOM_ROTATION)
        } else {
            before.flags
        };
        assert_eq!(after.flags, expected, "{face:?}");
        assert_eq!(after.layer, before.layer, "{face:?}");
    }
    assert_unmirrored(&turned, true);
}

/// What lets a greedy mesher merge randomly rotated faces: two neighbouring top faces
/// whose blocks have different quarter turns carry the same per-vertex data (UVs, layer,
/// flags, AO) apart from their positions.
#[test]
fn neighbour_faces_with_different_turns_carry_the_same_vertex_data() {
    let (a, b) = ([5, 5, 5], [6, 5, 5]);
    let turns = |p: [i32; 3]| random_quarter_turns(BlockPos::new(p[0], p[1], p[2]));
    assert_ne!(turns(a), turns(b), "the test needs different quarter turns");
    let blocks = [(a, STONE), (b, STONE)];
    let mesh = mesh_chunk(ChunkPos::new(0, 0, 0), &blocks, &appearances(&[Face::PosY]));
    let top_of = |x: f32| {
        let first = (0..mesh.positions.len())
            .step_by(4)
            .find(|&i| {
                mesh.normals[i] == [0.0, 1.0, 0.0]
                    && (i..i + 4).all(|j| (x..=x + 1.0).contains(&mesh.positions[j][0]))
            })
            .unwrap();
        let range = first..first + 4;
        (
            mesh.uvs[range.clone()].to_vec(),
            mesh.textures[range.clone()].to_vec(),
            mesh.ao[range].to_vec(),
        )
    };
    let (top_a, top_b) = (top_of(5.0), top_of(6.0));
    assert!(top_a.1[0].flags.contains(FaceFlags::RANDOM_ROTATION));
    assert_eq!(top_a, top_b);
}
