//! The shading shared by the terrain and the characters (ADR 0044): `lighting.wesl`, a WESL
//! module every lit material shader imports
//! (`import game_client::shading::lighting::{ShadingLook, shade_lit, with_fog};`), so the
//! ground and the characters are lit alike. Its values are the [`ShadingLook`] uniform, built
//! from [`ShadingSettings`] and bound at [`SHADING_LOOK_BINDING`] in every material
//! (`TerrainExtension::shading`, `CharacterExtension::shading`, `SkinExtension::shading`),
//! written in [`WritesLook`] when the settings change (no rebuild, no new material: the
//! terrain stays one batch).
//!
//! `shade_lit`: the albedo times a fixed brightness per face, the corner's AO and the voxel
//! light (ADR 0042), the sky's part of it times what the hour makes of it
//! ([`frame_light`](super::frame_light), ADR 0080). `with_fog` ends each shader: the fog, of the
//! sky's colour, over the range [`fog`](super::fog) gives the camera; the camera has no
//! tonemapping.

use bevy::{
    asset::embedded_asset, prelude::*, render::render_resource::ShaderType, shader::Shader,
};

use super::{ShadingSettings, finite_clamp};

/// `lighting.wesl`, embedded in the binary like the material shaders. Its import path is
/// `game_client::shading::lighting` (bevy_shader 0.20.1 `Shader::from_wesl`: the embedded
/// path without its extension, `/` turned into `::`).
pub const SHADER: &str = "embedded://game_client/shading/lighting.wesl";

/// Binding of [`ShadingLook`] in every material whose shader calls `shade_lit` (the
/// terrain's and the characters', all checked by tests): clear of the bindings each extension
/// numbers from 100. The `#[uniform(110)]` attributes cannot name it: tests check the shaders
/// against it.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "attributes take a literal; tests read it")
)]
pub const SHADING_LOOK_BINDING: u32 = 110;

/// Largest face brightness and block light factor: multipliers, a sanity bound.
pub const MAX_FACTOR: f32 = 4.0;

/// The values of `shade_lit`, `ShadingLook` in `lighting.wesl` (same fields, same order:
/// checked by a test), every one in range (no NaN).
#[derive(ShaderType, Reflect, Clone, Copy, Debug, PartialEq)]
pub struct ShadingLook {
    pub top: f32,
    pub north_south: f32,
    pub east_west: f32,
    pub bottom: f32,
    pub ao_min: f32,
    pub ao_exponent: f32,
    /// [`ShadingSettings::block_light`].
    pub block_light: f32,
    /// [`ShadingSettings::darkness`].
    pub darkness: f32,
    /// [`ShadingSettings::far_bottom`].
    pub far_bottom: f32,
    /// [`ShadingSettings::hole_light`].
    pub hole_light: f32,
    /// The player's own choice ([`Self::seen_with`]), 0 to 1.
    pub brightness: f32,
}

impl ShadingLook {
    pub fn new(settings: &ShadingSettings) -> Self {
        let face = |value: f32| finite_clamp(value, 0.0, MAX_FACTOR);
        Self {
            top: face(settings.top),
            north_south: face(settings.north_south),
            east_west: face(settings.east_west),
            bottom: face(settings.bottom),
            ao_min: finite_clamp(settings.ao_min, 0.0, 1.0),
            ao_exponent: finite_clamp(settings.ao_exponent, 0.1, 4.0),
            block_light: finite_clamp(settings.block_light, 0.0, MAX_FACTOR),
            darkness: finite_clamp(settings.darkness, 0.0, 1.0),
            far_bottom: finite_clamp(settings.far_bottom, 0.0, 1.0),
            hole_light: finite_clamp(settings.hole_light, 0.0, 1.0),
            brightness: 0.0,
        }
    }

    /// This look at the brightness the player chose, 0 to 1
    /// (`VideoSettings::brightness`): the world's own look stays what its makers chose.
    #[must_use]
    pub fn seen_with(self, brightness: f32) -> Self {
        Self {
            brightness: finite_clamp(brightness, 0.0, 1.0),
            ..self
        }
    }
}

impl Default for ShadingLook {
    /// The default settings' look, until [`WritesLook`] has the current one.
    fn default() -> Self {
        Self::new(&ShadingSettings::default())
    }
}

/// Writes the current [`ShadingLook`] into every lit material (`scene_light::materials`): what builds or
/// changes a material this frame runs before it.
#[derive(SystemSet, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct WritesLook;

/// `frame_light.wesl`, what the lit materials and `lighting.wesl` read at
/// `frame_light::FRAME_LIGHT_BINDING`: a library like `lighting.wesl`.
pub const FRAME_LIGHT_SHADER: &str = "embedded://game_client/shading/frame_light.wesl";

/// Keeps the two libraries loaded: they are only ever imported, never a pipeline's own shader, so
/// nothing else holds a handle to them (Bevy's `load_shader_library!` forgets the handle
/// instead, which the workspace's `mem_forget` lint refuses).
#[derive(Resource, Debug)]
struct ShadingShaderLibrary(
    #[expect(dead_code, reason = "held only to keep the shader libraries loaded")]
    [Handle<Shader>; 2],
);

pub fn plugin(app: &mut App) {
    embedded_asset!(app, "lighting.wesl");
    embedded_asset!(app, "frame_light.wesl");
    let assets = app.world().resource::<AssetServer>();
    let libraries = [SHADER, FRAME_LIGHT_SHADER].map(|path| assets.load(path));
    app.insert_resource(ShadingShaderLibrary(libraries));
}

/// Shader errors only show at runtime: these tests check what the shaders share with Rust as
/// text, like the terrain material's tests.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::shading::shader_struct_fields;

    const SOURCE: &str = include_str!("lighting.wesl");
    const FRAME_LIGHT: &str = include_str!("frame_light.wesl");
    const TERRAIN: &str = include_str!("../terrain/terrain.wesl");
    const CHARACTER: &str = include_str!("../character/character.wesl");
    const SKIN: &str = include_str!("../character/skin.wesl");

    /// `ShadingLook` in the shader has the Rust struct's fields, in the same order and with
    /// the same types, so the uniform layouts agree.
    #[test]
    fn shader_struct_matches_the_rust_one() {
        assert_eq!(
            shader_struct_fields(SOURCE, "ShadingLook"),
            [
                "top: f32,",
                "north_south: f32,",
                "east_west: f32,",
                "bottom: f32,",
                "ao_min: f32,",
                "ao_exponent: f32,",
                "block_light: f32,",
                "darkness: f32,",
                "far_bottom: f32,",
                "hole_light: f32,",
                "brightness: f32,",
            ]
        );
        assert_eq!(ShadingLook::min_size().get(), 44);
    }

    /// Every lit material shader imports the module, binds the uniform at
    /// [`SHADING_LOOK_BINDING`] and the frame light at `FRAME_LIGHT_BINDING`, and lights through
    /// `shade_lit`, never Bevy's `apply_pbr_lighting` nor a cast shadow, then ends with
    /// `with_fog`, the last thing done to its colour.
    #[test]
    fn every_material_lights_through_the_shared_function() {
        let binding =
            format!("@binding({SHADING_LOOK_BINDING})\nvar<uniform> shading_look: ShadingLook;");
        let frame = |held: &str| {
            let at = crate::shading::frame_light::FRAME_LIGHT_BINDING;
            format!("@binding({at})\nvar<storage, read> {held};")
        };
        // The terrain is told nothing of the tints.
        let terrain = ("frame_light: FrameLight", "FrameLight");
        let character = ("frame: TintedFrame", "{TintedFrame, with_tint}");
        for (name, source, (held, imported)) in [
            ("terrain.wesl", TERRAIN, terrain),
            ("character.wesl", CHARACTER, character),
            ("skin.wesl", SKIN, character),
        ] {
            let frame = frame(held);
            let import = format!("import game_client::shading::frame_light::{imported};");
            let source = source.replace("\r\n", "\n");
            for part in [
                import.as_str(),
                "import game_client::shading::lighting::{ShadingLook, shade_lit, with_fog};",
                binding.as_str(),
                frame.as_str(),
                "shade_lit(pbr_input, ",
                "shading_look, frame_light);",
                "out.color = with_fog(pbr_input, out.color, frame_light);",
            ] {
                assert!(source.contains(part), "{name} must contain `{part}`");
            }
            // Bevy's fog has one colour, whatever the direction: land would stand out on the sky.
            for forbidden in [
                "apply_pbr_lighting(",
                "fetch_directional_shadow(",
                "main_pass_post_lighting_processing(",
            ] {
                assert!(
                    !source.contains(forbidden),
                    "{name} must not call `{forbidden}`"
                );
            }
        }
        assert!(!SOURCE.contains("fetch_directional_shadow("));
        // The import path is the embedded path (bevy_shader 0.20.1 `Shader::from_wesl`).
        for (shader, module) in [
            (SHADER, "game_client::shading::lighting"),
            (FRAME_LIGHT_SHADER, "game_client::shading::frame_light"),
        ] {
            let path = shader.strip_prefix("embedded://").unwrap();
            let path = path.strip_suffix(".wesl").unwrap().replace('/', "::");
            assert_eq!(path, module);
        }
        // Libraries: an entry point would need a pipeline of its own.
        for source in [SOURCE, FRAME_LIGHT] {
            assert!(!source.contains("@fragment") && !source.contains("@vertex"));
        }
    }

    /// `light_curve` on the CPU, of a level 0 to 15.
    fn curve(level: u8) -> f32 {
        let level = f32::from(level) / 15.0;
        level / (4.0 - 3.0 * level)
    }

    /// The brightness of `shade_lit`, on the CPU (the lines the test reads are the shader's), a
    /// channel of a surface: `sky` and `block` are its levels, 0 to 15, `sky_light` what the
    /// hour makes of the sky's.
    fn brightness(sky: u8, block: u8, sky_light: f32, look: &ShadingLook) -> f32 {
        (curve(sky) * sky_light)
            .max(curve(block) * look.block_light)
            .max(look.darkness)
    }

    /// Full day is the light of before the sky had an hour, bit for bit, at every pair of levels.
    /// At night a lamp gives as much as by day, a surface no light reaches keeps the least, and
    /// what the sky lights goes down with it, never below that least.
    #[test]
    fn the_hour_dims_the_sky_alone() {
        for line in [
            "return clamped / (vec4<f32>(4.0) - 3.0 * clamped);",
            "let sky = curve.a * frame.sky_light.rgb;",
            "let light_there = max(max(sky, curve.rgb * look.block_light), vec3<f32>(look.darkness));",
            "return brightened(light_there, look);",
        ] {
            assert!(SOURCE.contains(line), "lighting.wesl lost `{line}`");
        }
        let look = ShadingLook::default();
        for (sky, block) in (0..=15).flat_map(|sky| (0..=15).map(move |block| (sky, block))) {
            let before = curve(sky)
                .max(look.darkness)
                .max(curve(block) * look.block_light);
            assert_eq!(brightness(sky, block, 1.0, &look), before, "{sky} {block}");
            let night = brightness(sky, block, 0.12, &look);
            assert!(look.darkness <= night && night <= before, "{sky} {block}");
        }
        assert_eq!(brightness(15, 15, 0.12, &look), 1.0, "a lamp at night");
        assert_eq!(brightness(0, 0, 0.12, &look), look.darkness, "a cave");
        assert_eq!(brightness(15, 0, 0.12, &look), 0.12, "a field at night");
    }

    /// The shader weights the face brightnesses by the normal's squared components: a voxel
    /// face takes exactly its own value (the line the test reads is the shader's).
    #[test]
    fn faces_take_their_own_brightness() {
        for line in [
            "let vertical = select(look.bottom, look.top, n.y > 0.0);",
            "return w.x * look.east_west + w.y * vertical + w.z * look.north_south;",
        ] {
            assert!(SOURCE.contains(line), "lighting.wesl lost `{line}`");
        }
        // The same rule on the CPU, for the six faces and a slanted normal.
        let look = ShadingLook::default();
        let face = |n: Vec3| {
            let n = n.normalize();
            let w = n * n;
            let vertical = if n.y > 0.0 { look.top } else { look.bottom };
            w.x * look.east_west + w.y * vertical + w.z * look.north_south
        };
        assert_eq!(face(Vec3::Y), 1.0);
        assert_eq!(face(Vec3::NEG_Y), 0.5);
        assert_eq!(face(Vec3::Z), 0.8);
        assert_eq!(face(Vec3::NEG_Z), 0.8);
        assert_eq!(face(Vec3::X), 0.6);
        assert_eq!(face(Vec3::NEG_X), 0.6);
        let slanted = face(Vec3::new(1.0, 1.0, 0.0));
        assert!(
            (slanted - 0.8).abs() < 1e-6,
            "half top, half east: {slanted}"
        );
    }

    /// `brightened` on the CPU.
    fn brightened(light: f32, look: &ShadingLook) -> f32 {
        let missing = 1.0 - light.clamp(0.0, 1.0);
        let lifted = (1.0 - missing * missing * missing * missing).max(light);
        light * (1.0 - look.brightness) + lifted * look.brightness
    }

    /// The player's brightness changes nothing at 0, bit for bit; above, it lifts what is dark
    /// more than what is lit, leaves full light alone, and keeps the order of the levels, so that
    /// a shade stays a shade.
    #[test]
    fn the_players_brightness_lifts_the_dark_alone() {
        for line in [
            "let missing = vec3<f32>(1.0) - clamp(light, vec3<f32>(0.0), vec3<f32>(1.0));",
            "let lifted = max(vec3<f32>(1.0) - missing * missing * missing * missing, light);",
            "return light * (1.0 - look.brightness) + lifted * look.brightness;",
        ] {
            assert!(SOURCE.contains(line), "lighting.wesl lost `{line}`");
        }
        let world = ShadingLook::default();
        assert_eq!(world, world.seen_with(0.0));
        assert_eq!(world, world.seen_with(f32::NAN));
        assert_eq!(world.seen_with(7.0).brightness, 1.0);
        let levels: Vec<f32> = (0..=15)
            .map(|sky| brightness(sky, 0, 1.0, &world))
            .collect();
        for &light in &levels {
            assert_eq!(brightened(light, &world), light);
        }
        for look in [world.seen_with(0.5), world.seen_with(1.0)] {
            let seen: Vec<f32> = levels.iter().map(|&l| brightened(l, &look)).collect();
            assert!(seen.is_sorted() && seen.iter().all(|&light| light <= 1.0));
            assert!(seen.iter().zip(&levels).all(|(seen, light)| seen >= light));
            assert!(seen[0] > 1.5 * levels[0], "a cave is lifted");
            assert_eq!(seen[15], 1.0, "full day stays");
            // A block's light may be stronger than the day's: never dimmed.
            assert_eq!(brightened(2.0, &look), 2.0);
        }
    }

    #[test]
    fn the_look_is_always_safe() {
        let bad = ShadingSettings {
            top: f32::NAN,
            north_south: -1.0,
            east_west: 99.0,
            ao_min: f32::NAN,
            ao_exponent: 0.0,
            block_light: f32::INFINITY,
            darkness: 2.0,
            far_bottom: f32::NAN,
            hole_light: 7.0,
            ..ShadingSettings::default()
        };
        let look = ShadingLook::new(&bad);
        assert_eq!(look.top, 0.0);
        assert_eq!(look.north_south, 0.0);
        assert_eq!(look.east_west, MAX_FACTOR);
        assert_eq!(look.ao_min, 0.0);
        assert_eq!(look.ao_exponent, 0.1);
        assert_eq!(look.block_light, MAX_FACTOR);
        assert_eq!(look.darkness, 1.0);
        assert_eq!(look.far_bottom, 0.0);
        assert_eq!(look.hole_light, 1.0);
    }
}
