//! What every lit pixel of a frame shares (ADR 0080): the held light ([`HeldLight`]), the sky's
//! light and its colours ([`DrawnSky`]), in one small storage buffer ([`FrameLightBuffer`]) that
//! every lit material binds at [`FRAME_LIGHT_BINDING`]. It is written in place when something in it
//! changes ([`write_frame_light`]): the same size, so Bevy writes the GPU buffer it has, the
//! materials and their bind groups stay as they are, and no entity is specialized again. The
//! hour goes here and never in [`ShadingLook`](super::ShadingLook), which belongs to each
//! material.
//!
//! The colour of the sky is a function of the direction looked at, `sky_colour` in
//! `frame_light.wesl`: the sky's triangle calls it, and so does the fog (`with_fog` in
//! `lighting.wesl`), so that what the fog hides wholly is not seen against the sky.
//!
//! One buffer for all of it, not one each: a shader stage may read only eight storage buffers,
//! Bevy's among them. After it, the colours laid over characters ([`Tints`]), which only what draws
//! them reads: the terrain, that takes the rest whole at each pixel, is told nothing of them.

use bevy::asset::AssetEventSystems;
use bevy::prelude::*;
use bevy::render::storage::ShaderBuffer;

use super::finite_clamp;
use super::fog::fit_fog;
use super::held_light::{HeldLight, follow_held_light};
use super::sky::{DrawnSky, SkyNow};
use super::tints::{TINTS, Tints};

/// The binding of the buffer in every lit material (after `ShadingLook`'s 110). The
/// `#[storage(111)]` attributes cannot name it: tests check the shaders against it.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "attributes take a literal; tests read it")
)]
pub const FRAME_LIGHT_BINDING: u32 = 111;

/// The length of what every lit material reads, in `vec4<f32>`.
const VECTORS: usize = 7;
/// The buffer's.
const LENGTH: usize = VECTORS + TINTS;

/// `FrameLight` in `frame_light.wesl`, every value of the sky's in range (no NaN).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrameLight {
    pub held: HeldLight,
    /// The light of an open sky: its level times its tint, linear, each channel 0 to 1.
    pub sky_light: Vec3,
    /// The sky's colours, in Oklab.
    pub zenith: Vec3,
    pub horizon: Vec3,
    pub lit: Vec3,
    /// The lit side: the x and z of a horizontal unit vector.
    pub side: Vec2,
    /// One over the height where the zenith's colour is reached, in radians.
    pub steepness: f32,
}

/// `color` in Oklab, each linear channel within 0 to 1 first.
fn oklab(color: Color) -> Vec3 {
    let linear = color.to_linear();
    let channel = |value: f32| finite_clamp(value, 0.0, 1.0);
    let lab = Oklaba::from(LinearRgba::rgb(
        channel(linear.red),
        channel(linear.green),
        channel(linear.blue),
    ));
    Vec3::new(lab.lightness, lab.a, lab.b)
}

impl FrameLight {
    #[must_use]
    pub fn new(held: HeldLight, sky: &SkyNow) -> Self {
        let level = finite_clamp(sky.level, 0.0, 1.0);
        let tint = sky.tint.to_linear();
        let channel = |tint: f32| level * finite_clamp(tint, 0.0, 1.0);
        let yaw = if sky.lit_yaw.is_finite() {
            sky.lit_yaw.rem_euclid(360.0).to_radians()
        } else {
            0.0
        };
        Self {
            held,
            sky_light: Vec3::new(channel(tint.red), channel(tint.green), channel(tint.blue)),
            zenith: oklab(sky.zenith),
            horizon: oklab(sky.horizon),
            lit: oklab(sky.lit),
            side: Vec2::new(-yaw.sin(), -yaw.cos()),
            steepness: finite_clamp(sky.horizon_degrees, 5.0, 90.0)
                .to_radians()
                .recip(),
        }
    }

    /// The start of the buffer.
    fn data(self) -> [[f32; 4]; VECTORS] {
        let [color, origin] = self.held.data();
        let [x, z] = self.side.to_array();
        [
            color,
            origin,
            self.sky_light.extend(0.0).to_array(),
            self.zenith.extend(0.0).to_array(),
            self.horizon.extend(0.0).to_array(),
            self.lit.extend(0.0).to_array(),
            [x, z, self.steepness, 0.0],
        ]
    }
}

/// The buffer's contents: `TintedFrame` in `frame_light.wesl`.
fn contents(light: FrameLight, tints: &Tints) -> [[f32; 4]; LENGTH] {
    let mut all = [[0.0; 4]; LENGTH];
    let (shared, colours) = all.split_at_mut(VECTORS);
    shared.copy_from_slice(&light.data());
    colours.copy_from_slice(&tints.data());
    all
}

/// The handle of the buffer, made by [`plugin`] when the app renders (headless apps have no
/// `Assets<ShaderBuffer>`, and no material either).
#[derive(Resource, Clone, Debug)]
pub struct FrameLightBuffer(pub Handle<ShaderBuffer>);

/// The buffer's handle for a new material. Without the buffer (an app that renders always has
/// it), a default handle: the material then waits for an asset that never comes, logged.
#[must_use]
pub fn frame_light_buffer(buffer: Option<&FrameLightBuffer>) -> Handle<ShaderBuffer> {
    buffer.map_or_else(
        || {
            error!("no frame light buffer: the terrain and characters cannot be drawn");
            Handle::default()
        },
        |buffer| buffer.0.clone(),
    )
}

pub fn plugin(app: &mut App) {
    app.init_resource::<HeldLight>()
        .init_resource::<SkyNow>()
        .init_resource::<DrawnSky>()
        .init_resource::<Tints>();
    let first = FrameLight::new(HeldLight::default(), &SkyNow::default());
    let handle = app
        .world_mut()
        .get_resource_mut::<Assets<ShaderBuffer>>()
        .map(|mut buffers| {
            buffers.add(ShaderBuffer::from(
                contents(first, &Tints::default()).to_vec(),
            ))
        });
    if let Some(handle) = handle {
        app.insert_resource(FrameLightBuffer(handle));
    }
    // This frame's values, uploaded this frame: the renderer is told of a changed buffer by the
    // asset events.
    app.add_systems(
        PostUpdate,
        write_frame_light
            .after(follow_held_light)
            .after(fit_fog)
            .before(AssetEventSystems),
    );
}

/// Writes what the frame shares into the buffer when it changed.
pub fn write_frame_light(
    buffer: Option<Res<'_, FrameLightBuffer>>,
    buffers: Option<ResMut<'_, Assets<ShaderBuffer>>>,
    held: Res<'_, HeldLight>,
    sky: Res<'_, DrawnSky>,
    tints: Res<'_, Tints>,
) {
    let (Some(buffer), Some(mut buffers)) = (buffer, buffers) else {
        return;
    };
    let data = contents(FrameLight::new(*held, &sky.0), &tints);
    write_in_place(&mut buffers, &buffer.0, &data);
}

/// Writes `data` in a buffer of the same length, if it is not what it holds.
pub(super) fn write_in_place(
    buffers: &mut Assets<ShaderBuffer>,
    buffer: &Handle<ShaderBuffer>,
    data: &[[f32; 4]],
) {
    let unchanged = buffers
        .get(buffer)
        .and_then(|written| written.cast_slice::<[f32; 4]>())
        .is_some_and(|written| written == data);
    if unchanged {
        return;
    }
    if let Some(mut written) = buffers.get_mut(buffer)
        && let Some(slots) = written.cast_slice_mut::<[f32; 4]>()
        && slots.len() == data.len()
    {
        slots.copy_from_slice(data);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shading::tints::Tinted;

    const SOURCE: &str = include_str!("frame_light.wesl");

    fn lamp() -> HeldLight {
        HeldLight {
            color: Vec4::new(1.0, 0.8, 0.5, 0.0),
            origin: Vec4::new(1.0, 2.0, 3.0, 0.0),
        }
    }

    /// `FrameLight` in the shader is [`FrameLight::data`]'s layout: the held light's two
    /// `vec4<f32>`, then the sky's.
    #[test]
    fn the_shader_struct_is_the_buffers_layout() {
        assert_eq!(
            crate::shading::shader_struct_fields(SOURCE, "HeldLight"),
            ["color: vec4<f32>,", "origin: vec4<f32>,"]
        );
        assert_eq!(
            crate::shading::shader_struct_fields(SOURCE, "FrameLight"),
            [
                "held: HeldLight,",
                "sky_light: vec4<f32>,",
                "zenith: vec4<f32>,",
                "horizon: vec4<f32>,",
                "lit: vec4<f32>,",
                "side: vec4<f32>,",
            ]
        );
        assert_eq!(
            crate::shading::shader_struct_fields(SOURCE, "TintedFrame"),
            [
                "light: FrameLight,".to_owned(),
                format!("tints: array<vec4<f32>, {TINTS}>,"),
            ]
        );
        let light = FrameLight {
            held: lamp(),
            sky_light: Vec3::new(0.5, 0.25, 0.125),
            zenith: Vec3::splat(3.0),
            horizon: Vec3::splat(4.0),
            lit: Vec3::splat(5.0),
            side: Vec2::new(6.0, 7.0),
            steepness: 8.0,
        };
        assert_eq!(
            light.data(),
            [
                [1.0, 0.8, 0.5, 0.0],
                [1.0, 2.0, 3.0, 0.0],
                [0.5, 0.25, 0.125, 0.0],
                [3.0, 3.0, 3.0, 0.0],
                [4.0, 4.0, 4.0, 0.0],
                [5.0, 5.0, 5.0, 0.0],
                [6.0, 7.0, 8.0, 0.0],
            ]
        );
    }

    /// The sky's light is its level times its tint, and the lit side is a direction of the world:
    /// north is -Z, west -X, east +X.
    #[test]
    fn a_sky_becomes_the_values_the_shaders_read() {
        let sky = SkyNow {
            level: 0.5,
            tint: Color::linear_rgb(1.0, 0.5, 0.25),
            horizon_degrees: 90.0,
            ..SkyNow::default()
        };
        let light = FrameLight::new(lamp(), &sky);
        assert_eq!(light.held, lamp());
        assert_eq!(light.sky_light, Vec3::new(0.5, 0.25, 0.125));
        assert!((light.steepness - std::f32::consts::FRAC_2_PI).abs() < 1e-6);
        for (lit_yaw, side) in [
            (0.0, Vec2::NEG_Y),
            (90.0, Vec2::NEG_X),
            (270.0, Vec2::X),
            (-90.0, Vec2::X),
            (f32::NAN, Vec2::NEG_Y),
        ] {
            let sky = SkyNow {
                lit_yaw,
                ..SkyNow::default()
            };
            let found = FrameLight::new(lamp(), &sky).side;
            assert!((found - side).length() < 1e-5, "{lit_yaw}: {found}");
        }
    }

    /// `sky_colour` on the CPU, in Oklab (the lines the test reads are the shader's).
    fn sky_colour(direction: Vec3, light: &FrameLight) -> Vec3 {
        let smoothstep = |low: f32, high: f32, value: f32| {
            let t = ((value - low) / (high - low)).clamp(0.0, 1.0);
            t * t * (3.0 - 2.0 * t)
        };
        let beside = Vec2::new(direction.x, direction.z).dot(light.side);
        let height = (direction.y.clamp(-1.0, 1.0).asin() * light.steepness).clamp(0.0, 1.0);
        let up = 1.0 - (1.0 - height) * (1.0 - height);
        let low = light.horizon.lerp(light.lit, smoothstep(-0.2, 1.0, beside));
        low.lerp(light.zenith, up)
    }

    /// Each colour is where a pack's author puts it: the zenith's from its height up, the lit one
    /// at the horizon of its side, the horizon's on the other side and under one's feet. The sky
    /// nothing has set is one colour all around, the client's constant.
    #[test]
    fn the_colours_of_the_sky_are_where_they_are_said_to_be() {
        for line in [
            "let towards = smoothstep(-0.2, 1.0, dot(direction.xz, frame.side.xy));",
            "let height = clamp(asin(clamp(direction.y, -1.0, 1.0)) * frame.side.z, 0.0, 1.0);",
            "let up = 1.0 - (1.0 - height) * (1.0 - height);",
            "let low = mix(frame.horizon.xyz, frame.lit.xyz, towards);",
            "return oklab_to_linear_rgb(mix(low, frame.zenith.xyz, up));",
        ] {
            assert!(SOURCE.contains(line), "frame_light.wesl lost `{line}`");
        }
        let sky = SkyNow {
            zenith: Color::srgb_u8(0x4c, 0x5c, 0xae),
            horizon: Color::srgb_u8(0xa5, 0x8f, 0xc0),
            lit: Color::srgb_u8(0xff, 0x9c, 0x6e),
            lit_yaw: 90.0,
            horizon_degrees: 30.0,
            ..SkyNow::default()
        };
        let light = FrameLight::new(HeldLight::default(), &sky);
        let raised = |degrees: f32| {
            let angle = degrees.to_radians();
            Vec3::new(angle.cos(), angle.sin(), 0.0)
        };
        for (direction, expected) in [
            (Vec3::Y, light.zenith),
            (raised(30.1), light.zenith),
            (Vec3::X, light.horizon),
            (raised(-60.0), light.horizon),
            (Vec3::NEG_X, light.lit),
        ] {
            let found = sky_colour(direction, &light);
            let far = (found - expected).length();
            assert!(far < 1e-4, "{direction}: {found} for {expected}");
        }

        let plain = FrameLight::new(HeldLight::default(), &SkyNow::default());
        let constant = crate::SKY.to_linear();
        for direction in [Vec3::Y, Vec3::X, Vec3::NEG_X, raised(20.0), Vec3::NEG_Y] {
            let lab = sky_colour(direction, &plain);
            let drawn = LinearRgba::from(Oklaba::new(lab.x, lab.y, lab.z, 1.0));
            for (drawn, constant) in [
                (drawn.red, constant.red),
                (drawn.green, constant.green),
                (drawn.blue, constant.blue),
            ] {
                assert!((drawn - constant).abs() < 1e-4, "{direction}: {drawn}");
            }
        }
    }

    /// The sky nothing has set is exactly 1 in each channel, which `shade_lit` multiplies by:
    /// the picture of before there was an hour, bit for bit.
    #[test]
    fn the_default_sky_changes_nothing() {
        let light = FrameLight::new(HeldLight::default(), &SkyNow::default());
        assert_eq!(light.sky_light, Vec3::ONE);
    }

    #[test]
    fn the_light_is_always_safe() {
        for (level, expected) in [
            (f32::NAN, 0.0),
            (f32::INFINITY, 1.0),
            (-1.0, 0.0),
            (7.0, 1.0),
        ] {
            let sky = SkyNow {
                level,
                ..SkyNow::default()
            };
            let light = FrameLight::new(HeldLight::default(), &sky).sky_light;
            assert_eq!(light, Vec3::splat(expected), "{level}");
        }
        let bad = Color::linear_rgb(f32::NAN, -2.0, 9.0);
        let sky = SkyNow {
            tint: bad,
            lit_yaw: f32::INFINITY,
            horizon_degrees: f32::NAN,
            ..SkyNow::default().all_around(bad)
        };
        let light = FrameLight::new(HeldLight::default(), &sky);
        assert_eq!(light.sky_light, Vec3::new(0.0, 0.0, 1.0));
        for value in light.data().into_iter().flatten() {
            assert!(value.is_finite(), "{light:?}");
        }
    }

    /// The buffer takes the held light and the sky's in the frame they change, each without
    /// losing the other, and keeps its size (a new size would make Bevy build a new GPU buffer
    /// and the materials' bind groups again). A frame where nothing changes tells the renderer
    /// nothing.
    #[test]
    fn the_buffer_is_written_in_place_and_only_when_something_changes() {
        #[derive(Resource, Default)]
        struct Told(usize);
        fn count(
            mut events: MessageReader<'_, '_, AssetEvent<ShaderBuffer>>,
            mut told: ResMut<'_, Told>,
        ) {
            let changed =
                |event: &&AssetEvent<ShaderBuffer>| matches!(event, AssetEvent::Modified { .. });
            told.0 += events.read().filter(changed).count();
        }
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default()))
            .init_asset::<ShaderBuffer>()
            .init_resource::<Told>()
            .add_systems(Last, count);
        plugin(&mut app);
        let handle = app.world().resource::<FrameLightBuffer>().0.clone();
        let written = |app: &App| -> (u64, Vec<[f32; 4]>) {
            let buffers = app.world().resource::<Assets<ShaderBuffer>>();
            let buffer = buffers.get(&handle).unwrap();
            let slots = buffer.cast_slice::<[f32; 4]>().unwrap().to_vec();
            (buffer.buffer_size(), slots)
        };
        let expect = |app: &App, held: HeldLight, sky: &SkyNow| {
            let tints = app.world().resource::<Tints>();
            let data = contents(FrameLight::new(held, sky), tints).to_vec();
            assert_eq!(written(app), (16 * LENGTH as u64, data));
        };
        app.update();
        app.update();
        expect(&app, HeldLight::default(), &SkyNow::default());
        assert_eq!(app.world().resource::<Told>().0, 0);

        app.insert_resource(lamp());
        app.update();
        expect(&app, lamp(), &SkyNow::default());
        assert_eq!(app.world().resource::<Told>().0, 1);

        let night = SkyNow {
            level: 0.2,
            tint: Color::srgb_u8(0xa9, 0xbb, 0xff),
            zenith: Color::srgb_u8(0x0a, 0x10, 0x24),
            ..SkyNow::default()
        };
        app.insert_resource(DrawnSky(night));
        app.update();
        expect(&app, lamp(), &night);
        assert_eq!(app.world().resource::<Told>().0, 2);

        app.update();
        assert_eq!(app.world().resource::<Told>().0, 2, "nothing changed");

        let tint = Tinted::new(Vec3::X, 0.5);
        app.world_mut().resource_mut::<Tints>().hold(&[tint]);
        app.update();
        expect(&app, lamp(), &night);
        let first = written(&app).1[VECTORS + 1];
        assert_eq!(first, [1.0, 0.0, 0.0, 128.0 / 255.0]);
        assert_eq!(app.world().resource::<Told>().0, 3);
    }
}
