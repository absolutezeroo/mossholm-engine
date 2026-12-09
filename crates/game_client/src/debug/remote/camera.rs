//! `game/camera`: places the free camera (F4), switching it on if needed, so an agent can
//! look at a place and take a screenshot. Parameters (all optional):
//!
//! - `position: [x, y, z]` in blocks (default: where the camera is);
//! - either `yaw` and `pitch` in degrees (yaw 0 looks north, -Z, and grows counterclockwise
//!   seen from above, 90 = west; pitch > 0 looks up, within ±90; default: unchanged), or
//!   `look_at: [x, y, z]`;
//! - `free: false` re-attaches the camera to the player instead (no other field allowed).
//!
//! Returns the camera state, like `game/status`'s `free_camera`. The free camera only sees
//! the chunks the server streams around the player (INV-18).

use bevy::prelude::*;
use bevy_remote::{BrpError, BrpResult};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{add_method, invalid_params, parse_params, to_result};
use crate::debug::free_camera::FreeCameraControl;

pub const METHOD: &str = "game/camera";
/// Largest coordinate accepted, in blocks. Not a tunable: past 2^24 an `f32` has no
/// fractional bits left (the same bound as `game_voxel`'s raycast).
pub const MAX_COORD: f32 = 16_777_216.0;

pub fn plugin(app: &mut App) {
    add_method(app, METHOD, camera);
}

#[derive(Deserialize, Debug, Default, Clone, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Params {
    pub position: Option<[f32; 3]>,
    pub yaw: Option<f32>,
    pub pitch: Option<f32>,
    pub look_at: Option<[f32; 3]>,
    pub free: Option<bool>,
}

/// What to do with the camera, once the parameters are checked.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CameraCommand {
    Attach,
    /// Radians, Bevy's free camera convention.
    Place {
        position: Vec3,
        yaw: f32,
        pitch: f32,
    },
}

#[derive(thiserror::Error, Debug, Clone, PartialEq)]
pub enum CameraError {
    #[error("`{0}` must be finite and within ±{MAX_COORD}")]
    OutOfRange(&'static str),
    #[error("`pitch` must be within -90..=90 degrees")]
    Pitch,
    #[error("give either `yaw`/`pitch` or `look_at`, not both")]
    Conflicting,
    #[error("`look_at` must differ from the camera position")]
    LookAtSelf,
    #[error("`free: false` takes no other field")]
    AttachWithFields,
    #[error("there is no camera")]
    NoCamera,
}

impl From<CameraError> for BrpError {
    fn from(error: CameraError) -> Self {
        match error {
            CameraError::NoCamera => BrpError::internal(error),
            _ => invalid_params(error),
        }
    }
}

/// The current camera, in the same units as [`CameraCommand::Place`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CameraPose {
    pub position: Vec3,
    pub yaw: f32,
    pub pitch: f32,
}

fn finite_coords(value: [f32; 3], field: &'static str) -> Result<Vec3, CameraError> {
    if value.iter().all(|v| v.is_finite() && v.abs() <= MAX_COORD) {
        Ok(Vec3::from_array(value))
    } else {
        Err(CameraError::OutOfRange(field))
    }
}

/// Checks `params` against the current pose and resolves them into a command.
pub fn resolve(params: &Params, current: CameraPose) -> Result<CameraCommand, CameraError> {
    if params.free == Some(false) {
        let has_fields = params.position.is_some()
            || params.yaw.is_some()
            || params.pitch.is_some()
            || params.look_at.is_some();
        return if has_fields {
            Err(CameraError::AttachWithFields)
        } else {
            Ok(CameraCommand::Attach)
        };
    }
    let position = match params.position {
        Some(position) => finite_coords(position, "position")?,
        None => current.position,
    };
    let (yaw, pitch) = match params.look_at {
        Some(_) if params.yaw.is_some() || params.pitch.is_some() => {
            return Err(CameraError::Conflicting);
        }
        Some(target) => {
            let direction = finite_coords(target, "look_at")? - position;
            let Some(direction) = direction.try_normalize() else {
                return Err(CameraError::LookAtSelf);
            };
            // Forward is -Z at yaw 0; yaw grows counterclockwise seen from above (towards -X).
            (
                f32::atan2(-direction.x, -direction.z),
                direction.y.clamp(-1.0, 1.0).asin(),
            )
        }
        None => {
            let yaw = match params.yaw {
                Some(yaw) if yaw.is_finite() && yaw.abs() <= 360.0 * 1000.0 => {
                    yaw.rem_euclid(360.0).to_radians()
                }
                Some(_) => return Err(CameraError::OutOfRange("yaw")),
                None => current.yaw,
            };
            let pitch = match params.pitch {
                Some(pitch) if (-90.0..=90.0).contains(&pitch) => pitch.to_radians(),
                Some(_) => return Err(CameraError::Pitch),
                None => current.pitch,
            };
            (yaw, pitch)
        }
    };
    Ok(CameraCommand::Place {
        position,
        yaw,
        pitch,
    })
}

#[derive(Serialize, Debug)]
struct Answer {
    enabled: bool,
    position: [f32; 3],
    yaw_deg: f32,
    pitch_deg: f32,
}

fn camera(In(params): In<Option<Value>>, mut control: FreeCameraControl<'_, '_>) -> BrpResult {
    let params: Params = parse_params(params)?;
    let transform = control.transform().ok_or(CameraError::NoCamera)?;
    let (yaw, pitch, _roll) = transform.rotation.to_euler(EulerRot::YXZ);
    let current = CameraPose {
        position: transform.translation,
        yaw,
        pitch,
    };
    let answer = match resolve(&params, current)? {
        CameraCommand::Attach => {
            control.set_enabled(false);
            Answer {
                enabled: false,
                position: current.position.to_array(),
                yaw_deg: yaw.to_degrees(),
                pitch_deg: pitch.to_degrees(),
            }
        }
        CameraCommand::Place {
            position,
            yaw,
            pitch,
        } => {
            if !control.place(position, yaw, pitch) {
                return Err(CameraError::NoCamera.into());
            }
            Answer {
                enabled: true,
                position: position.to_array(),
                yaw_deg: yaw.to_degrees(),
                pitch_deg: pitch.to_degrees(),
            }
        }
    };
    to_result(&answer)
}

#[cfg(test)]
mod tests {
    use std::f32::consts::{FRAC_PI_2, FRAC_PI_4};

    use super::*;

    const HERE: CameraPose = CameraPose {
        position: Vec3::new(1.0, 2.0, 3.0),
        yaw: 0.5,
        pitch: 0.25,
    };

    fn place(params: Params) -> (Vec3, f32, f32) {
        match resolve(&params, HERE) {
            Ok(CameraCommand::Place {
                position,
                yaw,
                pitch,
            }) => (position, yaw, pitch),
            other => panic!("expected a placement, got {other:?}"),
        }
    }

    #[test]
    fn missing_fields_keep_the_current_pose() {
        assert_eq!(
            place(Params::default()),
            (HERE.position, HERE.yaw, HERE.pitch)
        );
        let (position, yaw, pitch) = place(Params {
            position: Some([10.0, 80.0, -5.0]),
            yaw: Some(90.0),
            ..Params::default()
        });
        assert_eq!(position, Vec3::new(10.0, 80.0, -5.0));
        assert!((yaw - FRAC_PI_2).abs() < 1e-6);
        assert_eq!(pitch, HERE.pitch);
    }

    #[test]
    fn look_at_turns_towards_the_target() {
        // West of the camera (-X) and 45 degrees down.
        let (_, yaw, pitch) = place(Params {
            position: Some([0.0, 10.0, 0.0]),
            look_at: Some([-5.0, 5.0, 0.0]),
            ..Params::default()
        });
        assert!((yaw - FRAC_PI_2).abs() < 1e-6, "{yaw}");
        assert!((pitch + FRAC_PI_4).abs() < 1e-6, "{pitch}");
        // North (-Z): yaw 0.
        let (_, yaw, _) = place(Params {
            position: Some([0.0, 0.0, 0.0]),
            look_at: Some([0.0, 0.0, -1.0]),
            ..Params::default()
        });
        assert!(yaw.abs() < 1e-6);
    }

    #[test]
    fn bad_parameters_are_typed_errors() {
        let cases = [
            (
                Params {
                    position: Some([f32::NAN, 0.0, 0.0]),
                    ..Params::default()
                },
                CameraError::OutOfRange("position"),
            ),
            (
                Params {
                    position: Some([0.0, 1e9, 0.0]),
                    ..Params::default()
                },
                CameraError::OutOfRange("position"),
            ),
            (
                Params {
                    pitch: Some(91.0),
                    ..Params::default()
                },
                CameraError::Pitch,
            ),
            (
                Params {
                    yaw: Some(f32::INFINITY),
                    ..Params::default()
                },
                CameraError::OutOfRange("yaw"),
            ),
            (
                Params {
                    yaw: Some(10.0),
                    look_at: Some([0.0, 0.0, 0.0]),
                    ..Params::default()
                },
                CameraError::Conflicting,
            ),
            (
                Params {
                    look_at: Some(HERE.position.to_array()),
                    ..Params::default()
                },
                CameraError::LookAtSelf,
            ),
            (
                Params {
                    free: Some(false),
                    yaw: Some(1.0),
                    ..Params::default()
                },
                CameraError::AttachWithFields,
            ),
        ];
        for (params, expected) in cases {
            assert_eq!(resolve(&params, HERE), Err(expected), "{params:?}");
        }
        assert_eq!(
            resolve(
                &Params {
                    free: Some(false),
                    ..Params::default()
                },
                HERE
            ),
            Ok(CameraCommand::Attach)
        );
    }
}
