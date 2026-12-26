//! The sky's light drawn for real (ADR 0080), into pictures, without a window. Ignored by
//! default; after touching `shade_lit` or what the frame shares:
//!
//! ```sh
//! cargo nextest run --workspace --run-ignored only -E "test(gpu_tests)"
//! ```

use std::path::Path;

use bevy::camera::ScalingMode;
use bevy::camera::visibility::NoFrustumCulling;
use bevy::mesh::{Indices, PrimitiveTopology, VertexAttributeValues};
use bevy::prelude::*;
use game_content::test_support::shipped_registry;
use game_voxel::Face;

use super::chunks::ChunkMaterial;
use super::fluid_gpu_tests::{app, looks, picture};
use super::textures::TEXTURE_SIZE;
use super::vertex::{TERRAIN_VERTEX, TerrainVertex};
use crate::shading::sky::SkyNow;
use crate::shading::{ShadingLook, ShadingSettings};

const SIDE: u32 = TEXTURE_SIZE;
const DRAWN: &str = "stone";
/// What lights each square: red, green, blue block light and the sky's, levels 0 to 15.
const LIT: [[u8; 4]; 5] = [
    [0, 0, 0, 15],
    [0, 0, 0, 8],
    [15, 12, 7, 0],
    [15, 12, 7, 15],
    [0, 0, 0, 0],
];

/// The top faces of blocks `x = 0..`, one a line of [`LIT`], of the texture layer `layer`.
fn tops(layer: u16) -> Mesh {
    let (mut vertices, mut indices) = (Vec::new(), Vec::new());
    for (x, lit) in LIT.iter().enumerate() {
        let (x, first) = (u16::try_from(x).unwrap(), vertices.len() as u32);
        for (dx, z) in [(0, 0), (0, 1), (1, 1), (1, 0)] {
            let vertex = TerrainVertex {
                sixteenths: [(x + dx) * 16, 16, z * 16],
                face: Face::PosY,
                ao: 3,
                flags: 0,
                layer,
                tint: 0,
                light: lit.map(|level| level * 17),
            };
            vertices.push(vertex.pack());
        }
        indices.extend([0, 1, 2, 0, 2, 3].map(|i| first + i));
    }
    Mesh::new(PrimitiveTopology::TriangleList, default())
        .with_inserted_attribute(TERRAIN_VERTEX, VertexAttributeValues::Uint32x3(vertices))
        .with_inserted_indices(Indices::U32(indices))
}

/// Full day draws what was drawn before the sky had an hour, down to the last bit once the night
/// is over; a night dims and tints what the sky lights, and leaves a lamp and a cave alone.
#[test]
#[ignore = "needs a GPU"]
fn full_day_is_the_light_of_before_and_night_dims_the_sky_alone() {
    let content = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../content"));
    let textures = crate::content::load_block_textures(content).unwrap();
    let layer = textures
        .layer_of(&format!("mossholm_survival:{DRAWN}"))
        .unwrap();
    let mut app = app(looks(&shipped_registry()));
    let mesh = app
        .world_mut()
        .resource_mut::<Assets<Mesh>>()
        .add(tops(layer));
    let material = app.world().resource::<ChunkMaterial>().0.clone();
    app.world_mut()
        .spawn((Mesh3d(mesh), MeshMaterial3d(material), NoFrustumCulling));
    let middle = Vec3::new(LIT.len() as f32 / 2.0, 0.0, 0.5);
    let above = (
        Projection::Orthographic(OrthographicProjection {
            scaling_mode: ScalingMode::Fixed {
                width: LIT.len() as f32,
                height: 1.0,
            },
            ..OrthographicProjection::default_3d()
        }),
        Transform::from_translation(middle + Vec3::Y * 10.0).looking_at(middle, Vec3::NEG_Z),
    );
    let size = UVec2::new(LIT.len() as u32 * SIDE, SIDE);

    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!(
        "../../content/mossholm_survival/assets/textures/blocks/{DRAWN}.png"
    ));
    let texture = image::open(path).unwrap().into_rgba8();
    let look = ShadingLook::new(&ShadingSettings::default());
    let curve = |level: u8| {
        let level = f32::from(level) / 15.0;
        level / (4.0 - 3.0 * level)
    };
    // The first texel, if any, that is not the texture's times `brightness(lit, channel)`.
    let wrong = |picture: &[u8], brightness: &dyn Fn([u8; 4], usize) -> f32| {
        for (square, lit) in LIT.into_iter().enumerate() {
            for (row, column) in (0..SIDE).flat_map(|row| (0..SIDE).map(move |c| (row, c))) {
                let [r, g, b, _] = texture.get_pixel(column, row).0;
                let texel = Color::srgb_u8(r, g, b).to_linear();
                let expected = Srgba::from(LinearRgba::rgb(
                    texel.red * brightness(lit, 0),
                    texel.green * brightness(lit, 1),
                    texel.blue * brightness(lit, 2),
                ))
                .to_u8_array();
                let at = ((row * size.x + square as u32 * SIDE + column) * 4) as usize;
                if (0..3).any(|c| expected[c].abs_diff(picture[at + c]) > 2) {
                    let drawn = &picture[at..at + 3];
                    return Some(format!(
                        "{lit:?} at {column}, {row}: {drawn:?} for {expected:?}"
                    ));
                }
            }
        }
        None
    };

    let day = picture(&mut app, "sky_light_day", size, above.clone());
    // The formula of before the sky had an hour.
    let before = |lit: [u8; 4], channel: usize| {
        let sky = curve(lit[3]).max(look.darkness);
        sky.max(curve(lit[channel]) * look.block_light)
    };
    assert_eq!(wrong(&day, &before), None, "by day");

    let night = SkyNow {
        level: 0.2,
        tint: Color::srgb_u8(0xa9, 0xbb, 0xff),
    };
    app.insert_resource(night);
    let dark = picture(&mut app, "sky_light_night", size, above.clone());
    let tint = night.tint.to_linear();
    let tint = [tint.red, tint.green, tint.blue];
    let hour = |lit: [u8; 4], channel: usize| {
        (curve(lit[3]) * night.level * tint[channel])
            .max(curve(lit[channel]) * look.block_light)
            .max(look.darkness)
    };
    assert_eq!(wrong(&dark, &hour), None, "at night");

    app.insert_resource(SkyNow::default());
    let again = picture(&mut app, "sky_light_day_again", size, above);
    assert!(day == again, "the night left something behind");
}
