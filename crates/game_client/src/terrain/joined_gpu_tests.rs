//! Connected textures and glows through the real pipeline (ADR 0022): run by hand,
//! `cargo nextest run -p game_client --run-ignored only joined_gpu_tests`.

use bevy::camera::ScalingMode;
use bevy::camera::visibility::NoFrustumCulling;
use bevy::prelude::*;
use game_content::test_support::shipped_registry;
use game_voxel::{
    BlockId, ChunkPos,
    appearance::Away,
    mesher::{PaddedChunk, mesh_greedy},
};

use super::chunks::{ChunkMaterial, CutoutMaterial, to_bevy_mesh};
use super::fluid_gpu_tests::{app, looks, picture};
use crate::block_textures::TEXTURE_SIZE;

const SIDE: u32 = TEXTURE_SIZE;

/// A wall of panes, a long shelf and a pillar seen from the south, a texel a pixel: the wall
/// has a frame around it and nothing between two panes. The rest is to look at
/// (`mossholm_gpu_tests/joined.png` in the temporary folder).
#[test]
#[ignore = "needs a GPU"]
fn a_wall_of_panes_has_one_frame() {
    let registry = shipped_registry();
    let looks = looks(&registry);
    let id = |name: &str| {
        registry
            .id_of(&format!("mossholm_survival:{name}"))
            .unwrap()
    };
    let (pane, shelf, pillar) = (id("glass"), id("bookshelf"), id("sandstone"));
    let padded = PaddedChunk::sample(ChunkPos::new(0, 0, 0), |p| match (p.x, p.y, p.z) {
        (1..=4, 1..=3, 4) => pane,
        (6..=8, 1, 4) => shelf,
        (7, 3, 4) => shelf,
        (10, 1..=3, 4) => pillar,
        _ => BlockId::AIR,
    });
    let buckets = mesh_greedy(&padded, &registry, &looks).split_buckets(&registry, &looks);
    let meshes = [buckets.opaque, buckets.cutout].map(|mesh| to_bevy_mesh(mesh, &looks).unwrap());
    let mut app = app(looks);
    let opaque = app.world().resource::<ChunkMaterial>().0.clone();
    let cutout = app.world().resource::<CutoutMaterial>().0.clone();
    for (mesh, material) in meshes.into_iter().zip([opaque, cutout]) {
        let mesh = app.world_mut().resource_mut::<Assets<Mesh>>().add(mesh);
        app.world_mut()
            .spawn((Mesh3d(mesh), MeshMaterial3d(material), NoFrustumCulling));
    }
    let (width, height) = (12_u32, 5_u32);
    let middle = Vec3::new(width as f32 / 2.0, height as f32 / 2.0, 4.5);
    let view = (
        Projection::Orthographic(OrthographicProjection {
            scaling_mode: ScalingMode::Fixed {
                width: width as f32,
                height: height as f32,
            },
            ..OrthographicProjection::default_3d()
        }),
        Transform::from_translation(middle + Vec3::Z * 10.0).looking_at(middle, Vec3::Y),
    );
    let size = UVec2::new(width * SIDE, height * SIDE);
    let picture = picture(&mut app, "joined", size, view);
    let at = |x: u32, y: u32| {
        let at = ((y * size.x + x) * 4) as usize;
        [picture[at], picture[at + 1], picture[at + 2]]
    };
    let empty = at(0, 0);
    // The wall: columns 1 to 4, rows 1 to 3 from the top (y = 3 down to 1).
    let (left, top) = (SIDE, SIDE);
    let (right, bottom) = (5 * SIDE - 1, 4 * SIDE - 1);
    for (x, y) in [
        (left, 2 * SIDE),
        (right, 2 * SIDE),
        (3 * SIDE, top),
        (3 * SIDE, bottom),
    ] {
        assert_ne!(at(x, y), empty, "the frame at {x}, {y}");
    }
    for seam in [2 * SIDE, 3 * SIDE, 4 * SIDE] {
        for x in [seam - 1, seam] {
            assert_eq!(at(x, 2 * SIDE + 2), empty, "between two panes at {x}");
        }
    }
    for seam in [2 * SIDE, 3 * SIDE] {
        for y in [seam - 1, seam] {
            assert_eq!(at(3 * SIDE + 2, y), empty, "between two panes at row {y}");
        }
    }
}

/// The lamp in the dark, seen from the south: its heart shows its own colour, whatever the
/// light, and its dim edge does not (`mossholm_gpu_tests/glow.png`).
#[test]
#[ignore = "needs a GPU"]
fn a_glow_ignores_the_shade() {
    let registry = shipped_registry();
    let looks = looks(&registry);
    let lamp = registry
        .id_of("mossholm_survival:amber_lamp[lit=true]")
        .unwrap();
    // No light at all reaches it.
    let dark = |_| [0; 4];
    let padded = PaddedChunk::sample(ChunkPos::new(0, 0, 0), |p| {
        if (p.x, p.y, p.z) == (1, 1, 4) {
            lamp
        } else {
            BlockId::AIR
        }
    })
    .with_light(ChunkPos::new(0, 0, 0), dark);
    let mesh = to_bevy_mesh(mesh_greedy(&padded, &registry, &looks), &looks).unwrap();
    let mut app = app(looks);
    let material = app.world().resource::<ChunkMaterial>().0.clone();
    let mesh = app.world_mut().resource_mut::<Assets<Mesh>>().add(mesh);
    app.world_mut()
        .spawn((Mesh3d(mesh), MeshMaterial3d(material), NoFrustumCulling));
    let middle = Vec3::new(1.5, 1.5, 4.5);
    let view = (
        Projection::Orthographic(OrthographicProjection {
            scaling_mode: ScalingMode::Fixed {
                width: 1.0,
                height: 1.0,
            },
            ..OrthographicProjection::default_3d()
        }),
        Transform::from_translation(middle + Vec3::Z * 10.0).looking_at(middle, Vec3::Y),
    );
    let picture = picture(&mut app, "glow", UVec2::splat(SIDE), view);
    let texels = picture.as_chunks::<4>().0;
    let green = |texel: &&[u8; 4]| texel[1];
    let brightest = texels.iter().map(|t| green(&t)).max().unwrap();
    let darkest = texels.iter().map(|t| green(&t)).min().unwrap();
    // The texture's heart is over 240; its edge, near 80 in full light, is dark.
    assert!(brightest > 200 && darkest < 60, "{brightest} {darkest}");
}

/// Two of one block, the second drawn away from its place (`offset`): the same picture, moved,
/// its texture with it (`mossholm_gpu_tests/offset.png`).
#[test]
#[ignore = "needs a GPU"]
fn a_look_away_from_its_place_takes_its_texture_along() {
    let registry = shipped_registry();
    let looks = looks(&registry);
    let block = registry.id_of("mossholm_survival:bookshelf").unwrap();
    let padded = PaddedChunk::sample(ChunkPos::new(0, 0, 0), |p| {
        if matches!((p.x, p.y, p.z), (1 | 3, 1, 4)) {
            block
        } else {
            BlockId::AIR
        }
    });
    let mut mesh = mesh_greedy(&padded, &registry, &looks);
    // A quarter of a block to the right, an eighth down.
    mesh.moved = (0..mesh.positions.len() / 4)
        .filter(|quad| mesh.positions[quad * 4][0] >= 3.0)
        .map(|quad| (u32::try_from(quad).unwrap(), Away::By([4, -2, 0])))
        .collect();
    assert_eq!(mesh.moved.len(), 6);
    let mesh = to_bevy_mesh(mesh, &looks).unwrap();
    let mut app = app(looks);
    let material = app.world().resource::<ChunkMaterial>().0.clone();
    let mesh = app.world_mut().resource_mut::<Assets<Mesh>>().add(mesh);
    app.world_mut()
        .spawn((Mesh3d(mesh), MeshMaterial3d(material), NoFrustumCulling));
    let (width, height) = (6_u32, 3_u32);
    let middle = Vec3::new(width as f32 / 2.0, height as f32 / 2.0, 4.5);
    let view = (
        Projection::Orthographic(OrthographicProjection {
            scaling_mode: ScalingMode::Fixed {
                width: width as f32,
                height: height as f32,
            },
            ..OrthographicProjection::default_3d()
        }),
        Transform::from_translation(middle + Vec3::Z * 10.0).looking_at(middle, Vec3::Y),
    );
    let size = UVec2::new(width * SIDE, height * SIDE);
    let picture = picture(&mut app, "offset", size, view);
    let at = |x: u32, y: u32| {
        let at = ((y * size.x + x) * 4) as usize;
        [picture[at], picture[at + 1], picture[at + 2]]
    };
    let empty = at(0, 0);
    let mut drawn = 0;
    for y in 0..SIDE {
        for x in 0..SIDE {
            let still = at(SIDE + x, SIDE + y);
            let away = at(3 * SIDE + SIDE / 4 + x, SIDE + SIDE / 8 + y);
            let near = still.iter().zip(away).all(|(a, b)| a.abs_diff(b) <= 1);
            assert!(near, "{still:?} and {away:?} at {x}, {y}");
            drawn += u32::from(still != empty);
        }
    }
    assert!(drawn > SIDE * SIDE / 2, "{drawn} texels drawn");
    // Nothing is left where it would stand.
    assert_eq!(at(3 * SIDE + 2, SIDE + SIDE / 2), empty);
}

/// Two of one block from above, the second turned by a sixteenth of a turn about the middle of
/// its cell: each of its texels is where the turn brings it (`mossholm_gpu_tests/turned.png`).
#[test]
#[ignore = "needs a GPU"]
fn a_look_turned_finely_takes_its_texture_along() {
    // Pixels a texel, so that a turned one holds the pixel nearest to its middle.
    const PIXELS: u32 = 4;
    let registry = shipped_registry();
    let looks = looks(&registry);
    let block = registry.id_of("mossholm_survival:bookshelf").unwrap();
    let padded = PaddedChunk::sample(ChunkPos::new(0, 0, 0), |p| {
        if matches!((p.x, p.y, p.z), (1 | 4, 1, 1)) {
            block
        } else {
            BlockId::AIR
        }
    });
    let mut mesh = mesh_greedy(&padded, &registry, &looks);
    let away = Away::Turned {
        column: [4, 1],
        sixteenths: 1,
    };
    mesh.moved = (0..mesh.positions.len() / 4)
        .filter(|quad| mesh.positions[quad * 4][0] >= 3.0)
        .map(|quad| (u32::try_from(quad).unwrap(), away))
        .collect();
    assert_eq!(mesh.moved.len(), 6);
    let mesh = to_bevy_mesh(mesh, &looks).unwrap();
    let mut app = app(looks);
    let material = app.world().resource::<ChunkMaterial>().0.clone();
    let mesh = app.world_mut().resource_mut::<Assets<Mesh>>().add(mesh);
    app.world_mut()
        .spawn((Mesh3d(mesh), MeshMaterial3d(material), NoFrustumCulling));
    let (width, depth) = (6_u32, 3_u32);
    let middle = Vec3::new(width as f32 / 2.0, 2.0, depth as f32 / 2.0);
    let view = (
        Projection::Orthographic(OrthographicProjection {
            scaling_mode: ScalingMode::Fixed {
                width: width as f32,
                height: depth as f32,
            },
            ..OrthographicProjection::default_3d()
        }),
        // From above, north up: right along x, down along z.
        Transform::from_translation(middle + Vec3::Y * 10.0).looking_at(middle, Vec3::NEG_Z),
    );
    let block_pixels = SIDE * PIXELS;
    let size = UVec2::new(width * block_pixels, depth * block_pixels);
    let picture = picture(&mut app, "turned", size, view);
    let at = |x: f32, z: f32| {
        let [x, y] = [x, z].map(|c| (c * block_pixels as f32) as u32);
        let at = ((y * size.x + x) * 4) as usize;
        [picture[at], picture[at + 1], picture[at + 2]]
    };
    let mut seen = std::collections::BTreeSet::new();
    for row in 0..SIDE {
        for column in 0..SIDE {
            let [x, z] = [column, row].map(|c| (c as f32 + 0.5) / SIDE as f32);
            let still = at(1.0 + x, 1.0 + z);
            let [turned_x, _, turned_z] = away.place([4.0 + x, 2.0, 1.0 + z]);
            let turned = at(turned_x, turned_z);
            let near = still.iter().zip(turned).all(|(a, b)| a.abs_diff(b) <= 1);
            assert!(near, "{still:?} and {turned:?} at {column}, {row}");
            seen.insert(still);
        }
    }
    assert!(seen.len() > 4, "a plain picture proves nothing");
}
