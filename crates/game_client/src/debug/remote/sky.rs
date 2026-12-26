//! `game/sky`: sets what the sky is (ADR 0080), to look at an hour, and to hold the sky still
//! while something is measured. Every parameter is optional, and what is not given stays as it
//! is; without any, only answers. From the first given on, the sky no longer follows the hour, until
//! `reset`. Colours are written `"#rrggbb"`.
//!
//! - `level` (0 to 1): what the light of an open sky is worth, in linear light, 1 being full day;
//! - `tint`: the colour of that light;
//! - `zenith`, `horizon`, `lit`: the sky's colours high up, at the horizon, and at the horizon on
//!   the lit side (`horizon` alone sets `lit` too); the fog takes them;
//! - `lit_yaw` (degrees): the lit side, 0 north (-Z), 90 west, as `game/look`;
//! - `horizon_degrees` (5 to 90): how high the zenith's colour is reached;
//! - `darkness` (0 to 1): the light left where neither the sky nor a block lights,
//!   `ShadingSettings`' own;
//! - `reset: true`: the constant full day and the darkness of the start, before what else is given;
//!   alone, the sky follows the hour again from the next frame on.
//!
//! Returns what is now set, by the same names, and `held`: whether the sky stays so. The title keeps its constant sky: what is set there
//! shows in the next session.

use bevy::prelude::*;
use bevy_remote::{BrpError, BrpResult};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::look::MAX_YAW_DEG;
use super::{add_method, invalid_params, parse_params, to_result};
use crate::shading::ShadingSettings;
use crate::shading::sky::{SkyHeld, SkyNow};

pub const METHOD: &str = "game/sky";

pub fn plugin(app: &mut App) {
    add_method(app, METHOD, sky);
}

#[derive(Deserialize, Debug, Clone, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Params {
    #[serde(default)]
    pub reset: bool,
    pub level: Option<f32>,
    pub tint: Option<String>,
    pub zenith: Option<String>,
    pub horizon: Option<String>,
    pub lit: Option<String>,
    pub lit_yaw: Option<f32>,
    pub horizon_degrees: Option<f32>,
    pub darkness: Option<f32>,
}

impl Params {
    /// Whether the sky is held after them, `held` before.
    fn holds(&self, held: bool) -> bool {
        let colours = [&self.tint, &self.zenith, &self.horizon, &self.lit];
        let numbers = [self.level, self.lit_yaw, self.horizon_degrees];
        let given =
            colours.iter().any(|colour| colour.is_some()) || numbers.iter().any(Option::is_some);
        given || (held && !self.reset)
    }
}

#[derive(thiserror::Error, Debug, Clone, PartialEq)]
pub enum SkyError {
    #[error("`{0}` must be within 0..=1")]
    Share(&'static str),
    #[error("`lit_yaw` must be finite and within ±{MAX_YAW_DEG} degrees")]
    Yaw,
    #[error("`horizon_degrees` must be within 5..=90")]
    Height,
    #[error("`{0}` must be a colour written \"#rrggbb\"")]
    Colour(&'static str),
    #[error("nothing is lit in this app")]
    NoShading,
}

impl From<SkyError> for BrpError {
    fn from(error: SkyError) -> Self {
        match error {
            SkyError::NoShading => BrpError::internal(error),
            _ => invalid_params(error),
        }
    }
}

fn share(name: &'static str, value: f32) -> Result<f32, SkyError> {
    // `contains` is false for NaN.
    if (0.0..=1.0).contains(&value) {
        Ok(value)
    } else {
        Err(SkyError::Share(name))
    }
}

fn colour(name: &'static str, text: &str) -> Result<Color, SkyError> {
    text.strip_prefix('#')
        .filter(|hex| hex.len() == 6 && hex.bytes().all(|digit| digit.is_ascii_hexdigit()))
        .and_then(|hex| Srgba::hex(hex).ok())
        .map(Color::from)
        .ok_or(SkyError::Colour(name))
}

fn written(color: Color) -> String {
    let [r, g, b, _] = color.to_srgba().to_u8_array();
    format!("#{r:02x}{g:02x}{b:02x}")
}

/// The sky and the darkness that `params` ask for, from the present ones. All or nothing: a
/// wrong parameter changes none.
fn resolve(params: &Params, now: SkyNow, darkness: f32) -> Result<(SkyNow, f32), SkyError> {
    let (mut sky, mut darkness) = if params.reset {
        (SkyNow::default(), ShadingSettings::default().darkness)
    } else {
        (now, darkness)
    };
    if let Some(level) = params.level {
        sky.level = share("level", level)?;
    }
    if let Some(tint) = &params.tint {
        sky.tint = colour("tint", tint)?;
    }
    if let Some(zenith) = &params.zenith {
        sky.zenith = colour("zenith", zenith)?;
    }
    if let Some(horizon) = &params.horizon {
        sky.horizon = colour("horizon", horizon)?;
        sky.lit = sky.horizon;
    }
    if let Some(lit) = &params.lit {
        sky.lit = colour("lit", lit)?;
    }
    if let Some(yaw) = params.lit_yaw {
        // `contains` is false for NaN.
        if !(-MAX_YAW_DEG..=MAX_YAW_DEG).contains(&yaw) {
            return Err(SkyError::Yaw);
        }
        sky.lit_yaw = yaw.rem_euclid(360.0);
    }
    if let Some(height) = params.horizon_degrees {
        if !(5.0..=90.0).contains(&height) {
            return Err(SkyError::Height);
        }
        sky.horizon_degrees = height;
    }
    if let Some(least) = params.darkness {
        darkness = share("darkness", least)?;
    }
    Ok((sky, darkness))
}

#[derive(Serialize, Debug)]
struct Answer {
    level: f32,
    tint: String,
    zenith: String,
    horizon: String,
    lit: String,
    lit_yaw: f32,
    horizon_degrees: f32,
    darkness: f32,
    held: bool,
}

fn sky(
    In(params): In<Option<Value>>,
    sky: Option<ResMut<'_, SkyNow>>,
    held: Option<ResMut<'_, SkyHeld>>,
    shading: Option<ResMut<'_, ShadingSettings>>,
) -> BrpResult {
    let params: Params = parse_params(params)?;
    let (Some(mut sky), Some(mut held), Some(mut shading)) = (sky, held, shading) else {
        return Err(SkyError::NoShading.into());
    };
    let (wanted, darkness) = resolve(&params, *sky, shading.darkness)?;
    sky.set_if_neq(wanted);
    held.0 = params.holds(held.0);
    if shading.darkness != darkness {
        shading.darkness = darkness;
    }
    to_result(&Answer {
        level: sky.level,
        tint: written(sky.tint),
        zenith: written(sky.zenith),
        horizon: written(sky.horizon),
        lit: written(sky.lit),
        lit_yaw: sky.lit_yaw,
        horizon_degrees: sky.horizon_degrees,
        darkness,
        held: held.0,
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn world() -> World {
        let mut world = World::new();
        world.init_resource::<SkyNow>();
        world.init_resource::<SkyHeld>();
        world.init_resource::<ShadingSettings>();
        world
    }

    #[test]
    fn what_is_given_is_set_and_the_rest_stays() {
        let mut world = world();
        let id = world.register_system(sky);
        let mut call = |params: Value| world.run_system_with(id, Some(params)).unwrap().unwrap();
        let answer = call(json!({}));
        assert_eq!(answer["level"], json!(1.0));
        assert_eq!(answer["tint"], json!("#ffffff"));

        let answer = call(json!({"level": 0.25, "tint": "#A9bbff"}));
        assert_eq!(answer["level"], json!(0.25));
        assert_eq!(answer["tint"], json!("#a9bbff"));
        let answer = call(json!({"darkness": 0.5}));
        assert_eq!(answer["level"], json!(0.25), "kept");
        assert_eq!(answer["darkness"], json!(0.5));

        let answer = call(json!({"zenith": "#0a1024", "horizon": "#18223f"}));
        assert_eq!(answer["zenith"], json!("#0a1024"));
        assert_eq!(answer["lit"], json!("#18223f"), "one horizon all around");
        let answer = call(json!({"lit": "#ff9c6e", "lit_yaw": -90.0, "horizon_degrees": 20.0}));
        assert_eq!(answer["horizon"], json!("#18223f"), "kept");
        assert_eq!(answer["lit"], json!("#ff9c6e"));
        assert_eq!(answer["lit_yaw"], json!(270.0));
        assert_eq!(answer["horizon_degrees"], json!(20.0));

        // The start's, then what is given with it.
        call(json!({"reset": true, "level": 0.5}));
        let now = SkyNow {
            level: 0.5,
            ..SkyNow::default()
        };
        assert_eq!(*world.resource::<SkyNow>(), now);
        assert_eq!(
            *world.resource::<ShadingSettings>(),
            ShadingSettings::default()
        );
    }

    /// Asking or changing the caves alone leaves the hour lead; a colour or a level holds the sky.
    #[test]
    fn the_sky_is_held_until_it_is_reset() {
        let mut world = world();
        let id = world.register_system(sky);
        let mut held = |params: Value| {
            let answer = world.run_system_with(id, Some(params)).unwrap().unwrap();
            answer["held"].clone()
        };
        assert_eq!(held(json!({})), json!(false));
        assert_eq!(held(json!({"darkness": 0.5})), json!(false));
        assert_eq!(held(json!({"level": 0.5})), json!(true));
        assert_eq!(held(json!({"darkness": 0.1})), json!(true));
        assert_eq!(
            held(json!({"reset": true, "zenith": "#000000"})),
            json!(true)
        );
        assert_eq!(held(json!({"reset": true})), json!(false));
    }

    /// A wrong parameter is told with its name, and nothing of the request is applied.
    #[test]
    fn bad_parameters_are_typed_errors_and_change_nothing() {
        let now = SkyNow::default();
        let of = |params: Value| resolve(&serde_json::from_value(params).unwrap(), now, 0.04);
        for level in [-0.1, 1.1] {
            let error = of(json!({"level": level})).unwrap_err();
            assert_eq!(error, SkyError::Share("level"));
        }
        let nan = Params {
            darkness: Some(f32::NAN),
            ..Params::default()
        };
        assert_eq!(resolve(&nan, now, 0.04), Err(SkyError::Share("darkness")));
        for yaw in [1e9, -1e9] {
            let error = of(json!({"lit_yaw": yaw})).unwrap_err();
            assert_eq!(error, SkyError::Yaw);
        }
        for height in [4.9, 90.1] {
            let error = of(json!({"horizon_degrees": height})).unwrap_err();
            assert_eq!(error, SkyError::Height);
        }
        for name in ["zenith", "horizon", "lit"] {
            let error = of(json!({name: "black"})).unwrap_err();
            assert_eq!(error, SkyError::Colour(name));
        }
        for tint in [
            "a9bbff",
            "#fff",
            "#a9bbff80",
            "#a9bbfg",
            "#+9bbff",
            "",
            "#é9bbf",
        ] {
            let error = of(json!({"tint": tint})).unwrap_err();
            assert_eq!(error, SkyError::Colour("tint"), "{tint}");
        }
        assert!(serde_json::from_value::<Params>(json!({"hour": 6.0})).is_err());

        let mut world = world();
        let id = world.register_system(sky);
        let error = world
            .run_system_with(id, Some(json!({"level": 0.2, "zenith": "blue"})))
            .unwrap()
            .unwrap_err();
        assert_eq!(error.code, bevy_remote::error_codes::INVALID_PARAMS);
        assert_eq!(*world.resource::<SkyNow>(), now);

        let mut empty = World::new();
        let id = empty.register_system(sky);
        let error = empty
            .run_system_with(id, Some(json!({"level": 0.2})))
            .unwrap()
            .unwrap_err();
        assert_eq!(error.code, bevy_remote::error_codes::INTERNAL_ERROR);
    }
}
