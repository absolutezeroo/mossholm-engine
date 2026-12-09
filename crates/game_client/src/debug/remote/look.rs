//! `game/look`: turns the player's orbit camera, as the mouse does. Its yaw is the direction
//! the movement keys move the player (`MoveInput` yaw), so a script can walk or fly on a fixed
//! heading (`cargo xtask fly-bench`). Parameters: `yaw` in degrees (required; 0 looks north,
//! -Z, and grows counterclockwise seen from above, 90 = west: the `game/camera` convention),
//! `pitch` in degrees (optional, within the orbit camera's range, -80 to 60; > 0 looks up;
//! default unchanged).
//!
//! Returns `{yaw_deg, pitch_deg, yaw_units}` (`yaw_units`: the `MoveInput` yaw, 65536 per
//! turn, as in `game/status`'s `facing`). The mouse turns the camera again once the cursor is
//! grabbed (a click in the window). While the F4 free camera is on, the orbit camera keeps
//! the new angle for when it is re-attached; the movement keys move the free camera then.

use bevy::prelude::*;
use bevy_remote::{BrpError, BrpResult};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{add_method, invalid_params, parse_params, to_result};
use crate::player::camera::{OrbitCamera, PITCH_MAX, PITCH_MIN};

pub const METHOD: &str = "game/look";
/// Largest `|yaw|` accepted, in degrees. Not a tunable: a sanity bound (a thousand turns).
pub const MAX_YAW_DEG: f32 = 360_000.0;

pub fn plugin(app: &mut App) {
    add_method(app, METHOD, look);
}

#[derive(Deserialize, Debug, Clone, Copy, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Params {
    pub yaw: f32,
    pub pitch: Option<f32>,
}

#[derive(thiserror::Error, Debug, Clone, PartialEq)]
pub enum LookError {
    #[error("`yaw` must be finite and within ±{MAX_YAW_DEG} degrees")]
    Yaw,
    #[error("`pitch` must be within {min}..={max} degrees", min = PITCH_MIN.to_degrees(), max = PITCH_MAX.to_degrees())]
    Pitch,
    #[error("there is no orbit camera")]
    NoCamera,
}

impl From<LookError> for BrpError {
    fn from(error: LookError) -> Self {
        match error {
            LookError::NoCamera => BrpError::internal(error),
            _ => invalid_params(error),
        }
    }
}

/// The checked angles, in radians (`OrbitCamera` convention): yaw in `0..TAU`, pitch if given.
pub fn resolve(params: Params) -> Result<(f32, Option<f32>), LookError> {
    if !params.yaw.is_finite() || params.yaw.abs() > MAX_YAW_DEG {
        return Err(LookError::Yaw);
    }
    let yaw = params.yaw.rem_euclid(360.0).to_radians();
    let pitch = match params.pitch {
        None => None,
        Some(pitch) => {
            let radians = pitch.to_radians();
            // `contains` is false for NaN.
            if !(PITCH_MIN..=PITCH_MAX).contains(&radians) {
                return Err(LookError::Pitch);
            }
            Some(radians)
        }
    };
    Ok((yaw, pitch))
}

#[derive(Serialize, Debug)]
struct Answer {
    yaw_deg: f32,
    pitch_deg: f32,
    yaw_units: u16,
}

fn look(In(params): In<Option<Value>>, mut cameras: Query<'_, '_, &mut OrbitCamera>) -> BrpResult {
    let params: Params = parse_params(params)?;
    let (yaw, pitch) = resolve(params)?;
    let mut orbit = cameras.single_mut().map_err(|_| LookError::NoCamera)?;
    orbit.yaw = yaw;
    if let Some(pitch) = pitch {
        orbit.pitch = pitch;
    }
    to_result(&Answer {
        yaw_deg: orbit.yaw.to_degrees(),
        pitch_deg: orbit.pitch.to_degrees(),
        yaw_units: orbit.move_yaw(),
    })
}

#[cfg(test)]
mod tests {
    use std::f32::consts::{FRAC_PI_2, PI};

    use serde_json::json;

    use super::*;

    fn params(value: Value) -> Params {
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn angles_are_degrees_in_the_camera_convention() {
        let (yaw, pitch) = resolve(params(json!({"yaw": 90.0}))).unwrap();
        assert!((yaw - FRAC_PI_2).abs() < 1e-6, "{yaw}");
        assert_eq!(pitch, None);
        // Wrapped into one turn, negative included: -90 is east (270).
        let (yaw, _) = resolve(params(json!({"yaw": -90.0}))).unwrap();
        assert!((yaw - 3.0 * FRAC_PI_2).abs() < 1e-5, "{yaw}");
        let (yaw, pitch) = resolve(params(json!({"yaw": 540.0, "pitch": -45.0}))).unwrap();
        assert!((yaw - PI).abs() < 1e-5, "{yaw}");
        assert!((pitch.unwrap() + PI / 4.0).abs() < 1e-6);
    }

    #[test]
    fn bad_parameters_are_typed_errors() {
        for (params, expected) in [
            (
                Params {
                    yaw: f32::NAN,
                    pitch: None,
                },
                LookError::Yaw,
            ),
            (
                Params {
                    yaw: f32::INFINITY,
                    pitch: None,
                },
                LookError::Yaw,
            ),
            (
                Params {
                    yaw: 1e9,
                    pitch: None,
                },
                LookError::Yaw,
            ),
            (
                Params {
                    yaw: 0.0,
                    pitch: Some(61.0),
                },
                LookError::Pitch,
            ),
            (
                Params {
                    yaw: 0.0,
                    pitch: Some(-81.0),
                },
                LookError::Pitch,
            ),
            (
                Params {
                    yaw: 0.0,
                    pitch: Some(f32::NAN),
                },
                LookError::Pitch,
            ),
        ] {
            assert_eq!(resolve(params), Err(expected), "{params:?}");
        }
        // `yaw` is required, and unknown fields are refused.
        assert!(serde_json::from_value::<Params>(json!({"pitch": 0.0})).is_err());
        assert!(serde_json::from_value::<Params>(json!({"yaw": 0.0, "roll": 1.0})).is_err());
    }

    #[test]
    fn the_method_turns_the_orbit_camera() {
        let mut world = World::new();
        let id = world.register_system(look);
        let call =
            |world: &mut World, params: Value| world.run_system_with(id, Some(params)).unwrap();
        let error = call(&mut world, json!({"yaw": 0.0})).unwrap_err();
        assert_eq!(error.code, bevy_remote::error_codes::INTERNAL_ERROR);

        let camera = world.spawn(OrbitCamera::default()).id();
        let pitch_before = world.get::<OrbitCamera>(camera).unwrap().pitch;
        let answer = call(&mut world, json!({"yaw": 90.0})).unwrap();
        assert_eq!(answer["yaw_units"], json!(16_384));
        let orbit = world.get::<OrbitCamera>(camera).unwrap();
        assert!((orbit.yaw - FRAC_PI_2).abs() < 1e-6);
        assert_eq!(orbit.pitch, pitch_before, "pitch unchanged when not given");

        call(&mut world, json!({"yaw": 180.0, "pitch": 10.0})).unwrap();
        let orbit = world.get::<OrbitCamera>(camera).unwrap();
        assert_eq!(orbit.move_yaw(), 32_768);
        assert!((orbit.pitch - 10f32.to_radians()).abs() < 1e-6);

        let error = call(&mut world, json!({"yaw": 0.0, "pitch": 90.0})).unwrap_err();
        assert_eq!(error.code, bevy_remote::error_codes::INVALID_PARAMS);
    }
}
