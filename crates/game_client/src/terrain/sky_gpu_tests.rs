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

use super::chunks::{ChunkMaterial, TranslucentMaterial};
use super::fluid_gpu_tests::{app, looks, picture, picture_with};
use super::vertex::{TERRAIN_VERTEX, TerrainVertex};
use crate::block_textures::TEXTURE_SIZE;
use crate::shading::sky::objects::{
    AllFalling, HungDisc, Place, SkyImages, SkyObjects, Square, array_of,
};
use crate::shading::sky::{DrawnSky, SkyNow};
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
        ..SkyNow::default()
    };
    app.insert_resource(DrawnSky(night));
    let dark = picture(&mut app, "sky_light_night", size, above.clone());
    let tint = night.tint.to_linear();
    let tint = [tint.red, tint.green, tint.blue];
    let hour = |lit: [u8; 4], channel: usize| {
        (curve(lit[3]) * night.level * tint[channel])
            .max(curve(lit[channel]) * look.block_light)
            .max(look.darkness)
    };
    assert_eq!(wrong(&dark, &hour), None, "at night");

    app.insert_resource(DrawnSky::default());
    let again = picture(&mut app, "sky_light_day_again", size, above);
    assert!(day == again, "the night left something behind");
}

/// Red, green and blue of the texel at `at`.
fn texel(picture: &[u8], size: UVec2, at: UVec2) -> [u8; 3] {
    let first = ((at.y * size.x + at.x) * 4) as usize;
    [picture[first], picture[first + 1], picture[first + 2]]
}

/// The sky is drawn where its colours say, behind what is blended; and land the fog hides wholly
/// is not seen against it, in any direction, above the horizon as below.
#[test]
#[ignore = "needs a GPU"]
fn what_the_fog_hides_wholly_is_the_sky_behind_it() {
    let content = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../content"));
    let textures = crate::content::load_block_textures(content).unwrap();
    let layer = textures
        .layer_of(&format!("mossholm_survival:{DRAWN}"))
        .unwrap();
    let mut app = app(looks(&shipped_registry()));
    let dusk = SkyNow {
        zenith: Color::srgb_u8(0x4c, 0x5c, 0xae),
        horizon: Color::srgb_u8(0xa5, 0x8f, 0xc0),
        lit: Color::srgb_u8(0xff, 0x9c, 0x6e),
        lit_yaw: 90.0,
        ..SkyNow::default()
    };
    app.insert_resource(DrawnSky(dusk));

    let size = UVec2::new(160, 90);
    let looking = |towards: Vec3, up: Vec3| {
        (
            Projection::Perspective(PerspectiveProjection::default()),
            Transform::default().looking_to(towards, up),
        )
    };
    let fog = |start: f32, end: f32| DistanceFog {
        falloff: FogFalloff::Linear { start, end },
        ..default()
    };
    let near = |drawn: [u8; 3], color: Color| {
        let [r, g, b, _] = color.to_srgba().to_u8_array();
        drawn
            .iter()
            .zip([r, g, b])
            .all(|(drawn, wanted)| drawn.abs_diff(wanted) <= 3)
    };

    // Five squares of 100 blocks side by side, tipped up to face the camera: a wall across the
    // horizon, 200 blocks to the north (the faces are at the top of their blocks).
    let wall = Transform::from_xyz(-250.0, 50.0, -300.0)
        .with_rotation(Quat::from_rotation_x(std::f32::consts::FRAC_PI_2))
        .with_scale(Vec3::splat(100.0));
    let mesh = app
        .world_mut()
        .resource_mut::<Assets<Mesh>>()
        .add(tops(layer));
    let opaque = app.world().resource::<ChunkMaterial>().0.clone();
    let blended = app.world().resource::<TranslucentMaterial>().0.clone();
    let north = || looking(Vec3::NEG_Z, Vec3::Y);
    let mut pictures = Vec::new();
    for (name, material) in [("opaque", opaque), ("blended", blended)] {
        let wall = app
            .world_mut()
            .spawn((
                Mesh3d(mesh.clone()),
                MeshMaterial3d(material),
                NoFrustumCulling,
                wall,
            ))
            .id();
        // Without fog first: nothing but the wall shows, so this waits for its shaders.
        picture(&mut app, &format!("wall_{name}"), size, north());
        let clear = format!("wall_{name}_clear");
        let clear = picture_with(&mut app, &clear, size, north(), fog(5000.0, 9000.0));
        let hidden = format!("wall_{name}_hidden");
        let hidden = picture_with(&mut app, &hidden, size, north(), fog(20.0, 100.0));
        pictures.push((name, clear, hidden));
        app.world_mut().despawn(wall);
    }
    let sky = picture_with(&mut app, "sky_north", size, north(), fog(20.0, 100.0));
    for (name, clear, hidden) in pictures {
        // Above the horizon and below: a sky drawn last would cover what writes no depth.
        for at in [UVec2::new(80, 40), UVec2::new(80, 50)] {
            let (wall, behind) = (texel(&clear, size, at), texel(&sky, size, at));
            assert_ne!(wall, behind, "{name} wall not seen at {at}");
        }
        let furthest = hidden.iter().zip(&sky).map(|(a, b)| a.abs_diff(*b)).max();
        assert!(furthest <= Some(1), "{name}: {furthest:?} levels off");
    }

    // Each colour where it is said to be, the picture not upside down.
    let middle = size / 2;
    for (name, towards, up, wanted) in [
        ("sky_up", Vec3::Y, Vec3::NEG_Z, dusk.zenith),
        ("sky_lit", Vec3::NEG_X, Vec3::Y, dusk.lit),
        ("sky_unlit", Vec3::X, Vec3::Y, dusk.horizon),
    ] {
        let drawn = picture_with(&mut app, name, size, looking(towards, up), fog(20.0, 100.0));
        let drawn = texel(&drawn, size, middle);
        assert!(near(drawn, wanted), "{name}: {drawn:?} for {wanted:?}");
    }
    let (top, bottom) = (UVec2::new(150, 0), UVec2::new(150, 89));
    assert!(near(texel(&sky, size, bottom), dusk.horizon));
    assert!(!near(texel(&sky, size, top), dusk.horizon));
}

/// A disc is where it hangs, the right way up, over the sky and nowhere else; an eye in a fluid sees
/// none.
#[test]
#[ignore = "needs a GPU"]
fn a_disc_is_drawn_where_it_hangs() {
    let mut app = app(looks(&shipped_registry()));
    // Red on its top half, green on its bottom left, clear on its bottom right.
    let red = [255, 0, 0, 255];
    let green = [0, 255, 0, 255];
    let image = array_of(&[
        Square {
            side: 1,
            rgba: vec![0; 4],
        },
        Square {
            side: 2,
            rgba: [red, red, green, [0; 4]].concat(),
        },
    ]);
    let handle = app.world().resource::<SkyImages>().0.clone();
    let mut images = app.world_mut().resource_mut::<Assets<Image>>();
    *images.get_mut(&handle).unwrap() = image;
    // At noon, half way up to the south: its top is the way to the zenith.
    let place = Place::at(12.0, 12.0, 45.0);
    app.insert_resource(SkyObjects {
        discs: vec![HungDisc {
            place,
            size_degrees: 20.0,
            layer: 1,
            pixels: 2,
        }],
        stars: None,
        clouds: None,
        falling: AllFalling::default(),
        bolt: None,
    });
    let size = UVec2::splat(90);
    let camera = || {
        (
            // Two pixels a degree, near enough.
            Projection::Perspective(PerspectiveProjection::default()),
            Transform::default().looking_to(place.center, Vec3::Y),
        )
    };
    let fog = || DistanceFog {
        falloff: FogFalloff::Linear {
            start: 20.0,
            end: 100.0,
        },
        ..default()
    };
    let drawn = picture_with(&mut app, "sky_disc", size, camera(), fog());
    let at = |x: u32, y: u32| texel(&drawn, size, UVec2::new(x, y));
    let sky = at(5, 5);
    assert_eq!((at(40, 40), at(50, 40)), ([255, 0, 0], [255, 0, 0]));
    assert_eq!(at(40, 50), [0, 255, 0], "the picture's left is the east");
    let clear = at(50, 50);
    assert!((0..3).all(|c| clear[c].abs_diff(sky[c]) <= 2), "{clear:?}");
    app.insert_resource(DrawnSky(SkyNow::default().all_around(crate::SKY)));
    let hidden = picture_with(&mut app, "sky_disc_hidden", size, camera(), fog());
    assert_eq!(
        texel(&hidden, size, UVec2::new(40, 40)),
        texel(&hidden, size, UVec2::new(5, 5))
    );
}
