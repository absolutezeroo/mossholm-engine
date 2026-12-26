//! What every lit pixel of a frame shares (ADR 0080): the held light ([`HeldLight`]) and the
//! sky's ([`SkyNow`]), in one small storage buffer ([`FrameLightBuffer`]) that every lit
//! material binds at [`FRAME_LIGHT_BINDING`]. It is written in place when something in it
//! changes ([`write_frame_light`]): the same size, so Bevy writes the GPU buffer it has, the
//! materials and their bind groups stay as they are, and no entity is specialized again. The
//! hour goes here and never in [`ShadingLook`](super::ShadingLook), which belongs to each
//! material.
//!
//! One buffer for all of it, not one each: a shader stage may read only eight storage buffers,
//! Bevy's among them.

use bevy::asset::AssetEventSystems;
use bevy::prelude::*;
use bevy::render::storage::ShaderBuffer;

use super::finite_clamp;
use super::held_light::{HeldLight, follow_held_light};
use super::sky::SkyNow;

/// The binding of the buffer in every lit material (after `ShadingLook`'s 110). The
/// `#[storage(111)]` attributes cannot name it: tests check the shaders against it.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "attributes take a literal; tests read it")
)]
pub const FRAME_LIGHT_BINDING: u32 = 111;

/// The buffer's length, in `vec4<f32>`.
const VECTORS: usize = 3;

/// `FrameLight` in `frame_light.wesl`, every value of the sky's in range (no NaN).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrameLight {
    pub held: HeldLight,
    /// The light of an open sky: its level times its tint, linear, each channel 0 to 1.
    pub sky_light: Vec3,
}

impl FrameLight {
    #[must_use]
    pub fn new(held: HeldLight, sky: &SkyNow) -> Self {
        let level = finite_clamp(sky.level, 0.0, 1.0);
        let tint = sky.tint.to_linear();
        let channel = |tint: f32| level * finite_clamp(tint, 0.0, 1.0);
        Self {
            held,
            sky_light: Vec3::new(channel(tint.red), channel(tint.green), channel(tint.blue)),
        }
    }

    /// The buffer's contents.
    fn data(self) -> [[f32; 4]; VECTORS] {
        let [color, origin] = self.held.data();
        [color, origin, self.sky_light.extend(0.0).to_array()]
    }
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
    app.init_resource::<HeldLight>().init_resource::<SkyNow>();
    let first = FrameLight::new(HeldLight::default(), &SkyNow::default());
    let handle = app
        .world_mut()
        .get_resource_mut::<Assets<ShaderBuffer>>()
        .map(|mut buffers| buffers.add(ShaderBuffer::from(first.data().to_vec())));
    if let Some(handle) = handle {
        app.insert_resource(FrameLightBuffer(handle));
    }
    // This frame's values, uploaded this frame: the renderer is told of a changed buffer by the
    // asset events.
    app.add_systems(
        PostUpdate,
        write_frame_light
            .after(follow_held_light)
            .before(AssetEventSystems),
    );
}

/// Writes what the frame shares into the buffer when it changed.
pub fn write_frame_light(
    buffer: Option<Res<'_, FrameLightBuffer>>,
    buffers: Option<ResMut<'_, Assets<ShaderBuffer>>>,
    held: Res<'_, HeldLight>,
    sky: Res<'_, SkyNow>,
) {
    let (Some(buffer), Some(mut buffers)) = (buffer, buffers) else {
        return;
    };
    let data = FrameLight::new(*held, &sky).data();
    let unchanged = buffers
        .get(&buffer.0)
        .and_then(|written| written.cast_slice::<[f32; 4]>())
        .is_some_and(|written| written == data.as_slice());
    if unchanged {
        return;
    }
    if let Some(mut written) = buffers.get_mut(&buffer.0)
        && let Some(slots) = written.cast_slice_mut::<[f32; 4]>()
        && slots.len() == data.len()
    {
        slots.copy_from_slice(&data);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
            ["held: HeldLight,", "sky_light: vec4<f32>,"]
        );
        let night = SkyNow {
            level: 0.5,
            tint: Color::linear_rgb(1.0, 0.5, 0.25),
        };
        assert_eq!(
            FrameLight::new(lamp(), &night).data(),
            [
                [1.0, 0.8, 0.5, 0.0],
                [1.0, 2.0, 3.0, 0.0],
                [0.5, 0.25, 0.125, 0.0],
            ]
        );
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
                tint: Color::WHITE,
            };
            let light = FrameLight::new(HeldLight::default(), &sky).sky_light;
            assert_eq!(light, Vec3::splat(expected), "{level}");
        }
        let sky = SkyNow {
            level: 1.0,
            tint: Color::linear_rgb(f32::NAN, -2.0, 9.0),
        };
        let light = FrameLight::new(HeldLight::default(), &sky).sky_light;
        assert_eq!(light, Vec3::new(0.0, 0.0, 1.0));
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
            let data = FrameLight::new(held, sky).data().to_vec();
            assert_eq!(written(app), (16 * VECTORS as u64, data));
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
        };
        app.insert_resource(night);
        app.update();
        expect(&app, lamp(), &night);
        assert_eq!(app.world().resource::<Told>().0, 2);

        app.update();
        assert_eq!(app.world().resource::<Told>().0, 2, "nothing changed");
    }
}
