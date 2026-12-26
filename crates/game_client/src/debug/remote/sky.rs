//! `game/sky`: sets what the sky is (ADR 0080), to look at an hour, and to hold the sky still
//! while something is measured. Every parameter is optional, and what is not given stays as it
//! is; without any, only answers. `level` (0 to 1): what the light of an open sky is worth, in
//! linear light, 1 being full day; `tint`: the colour of that light, `"#rrggbb"`; `darkness`
//! (0 to 1): the light left where neither the sky nor a block lights, `ShadingSettings`' own;
//! `reset: true`: the sky and the darkness of the start, before what else is given.
//!
//! Returns what is now set: `{level, tint, darkness}`.

use bevy::prelude::*;
use bevy_remote::{BrpError, BrpResult};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{add_method, invalid_params, parse_params, to_result};
use crate::shading::ShadingSettings;
use crate::shading::sky::SkyNow;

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
    pub darkness: Option<f32>,
}

#[derive(thiserror::Error, Debug, Clone, PartialEq)]
pub enum SkyError {
    #[error("`{0}` must be within 0..=1")]
    Share(&'static str),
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
    if let Some(least) = params.darkness {
        darkness = share("darkness", least)?;
    }
    Ok((sky, darkness))
}

#[derive(Serialize, Debug)]
struct Answer {
    level: f32,
    tint: String,
    darkness: f32,
}

fn sky(
    In(params): In<Option<Value>>,
    sky: Option<ResMut<'_, SkyNow>>,
    shading: Option<ResMut<'_, ShadingSettings>>,
) -> BrpResult {
    let params: Params = parse_params(params)?;
    let (Some(mut sky), Some(mut shading)) = (sky, shading) else {
        return Err(SkyError::NoShading.into());
    };
    let (wanted, darkness) = resolve(&params, *sky, shading.darkness)?;
    sky.set_if_neq(wanted);
    if shading.darkness != darkness {
        shading.darkness = darkness;
    }
    to_result(&Answer {
        level: sky.level,
        tint: written(sky.tint),
        darkness,
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn world() -> World {
        let mut world = World::new();
        world.init_resource::<SkyNow>();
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
            .run_system_with(id, Some(json!({"level": 0.2, "tint": "blue"})))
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
