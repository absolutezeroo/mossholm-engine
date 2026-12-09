//! `game/toon`: picks the toon look (step P7), so a script can take the same screenshots
//! with every preset. Parameters, both optional: `preset` (a `ToonPreset` name: `pbr`,
//! `soft_bands`, `cel_hard`, `painterly`; ASCII case ignored), `outlines` (bool). A preset
//! switch keeps the outline toggle unless `outlines` is given too; with no parameter the
//! method only reports.
//!
//! Returns `{preset, outlines, presets}` (`presets`: every name, in F3+T order). The new look
//! is drawn from the next frame on: wait a frame or two before `game/screenshot` (the first
//! frame with outlines on has no prepass textures yet).

use bevy::prelude::*;
use bevy_remote::{BrpError, BrpResult};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{add_method, invalid_params, parse_params, to_result};
use crate::toon::{ToonPreset, ToonSettings};

pub const METHOD: &str = "game/toon";

pub fn plugin(app: &mut App) {
    add_method(app, METHOD, toon);
}

#[derive(Deserialize, Debug, Clone, PartialEq, Default)]
#[serde(deny_unknown_fields)]
pub struct Params {
    pub preset: Option<String>,
    pub outlines: Option<bool>,
}

#[derive(thiserror::Error, Debug, Clone, PartialEq)]
pub enum ToonError {
    #[error("unknown `preset`, expected one of: {}", preset_names().join(", "))]
    Preset,
    #[error("there are no toon settings (headless client)")]
    NoSettings,
}

impl From<ToonError> for BrpError {
    fn from(error: ToonError) -> Self {
        match error {
            ToonError::Preset => invalid_params(error),
            ToonError::NoSettings => BrpError::internal(error),
        }
    }
}

fn preset_names() -> Vec<&'static str> {
    ToonPreset::ALL.into_iter().map(ToonPreset::name).collect()
}

/// The checked request: the preset to switch to, if any, and the outline state, if given.
pub fn resolve(params: &Params) -> Result<(Option<ToonPreset>, Option<bool>), ToonError> {
    let preset = match &params.preset {
        None => None,
        Some(name) => Some(ToonPreset::from_name(name).ok_or(ToonError::Preset)?),
    };
    Ok((preset, params.outlines))
}

#[derive(Serialize, Debug)]
struct Answer {
    preset: &'static str,
    outlines: bool,
    presets: Vec<&'static str>,
}

fn toon(In(params): In<Option<Value>>, settings: Option<ResMut<'_, ToonSettings>>) -> BrpResult {
    let params: Params = parse_params(params)?;
    let (preset, outlines) = resolve(&params)?;
    let mut settings = settings.ok_or(ToonError::NoSettings)?;
    if let Some(preset) = preset {
        settings.switch_to(preset);
        info!("toon preset {}", preset.name());
    }
    if let Some(outlines) = outlines {
        settings.outline.enabled = outlines;
    }
    to_result(&Answer {
        preset: settings.preset.name(),
        outlines: settings.outline.enabled,
        presets: preset_names(),
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn parameters_are_checked() {
        let params = |value: Value| serde_json::from_value::<Params>(value).unwrap();
        assert_eq!(resolve(&params(json!({}))), Ok((None, None)));
        assert_eq!(
            resolve(&params(json!({"preset": "CEL_HARD", "outlines": true}))),
            Ok((Some(ToonPreset::CelHard), Some(true)))
        );
        assert_eq!(
            resolve(&params(json!({"preset": "toon"}))),
            Err(ToonError::Preset)
        );
        assert!(ToonError::Preset.to_string().contains("soft_bands"));
        // Wrong types and unknown fields are refused.
        assert!(serde_json::from_value::<Params>(json!({"preset": 3})).is_err());
        assert!(serde_json::from_value::<Params>(json!({"outlines": "yes"})).is_err());
        assert!(serde_json::from_value::<Params>(json!({"style": "pbr"})).is_err());
    }

    #[test]
    fn the_method_switches_presets_and_outlines() {
        let mut world = World::new();
        let id = world.register_system(toon);
        let call =
            |world: &mut World, params: Value| world.run_system_with(id, Some(params)).unwrap();
        let error = call(&mut world, json!({})).unwrap_err();
        assert_eq!(error.code, bevy_remote::error_codes::INTERNAL_ERROR);

        world.init_resource::<ToonSettings>();
        let answer = call(&mut world, json!({})).unwrap();
        assert_eq!(answer["preset"], json!(ToonPreset::DEFAULT.name()));
        assert_eq!(answer["outlines"], json!(true), "on by default");
        assert_eq!(answer["presets"].as_array().map(Vec::len), Some(4));

        let answer = call(&mut world, json!({"outlines": false})).unwrap();
        assert_eq!(answer["outlines"], json!(false));
        let answer = call(&mut world, json!({"outlines": true})).unwrap();
        assert_eq!(answer["outlines"], json!(true));
        let answer = call(&mut world, json!({"preset": "painterly"})).unwrap();
        assert_eq!(answer["preset"], json!("painterly"));
        assert_eq!(
            answer["outlines"],
            json!(true),
            "kept across a preset switch"
        );
        assert_eq!(
            *world.resource::<ToonSettings>(),
            ToonSettings {
                outline: crate::toon::OutlineSettings {
                    enabled: true,
                    ..ToonPreset::Painterly.settings().outline
                },
                ..ToonPreset::Painterly.settings()
            }
        );

        let answer = call(&mut world, json!({"preset": "pbr", "outlines": false})).unwrap();
        assert_eq!(
            (answer["preset"].clone(), answer["outlines"].clone()),
            (json!("pbr"), json!(false))
        );

        let error = call(&mut world, json!({"preset": "nope"})).unwrap_err();
        assert_eq!(error.code, bevy_remote::error_codes::INVALID_PARAMS);
        assert_eq!(
            world.resource::<ToonSettings>().preset,
            ToonPreset::Pbr,
            "a bad request changes nothing"
        );
    }
}
