//! The look-dev presets of step P7: complete [`ToonSettings`] value sets the owner compares
//! on screenshots from fixed cameras (F3+T cycles them, `game/toon {preset}` picks one). Art
//! direction, not content: the chosen one is the `Default` of [`ToonSettings`], and the
//! client's `client.ron` picks one by name (`toon: (preset: "cel_hard")`).
//!
//! Brightness reference: with the sun of `build_app` (8000 lx, direction (-0.4, -1, -0.6)) a
//! voxel face gets N·L = 0.80 on the top, 0.48 on +Z, 0.32 on +X and 0 on the three others;
//! a `light_tint` of about 0.8 keeps a lit top face as bright as Bevy's PBR gives it.

use bevy::prelude::*;

use super::{OutlineSettings, ToonLighting, ToonSettings};

/// A named set of [`ToonSettings`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ToonPreset {
    /// Bevy's PBR lighting and today's AO curve: the look before P7, for reference.
    Pbr,
    /// Three soft bands, warm light, cool tinted shadows, a light rim.
    SoftBands,
    /// Two hard bands, a strong rim, thick dark outlines.
    CelHard,
    /// Four soft bands, saturated purple shadows, gentle AO, faint outlines.
    Painterly,
}

impl ToonPreset {
    /// Every preset, in cycling order.
    pub const ALL: [Self; 4] = [Self::Pbr, Self::SoftBands, Self::CelHard, Self::Painterly];

    /// The preset of [`ToonSettings::default`]: the owner's pick of 2026-12-09 (the most
    /// discreet one, with its thin outlines on; `cel_hard`'s lines were too busy on sand).
    /// F3+T and `game/toon` switch presets at runtime.
    pub const DEFAULT: Self = Self::SoftBands;

    /// Its name in `client.ron` (`toon: (preset: "soft_bands")`), `game/toon` and the logs.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Pbr => "pbr",
            Self::SoftBands => "soft_bands",
            Self::CelHard => "cel_hard",
            Self::Painterly => "painterly",
        }
    }

    /// The preset called `name` ([`Self::name`], ASCII case ignored).
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|preset| preset.name().eq_ignore_ascii_case(name))
    }

    /// The next preset in [`Self::ALL`], back to the first after the last.
    pub fn next(self) -> Self {
        let index = Self::ALL
            .iter()
            .position(|&preset| preset == self)
            .unwrap_or(0);
        // Past the last: the first, `Pbr`.
        Self::ALL.get(index + 1).copied().unwrap_or(Self::Pbr)
    }

    /// Its values. Outlines are off in every preset: they are a separate toggle (F3+O,
    /// [`ToonSettings::switch_to`] keeps it), but each preset has its own line style.
    pub fn settings(self) -> ToonSettings {
        match self {
            Self::Pbr => ToonSettings {
                preset: self,
                lighting: ToonLighting::Pbr,
                // Today's AO: 0.55 + 0.45 × level, multiplied into the albedo.
                ao_min: 0.55,
                ao_exponent: 1.0,
                ..Self::SoftBands.settings()
            },
            Self::SoftBands => ToonSettings {
                preset: self,
                lighting: ToonLighting::Toon,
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
                    enabled: false,
                    thickness: 1,
                    color: Color::linear_rgba(0.03, 0.03, 0.06, 0.85),
                    depth_threshold: 0.08,
                    normal_threshold: 0.5,
                    fade_start: 48.0,
                    fade_end: 160.0,
                },
            },
            Self::CelHard => ToonSettings {
                preset: self,
                lighting: ToonLighting::Toon,
                bands: 2,
                band_softness: 0.04,
                // Edge at 0.25: the three faces turned to the sun are lit, the others dark.
                shadow_threshold: 0.15,
                light_threshold: 0.35,
                shadow_tint: Color::linear_rgb(0.6, 0.64, 0.95),
                shadow_saturation: 1.0,
                light_tint: Color::linear_rgb(0.82, 0.82, 0.78),
                rim_strength: 0.45,
                rim_width: 0.25,
                ao_min: 0.7,
                ao_exponent: 0.6,
                block_light: 1.0,
                darkness: 0.04,
                outline: OutlineSettings {
                    enabled: false,
                    thickness: 2,
                    color: Color::linear_rgba(0.01, 0.01, 0.02, 1.0),
                    depth_threshold: 0.05,
                    normal_threshold: 0.5,
                    fade_start: 64.0,
                    fade_end: 200.0,
                },
            },
            Self::Painterly => ToonSettings {
                preset: self,
                lighting: ToonLighting::Toon,
                bands: 4,
                band_softness: 0.6,
                shadow_threshold: 0.0,
                light_threshold: 0.85,
                shadow_tint: Color::linear_rgb(0.75, 0.66, 1.0),
                shadow_saturation: 1.35,
                light_tint: Color::linear_rgb(0.88, 0.82, 0.68),
                rim_strength: 0.1,
                rim_width: 0.4,
                ao_min: 0.75,
                ao_exponent: 0.5,
                block_light: 1.0,
                darkness: 0.04,
                outline: OutlineSettings {
                    enabled: false,
                    thickness: 1,
                    color: Color::linear_rgba(0.12, 0.08, 0.16, 0.6),
                    depth_threshold: 0.12,
                    normal_threshold: 0.5,
                    fade_start: 32.0,
                    fade_end: 120.0,
                },
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::toon::ToonLook;

    #[test]
    fn cycling_visits_every_preset_once_and_comes_back() {
        let mut preset = ToonPreset::Pbr;
        let mut seen = Vec::new();
        for _ in ToonPreset::ALL {
            seen.push(preset);
            preset = preset.next();
        }
        assert_eq!(preset, ToonPreset::Pbr);
        assert_eq!(seen, ToonPreset::ALL);
    }

    #[test]
    fn names_round_trip_and_unknown_names_are_none() {
        for preset in ToonPreset::ALL {
            assert_eq!(ToonPreset::from_name(preset.name()), Some(preset));
            assert_eq!(
                ToonPreset::from_name(&preset.name().to_uppercase()),
                Some(preset)
            );
        }
        assert_eq!(ToonPreset::from_name("toon"), None);
        assert_eq!(ToonPreset::from_name(""), None);
    }

    /// Each preset's values are already in range: what is drawn is what the preset says.
    #[test]
    fn every_preset_is_in_range_and_outlines_start_off() {
        for preset in ToonPreset::ALL {
            let settings = preset.settings();
            assert_eq!(settings.preset, preset);
            assert!(!settings.outline.enabled, "{preset:?}");
            let look = ToonLook::new(&settings);
            assert_eq!(look.bands, settings.bands as f32, "{preset:?}");
            assert_eq!(look.band_softness, settings.band_softness, "{preset:?}");
            assert_eq!(
                look.shadow_threshold, settings.shadow_threshold,
                "{preset:?}"
            );
            assert_eq!(look.light_threshold, settings.light_threshold, "{preset:?}");
            assert_eq!(look.ao_min, settings.ao_min, "{preset:?}");
            assert_eq!(look.ao_exponent, settings.ao_exponent, "{preset:?}");
            assert_eq!(look.rim_width, settings.rim_width, "{preset:?}");
        }
        assert_eq!(
            ToonPreset::Pbr.settings().lighting,
            ToonLighting::Pbr,
            "the reference preset keeps Bevy's lighting"
        );
    }
}
