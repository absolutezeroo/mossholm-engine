//! The cartoon look (step P7 of `reports/Rendering performance.md`, skill `toon-rendering`).
//! The owner picked it on 2026-12-09 from screenshots of four look-dev presets (soft bands,
//! with thin outlines on; `cel_hard`'s lines were too busy on sand): its values are the
//! [`Default`] of [`ToonSettings`], and the other presets and Bevy's PBR reference are gone
//! (2026-12-20), so there is one look to keep right.
//!
//! - [`lighting`]: the toon lighting function shared by the terrain and character shaders
//!   (`lighting.wesl`, one WESL module both import), fed by the [`ToonLook`]
//!   uniform built from [`ToonSettings`];
//! - [`outline`]: terrain (and character) outlines as a depth and normal post-process on the
//!   player's camera ([`ToonView`]), toggled with F3+O; the camera gets `DepthPrepass` and
//!   `NormalPrepass` only while they are on;
//! - [`fog`]: the distance fog fitted to the view distance the server grants.
//!
//! Characters are lit by the same function through their own material, one per source
//! glTF material and shared by every player (`crate::character::material`, the pipeline of
//! `reports/Optimized modular voxel characters.md`); they keep the outlines.
//! Windowed app only ([`build_app`](crate::build_app)).
//!
//! Brightness reference: with the sun of `build_app` (8000 lx, direction (-0.4, -1, -0.6)) a
//! voxel face gets N·L = 0.80 on the top, 0.48 on +Z, 0.32 on +X and 0 on the three others;
//! a `light_tint` of about 0.8 keeps a lit top face as bright as Bevy's PBR gives it.

pub mod fog;
pub mod held_light;
pub mod lighting;
pub mod outline;

use bevy::prelude::*;

pub use lighting::ToonLook;
pub use outline::ToonView;

/// The toon tunables (INV-22). [`Default`] is the owner's look; the `toon` section of the
/// client's `client.ron` (`crate::settings`) only turns the outlines on or off (the values
/// stay code values: art direction, not a player setting). Out-of-range values are clamped
/// where they are used ([`ToonLook::new`], [`outline::OutlineUniform::new`]): a typo never yields a NaN
/// or a division by zero on the GPU. Light thresholds are on the scale of N·L × shadow (0 =
/// facing away or in a cast shadow, 1 = facing the sun).
#[derive(Resource, Clone, Debug, PartialEq)]
pub struct ToonSettings {
    /// Light levels from shadow to full light, 2 to [`lighting::MAX_BANDS`].
    pub bands: u32,
    /// Width of the blend at a band edge, as a fraction of a band: near 0 hard cel edges,
    /// 1 a smooth ramp (0.01 to 1).
    pub band_softness: f32,
    /// Light amount at or below which a surface is in the shadow band.
    pub shadow_threshold: f32,
    /// Light amount at or above which a surface is in the full-light band; the bands split
    /// the range between the two thresholds evenly.
    pub light_threshold: f32,
    /// Multiplies the ambient light in the shadow band: cool (blue, purple), never black.
    pub shadow_tint: Color,
    /// Saturation of the albedo in the shadow band: 1 unchanged, above 1 richer shadows.
    pub shadow_saturation: f32,
    /// Multiplies the sun's light (warm light, and its brightness: 1 is the sun as Bevy's PBR
    /// gives it on a surface facing it).
    pub light_tint: Color,
    /// Rim light on the lit side, as a fraction of the sun's light (0 for none).
    pub rim_strength: f32,
    /// How far the rim reaches from the silhouette: 1 - N·V above `1 - rim_width` (0.01 to 1).
    pub rim_width: f32,
    /// Light factor of a fully occluded voxel corner (AO level 0); 1 at an open corner.
    pub ao_min: f32,
    /// Curve of the AO levels between the two: 1 linear, below 1 softer (corners stay
    /// lighter), above 1 harder.
    pub ao_exponent: f32,
    /// Brightness of a surface at full block light (level 15), as a factor of its albedo
    /// (ADR 0042): a torch-lit wall at 1 is about as bright as the shadow side of a day
    /// (0 to 4).
    pub block_light: f32,
    /// Light factor left where neither the sky nor a block lights a surface (ADR 0042): a
    /// cave far from any opening is this dark, never black (0 to 1).
    pub darkness: f32,
    pub outline: OutlineSettings,
}

/// The outline post-process (F3+O and `client.ron`'s `toon.outlines` toggle `enabled`).
#[derive(Clone, Debug, PartialEq)]
pub struct OutlineSettings {
    pub enabled: bool,
    /// Line width in pixels, 1 to [`outline::MAX_THICKNESS`].
    pub thickness: u32,
    /// Line colour; its alpha is the line's opacity.
    pub color: Color,
    /// A pixel is on a silhouette when the background next to it is at least this much
    /// farther, relative to its own distance (0.1 = 10 % farther).
    pub depth_threshold: f32,
    /// A crease is drawn where the normals of neighbouring pixels have a dot product below
    /// this (a cosine: 0.5 = 60 degrees apart; every voxel edge is 90).
    pub normal_threshold: f32,
    /// Distance from the camera, in blocks, where lines start to fade, and where they are
    /// gone (keep it inside the fog).
    pub fade_start: f32,
    pub fade_end: f32,
}

impl Default for ToonSettings {
    /// The owner's pick of 2026-12-09: three soft bands, warm light, cool tinted shadows, a
    /// light rim, thin outlines on.
    fn default() -> Self {
        Self {
            bands: 3,
            band_softness: 0.3,
            shadow_threshold: 0.05,
            light_threshold: 0.7,
            shadow_tint: Color::linear_rgb(0.72, 0.78, 1.0),
            shadow_saturation: 1.1,
            light_tint: Color::linear_rgb(0.85, 0.8, 0.7),
            rim_strength: 0.15,
            rim_width: 0.3,
            ao_min: 0.65,
            ao_exponent: 0.75,
            block_light: 1.0,
            darkness: 0.04,
            outline: OutlineSettings {
                enabled: true,
                thickness: 1,
                color: Color::linear_rgba(0.03, 0.03, 0.06, 0.85),
                depth_threshold: 0.08,
                normal_threshold: 0.5,
                fade_start: 48.0,
                fade_end: 160.0,
            },
        }
    }
}

/// `value` within `min..=max`, NaN as `min` (`f32::clamp` keeps a NaN, and panics when
/// `min > max`: here `max` wins then, never a panic).
pub(crate) fn finite_clamp(value: f32, min: f32, max: f32) -> f32 {
    if value.is_nan() {
        min
    } else {
        value.max(min).min(max)
    }
}

/// The field lines of WGSL struct `name` in `source`, comments left out: the mirror tests
/// of the uniforms ([`ToonLook`], [`outline::OutlineUniform`]).
#[cfg(test)]
pub(crate) fn shader_struct_fields<'a>(source: &'a str, name: &str) -> Vec<&'a str> {
    let header = format!("struct {name} {{");
    let start = source.find(&header).expect("struct in the shader");
    let end = start + source[start..].find('}').expect("end of the struct");
    source[start..end]
        .lines()
        .skip(1)
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with("//"))
        .collect()
}

pub fn plugin(app: &mut App) {
    app.init_resource::<ToonSettings>().add_plugins((
        lighting::plugin,
        held_light::plugin,
        outline::plugin,
        fog::plugin,
    ));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The default is already in range: what is drawn is what the code says.
    #[test]
    fn the_default_look_is_in_range_with_outlines_on() {
        let settings = ToonSettings::default();
        assert!(settings.outline.enabled, "outlines are on by default");
        let look = ToonLook::new(&settings);
        assert_eq!(look.bands, settings.bands as f32);
        assert_eq!(look.band_softness, settings.band_softness);
        assert_eq!(look.shadow_threshold, settings.shadow_threshold);
        assert_eq!(look.light_threshold, settings.light_threshold);
        assert_eq!(look.shadow_saturation, settings.shadow_saturation);
        assert_eq!(look.rim_strength, settings.rim_strength);
        assert_eq!(look.rim_width, settings.rim_width);
        assert_eq!(look.ao_min, settings.ao_min);
        assert_eq!(look.ao_exponent, settings.ao_exponent);
        assert_eq!(look.block_light, settings.block_light);
        assert_eq!(look.darkness, settings.darkness);
    }

    #[test]
    fn finite_clamp_turns_nan_into_the_minimum() {
        assert_eq!(finite_clamp(f32::NAN, 0.5, 2.0), 0.5);
        assert_eq!(finite_clamp(f32::INFINITY, 0.5, 2.0), 2.0);
        assert_eq!(finite_clamp(f32::NEG_INFINITY, 0.5, 2.0), 0.5);
        assert_eq!(finite_clamp(1.5, 0.5, 2.0), 1.5);
        assert_eq!(finite_clamp(1.5, 3.0, 2.0), 2.0, "no panic when min > max");
    }
}
