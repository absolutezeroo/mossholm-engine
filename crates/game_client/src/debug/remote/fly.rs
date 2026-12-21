//! `game/fly`: the local player's noclip wish and requested fly speed level, set as `/noclip`
//! and the mouse wheel would set them, so a script flies through terrain at a chosen speed
//! (`cargo xtask fly-bench --noclip --fly-speed N`). Both stay wishes: the simulation
//! noclips only while flying with the server's `MoveAbilities::noclip`, and caps the level at
//! the server's `max_fly_speed` (ADR 0026 amendment, ADR 0031), exactly as for the keys.
//! Parameters, optional: `noclip` (bool), `speed` (level, clamped to the table). Returns
//! `{noclip, speed}` as requested now.

use bevy::prelude::*;
use bevy_remote::{BrpError, BrpResult};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{add_method, parse_params, to_result};
use crate::player::control::{FlySpeed, NoclipToggle};

pub const METHOD: &str = "game/fly";

pub fn plugin(app: &mut App) {
    add_method(app, METHOD, fly);
}

#[derive(Deserialize, Debug, Clone, PartialEq, Default)]
#[serde(deny_unknown_fields)]
pub struct Params {
    pub noclip: Option<bool>,
    pub speed: Option<i8>,
}

#[derive(thiserror::Error, Debug, Clone, PartialEq)]
pub enum FlyError {
    #[error("there are no fly controls (no player controls in this app)")]
    NoControls,
}

impl From<FlyError> for BrpError {
    fn from(error: FlyError) -> Self {
        match error {
            FlyError::NoControls => BrpError::internal(error),
        }
    }
}

#[derive(Serialize, Debug)]
struct Answer {
    noclip: bool,
    speed: i8,
}

fn fly(
    In(params): In<Option<Value>>,
    noclip: Option<ResMut<'_, NoclipToggle>>,
    speed: Option<ResMut<'_, FlySpeed>>,
) -> BrpResult {
    let params: Params = parse_params(params)?;
    let (Some(mut noclip), Some(mut speed)) = (noclip, speed) else {
        return Err(FlyError::NoControls.into());
    };
    if let Some(on) = params.noclip {
        noclip.set(on);
    }
    if let Some(level) = params.speed {
        speed.set_level(level);
    }
    to_result(&Answer {
        noclip: noclip.is_wanted(),
        speed: speed.level(),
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
            params(json!({"noclip": true, "speed": 4})).ok(),
            Some(Params {
                noclip: Some(true),
                speed: Some(4)
            })
        );
        assert!(params(json!({"speed": 300})).is_err());
        assert!(params(json!({"noclip": "yes"})).is_err());
        assert!(params(json!({"teleport": [0, 0, 0]})).is_err());
    }

    #[test]
    fn the_wishes_are_set_and_the_level_clamped_to_the_table() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, super::super::methods_plugin))
            .init_resource::<NoclipToggle>()
            .init_resource::<FlySpeed>();
        let id = app.world_mut().register_system(fly);
        let answer = app
            .world_mut()
            .run_system_with(id, Some(json!({"noclip": true, "speed": 100})))
            .unwrap()
            .unwrap();
        assert_eq!(
            answer,
            json!({"noclip": true, "speed": game_sim::FLY_SPEED_MAX})
        );
        assert!(app.world().resource::<NoclipToggle>().is_wanted());
        let answer = app
            .world_mut()
            .run_system_with(id, Some(json!({"speed": -100})))
            .unwrap()
            .unwrap();
        assert_eq!(answer["speed"], json!(game_sim::FLY_SPEED_MIN));
    }
}
