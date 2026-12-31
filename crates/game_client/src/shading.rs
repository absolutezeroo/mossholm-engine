//! The base rendering's shading (ADR 0044): plain voxel shading, as in Minecraft. Every lit
//! material (terrain, characters) lights its albedo through one WESL function,
//! `shade_lit` in `lighting.wesl`: a fixed brightness per face, the corner's AO, and the
//! voxel light (sky and block light, ADR 0042, and the held light). No sun, no cast shadow,
//! no outline, no tonemapping: those effects left the base game on 2026-12-21 (the owner:
//! the toon look "rend pas terrible", Minecraft has no cast shadows) and come back as
//! player-installed shader packs (ROADMAP row "Shader packs").
//!
//! - [`lighting`]: the shared function and its [`ShadingLook`] uniform, built from
//!   [`ShadingSettings`], bound by every lit material;
//! - [`frame_light`]: what every lit pixel of a frame shares, in one buffer written in place
//!   (ADR 0080): the held light and the sky's;
//! - [`held_light`]: the light the local player holds, as the shaders read it (ADR 0042);
//! - [`sky`]: what the sky is now, its light and its colours, and the triangle that draws it;
//! - [`particles`]: how particles are drawn (ADR 0083);
//! - [`no_clusters`]: Bevy's grid of lights, which none of this uses, kept from costing a frame;
//! - [`tints`]: the colours statuses and harms lay over characters (ADR 0086);
//! - [`fog`]: the range of the distance fog, of the sky's colour.
//!
//! What follows the player, the server and the materials above it is in `scene_light`: this is only how a
//! pixel is lit.
//!
//! Windowed app only ([`build_app`](crate::build_app)).

pub mod fog;
pub mod frame_light;
pub mod held_light;
pub mod lighting;
pub(crate) mod no_clusters;
pub mod particles;
#[cfg(test)]
mod shader_tests;
pub mod sky;
pub mod tints;

use bevy::prelude::*;

pub use lighting::ShadingLook;

/// The shading's values (INV-22): [`Default`] is the code default and the owner's art values,
/// not a player setting (no `client.ron` section). Out-of-range values are clamped where they
/// are used ([`ShadingLook::new`]): a typo never yields a NaN on the GPU.
#[derive(Resource, Clone, Debug, PartialEq)]
pub struct ShadingSettings {
    /// Brightness of a face looking up (Minecraft: 1.0).
    pub top: f32,
    /// Of a face looking north or south, along Z (Minecraft: 0.8).
    pub north_south: f32,
    /// Of a face looking east or west, along X (Minecraft: 0.6).
    pub east_west: f32,
    /// Of a face looking down (Minecraft: 0.5).
    pub bottom: f32,
    /// Light factor of a fully occluded voxel corner (AO level 0); 1 at an open corner.
    pub ao_min: f32,
    /// Curve of the AO levels between the two: 1 linear, below 1 softer (corners stay
    /// lighter), above 1 harder.
    pub ao_exponent: f32,
    /// Brightness of a surface at full block light (level 15), as a factor of its albedo
    /// (ADR 0042): 1 lights it as full daylight does (0 to 4).
    pub block_light: f32,
    /// Light factor left where neither the sky nor a block lights a surface (ADR 0042): a
    /// cave far from any opening is this dark, never black (0 to 1).
    pub darkness: f32,
    /// What shows through a fluid of the far view (ADR 0046) where its tile does not tell the
    /// bottom (an edited column): a grey in linear light, 0 to 1. The default lies
    /// between what a dark and a light bottom show near.
    pub far_bottom: f32,
    /// How bright a hole is that is drawn closed, against the texels around it (a cutout block
    /// seen from afar, `filled_afar`): what is seen through one near is the shade inside.
    pub hole_light: f32,
}

impl Default for ShadingSettings {
    /// Minecraft's face brightnesses (community-documented: ADR 0044's references); the AO
    /// values the terrain had; a cave darker than the darkest night (ADR 0080).
    fn default() -> Self {
        Self {
            top: 1.0,
            north_south: 0.8,
            east_west: 0.6,
            bottom: 0.5,
            ao_min: 0.65,
            ao_exponent: 0.75,
            block_light: 1.0,
            darkness: 0.03,
            far_bottom: 0.17,
            // The light curve at the sky's level inside a mass of such blocks, 11 of 15.
            hole_light: 0.41,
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

/// The field lines of WGSL struct `name` in `source`, comments left out: the mirror tests of
/// the uniforms ([`ShadingLook`]).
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
    app.init_resource::<ShadingSettings>().add_plugins((
        lighting::plugin,
        frame_light::plugin,
        sky::triangle::plugin,
        sky::clouds::plugin,
        sky::falling::plugin,
        particles::plugin,
        no_clusters::plugin,
    ));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The default is already in range: what is drawn is what the code says.
    #[test]
    fn the_default_look_is_in_range() {
        let settings = ShadingSettings::default();
        let look = ShadingLook::new(&settings);
        assert_eq!(
            [look.top, look.north_south, look.east_west, look.bottom],
            [1.0, 0.8, 0.6, 0.5]
        );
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
