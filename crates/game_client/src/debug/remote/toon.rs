//! `game/toon`: turns the toon outlines on or off (step P7), so a script can take the same
//! screenshot with and without them. Parameter, optional: `outlines` (bool); without it the
//! method only reports. The look itself is the owner's and has no choice left (the presets
//! were removed on 2026-12-20).
//!
//! Returns `{outlines}`. The change is drawn from the next frame on: wait a frame or two before
//! `game/screenshot` (the first frame with outlines on has no prepass textures yet).

use bevy::prelude::*;
use bevy_remote::{BrpError, BrpResult};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{add_method, parse_params, to_result};
use crate::toon::ToonSettings;

pub const METHOD: &str = "game/toon";

pub fn plugin(app: &mut App) {
    add_method(app, METHOD, toon);
}

#[derive(Deserialize, Debug, Clone, PartialEq, Default)]
#[serde(deny_unknown_fields)]
pub struct Params {
    pub outlines: Option<bool>,
}

#[derive(thiserror::Error, Debug, Clone, PartialEq)]
pub enum ToonError {
    #[error("there are no toon settings (headless client)")]
    NoSettings,
}

impl From<ToonError> for BrpError {
    fn from(error: ToonError) -> Self {
        match error {
            ToonError::NoSettings => BrpError::internal(error),
        }
    }
}

#[derive(Serialize, Debug)]
struct Answer {
    outlines: bool,
}

fn toon(In(params): In<Option<Value>>, settings: Option<ResMut<'_, ToonSettings>>) -> BrpResult {
    let params: Params = parse_params(params)?;
    let mut settings = settings.ok_or(ToonError::NoSettings)?;
    if let Some(outlines) = params.outlines {
        settings.outline.enabled = outlines;
    }
    to_result(&Answer {
        outlines: settings.outline.enabled,
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn parameters_are_checked() {
        let params = |value: Value| serde_json::from_value::<Params>(value);
        assert_eq!(params(json!({})).ok(), Some(Params::default()));
        assert_eq!(
            params(json!({"outlines": true})).ok(),
            Some(Params {
                outlines: Some(true)
            })
        );
        // Wrong types and unknown fields are refused: the presets are gone.
        assert!(params(json!({"outlines": "yes"})).is_err());
        assert!(params(json!({"preset": "soft_bands"})).is_err());
    }

    #[test]
    fn the_method_turns_the_outlines_and_nothing_else() {
        let mut world = World::new();
        let id = world.register_system(toon);
        let call =
            |world: &mut World, params: Value| world.run_system_with(id, Some(params)).unwrap();
        let error = call(&mut world, json!({})).unwrap_err();
        assert_eq!(error.code, bevy_remote::error_codes::INTERNAL_ERROR);

        world.init_resource::<ToonSettings>();
        let answer = call(&mut world, json!({})).unwrap();
        assert_eq!(answer, json!({"outlines": true}), "on by default");

        let answer = call(&mut world, json!({"outlines": false})).unwrap();
        assert_eq!(answer["outlines"], json!(false));
        let answer = call(&mut world, json!({"outlines": true})).unwrap();
        assert_eq!(answer["outlines"], json!(true));
        assert_eq!(*world.resource::<ToonSettings>(), ToonSettings::default());

        let error = call(&mut world, json!({"preset": "pbr"})).unwrap_err();
        assert_eq!(error.code, bevy_remote::error_codes::INVALID_PARAMS);
    }
}
