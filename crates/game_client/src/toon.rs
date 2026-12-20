//! The cartoon look (step P7 of `reports/Rendering performance.md`, skill `toon-rendering`),
//! as a look-dev with switchable presets so the owner can pick the style from screenshots:
//!
//! - [`lighting`]: the toon lighting function shared by the terrain and character shaders
//!   (`lighting.wesl`, one WESL module both import), fed by the [`ToonLook`]
//!   uniform built from [`ToonSettings`];
//! - [`presets`]: the [`ToonPreset`] variants (`Pbr` reference, `SoftBands`, `CelHard`,
//!   `Painterly`), cycled with F3+T and the `game/toon` debug method;
//! - [`outline`]: terrain (and character) outlines as a depth and normal post-process on the
//!   player's camera ([`ToonView`]), toggled with F3+O; the camera gets `DepthPrepass` and
//!   `NormalPrepass` only while they are on;
//! - [`fog`]: the distance fog fitted to the view distance the server grants (its colour,
//!   the sky's, is not part of the presets).
//!
//! Characters are lit by the same function through their own material, one per source
//! glTF material and shared by every player (`crate::character::material`, the pipeline of
//! `reports/Optimized modular voxel characters.md`); they keep the outlines.
//! Windowed app only ([`build_app`](crate::build_app)).

pub mod fog;
pub mod held_light;
pub mod lighting;
pub mod outline;
pub mod presets;

use bevy::prelude::*;

pub use lighting::ToonLook;
pub use outline::ToonView;
pub use presets::ToonPreset;

/// How the terrain and the characters are lit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToonLighting {
    /// Bevy's PBR lighting (`apply_pbr_lighting`): the look before P7, for reference. Only
    /// the AO curve of [`ToonSettings`] applies.
    Pbr,
    /// The toon lighting of `lighting.wesl`: quantized light bands, tinted shadow, rim light.
    /// No specular, no environment light.
    Toon,
}

impl ToonLighting {
    /// The `mode` value of the shader (`MODE_PBR`, `MODE_TOON` in `lighting.wesl`: checked by
    /// a test).
    pub const fn shader_mode(self) -> u32 {
        match self {
            Self::Pbr => 0,
            Self::Toon => 1,
        }
    }
}

/// The toon tunables (INV-22). [`Default`] is the [`ToonPreset::DEFAULT`] preset with outlines
/// on; the `toon` section of the client's `client.ron` (`crate::settings`) picks a preset by
/// name and the outline toggle (the value sets stay the code presets of
/// [`ToonPreset::settings`]). Out-of-range values are clamped where they
/// are used ([`ToonLook::new`], [`outline::OutlineUniform::new`]): a typo never yields a NaN
/// or a division by zero on the GPU. Light thresholds are on the scale of N·L × shadow (0 =
/// facing away or in a cast shadow, 1 = facing the sun).
#[derive(Resource, Clone, Debug, PartialEq)]
pub struct ToonSettings {
    /// The preset these values come from (cycling starts from it).
    pub preset: ToonPreset,
    pub lighting: ToonLighting,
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

/// The outline post-process (F3+O toggles `enabled`, which survives a preset switch).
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
    /// [`ToonPreset::DEFAULT`] with its outlines on (the owner's pick of 2026-12-09).
    fn default() -> Self {
        let mut settings = ToonPreset::DEFAULT.settings();
        settings.outline.enabled = true;
        settings
    }
}

impl ToonSettings {
    /// Switches to `preset`'s values, keeping whether outlines are on (a separate toggle).
    pub fn switch_to(&mut self, preset: ToonPreset) {
        let outlines = self.outline.enabled;
        *self = preset.settings();
        self.outline.enabled = outlines;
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

    #[test]
    fn a_preset_switch_keeps_the_outline_toggle() {
        let mut settings = ToonSettings::default();
        assert_eq!(settings.preset, ToonPreset::DEFAULT);
        assert!(settings.outline.enabled, "outlines are on by default");
        settings.switch_to(ToonPreset::CelHard);
        assert_eq!(settings.preset, ToonPreset::CelHard);
        assert!(settings.outline.enabled);
        assert_eq!(settings.bands, ToonPreset::CelHard.settings().bands);
        settings.outline.enabled = false;
        settings.switch_to(ToonPreset::Painterly);
        assert!(!settings.outline.enabled);
    }

    #[test]
    fn finite_clamp_turns_nan_into_the_minimum() {
        assert_eq!(finite_clamp(f32::NAN, 0.5, 2.0), 0.5);
        assert_eq!(finite_clamp(f32::INFINITY, 0.5, 2.0), 2.0);
        assert_eq!(finite_clamp(f32::NEG_INFINITY, 0.5, 2.0), 0.5);
        assert_eq!(finite_clamp(1.5, 0.5, 2.0), 1.5);
        assert_eq!(finite_clamp(1.5, 3.0, 2.0), 2.0, "no panic when min > max");
    }

    #[test]
    fn shader_modes_are_distinct() {
        assert_ne!(
            ToonLighting::Pbr.shader_mode(),
            ToonLighting::Toon.shader_mode()
        );
    }
}
