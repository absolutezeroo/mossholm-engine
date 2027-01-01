//! `game/particles`: what each effect of the packs came to since the world was entered. Every parameter is
//! optional; without any, only answers.
//!
//! - `timed`: whether the time they take to move is taken, one reading of the clock a particle (the panel of F3,
//!   while it is shown, has it taken anyway);
//! - `only` (`"pack:effect"`): keeps that effect alone, and what its particles start; those there are go away;
//! - `at` (`[x, y, z]`) and `within` (blocks, 1 when left out): keeps only what starts there, of `only` if given;
//! - `all: true`: every effect again.
//!
//! Returns `effects`, those with the most particles first: `now`, `emitters` that wait or go on, `starts`,
//! `born`, `per_s`, `us` a frame, and `refused`, how many did not come by why (a start or an emitter counts for
//! one, `no room left` counts particles). `only`: what is kept, null for all.

use std::collections::BTreeMap;

use bevy::prelude::*;
use bevy_remote::{BrpError, BrpResult};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{add_method, invalid_params, parse_params, to_result};
use crate::particle_options::ParticleSettings;
use crate::particles::looks::Looks;
use crate::particles::pool::{Only, Pool, There};

pub const METHOD: &str = "game/particles";

pub fn plugin(app: &mut App) {
    add_method(app, METHOD, particles);
}

#[derive(Deserialize, Debug, Clone, Default, PartialEq)]
#[serde(deny_unknown_fields)]
struct Params {
    timed: Option<bool>,
    only: Option<String>,
    at: Option<[f32; 3]>,
    within: Option<f32>,
    #[serde(default)]
    all: bool,
}

#[derive(thiserror::Error, Debug, Clone, PartialEq)]
enum ParticlesError {
    #[error("no pack here has the effect `{0}`")]
    Unknown(String),
    #[error("`at` must be three finite numbers, and `within`, more than 0, goes with it")]
    Place,
    #[error("`all` goes with neither `only` nor `at`")]
    Both,
    #[error("there are no particles in this app")]
    None,
}

impl From<ParticlesError> for BrpError {
    fn from(error: ParticlesError) -> Self {
        match error {
            ParticlesError::None => BrpError::internal(error),
            _ => invalid_params(error),
        }
    }
}

impl Params {
    /// What is kept from now on; `None`: as before.
    fn kept(&self, known: impl Fn(&str) -> bool) -> Result<Option<Option<Only>>, ParticlesError> {
        let near = match (self.at, self.within.unwrap_or(1.0)) {
            (Some(at), within) if at.iter().all(|part| part.is_finite()) && within > 0.0 => {
                Some((Vec3::from_array(at), within))
            }
            (None, _) if self.within.is_none() => None,
            _ => return Err(ParticlesError::Place),
        };
        if let Some(name) = self.only.as_ref().filter(|name| !known(name)) {
            return Err(ParticlesError::Unknown(name.clone()));
        }
        let some = self.only.is_some() || near.is_some();
        match (self.all, some) {
            (true, true) => Err(ParticlesError::Both),
            (true, false) => Ok(Some(None)),
            (false, true) => Ok(Some(Some(Only {
                effect: self.only.clone(),
                near,
            }))),
            (false, false) => Ok(None),
        }
    }
}

#[derive(Serialize, Debug)]
struct Answer {
    now: usize,
    most: usize,
    timed: bool,
    only: Option<String>,
    effects: Vec<One>,
}

#[derive(Serialize, Debug)]
struct One {
    effect: String,
    matters: String,
    now: usize,
    emitters: usize,
    starts: u64,
    born: u64,
    per_s: f32,
    us: f32,
    refused: BTreeMap<&'static str, u64>,
}

impl From<There> for One {
    fn from(there: There) -> Self {
        let row = there.row;
        let refused = row.refused().map(|(why, count)| (why.words(), count));
        Self {
            matters: format!("{:?}", row.matters).to_lowercase(),
            now: there.now,
            emitters: there.emitters,
            starts: row.starts,
            born: row.born,
            per_s: row.per_s,
            us: row.a_frame.as_secs_f32() * 1e6,
            refused: refused.collect(),
            effect: row.name,
        }
    }
}

fn particles(
    In(params): In<Option<Value>>,
    pool: Option<ResMut<'_, Pool>>,
    looks: Option<Res<'_, Looks>>,
    settings: Option<Res<'_, ParticleSettings>>,
) -> BrpResult {
    let params: Params = parse_params(params)?;
    let (Some(mut pool), Some(looks), Some(settings)) = (pool, looks, settings) else {
        return Err(ParticlesError::None.into());
    };
    let effects = &looks.particles.effects;
    let known = |name: &str| effects.values().any(|effect| effect.name == name);
    if let Some(only) = params.kept(known)? {
        pool.keep_only(only);
    }
    if let Some(timed) = params.timed {
        pool.tally.timed = timed;
    }
    let there = pool.there();
    to_result(&Answer {
        now: there.iter().map(|one| one.now).sum(),
        most: settings.most,
        timed: pool.tally.timed,
        only: pool.only().map(ToString::to_string),
        effects: there.into_iter().map(One::from).collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_kept_is_checked() {
        let kept = |params: &str| {
            let params: Params = serde_json::from_str(params).unwrap();
            params.kept(|name| name == "t:one")
        };
        assert_eq!(kept("{}"), Ok(None));
        assert_eq!(kept(r#"{"all": true}"#), Ok(Some(None)));
        let one = Only::effect("t:one".to_owned());
        assert_eq!(kept(r#"{"only": "t:one"}"#), Ok(Some(Some(one))));
        let there = Only {
            effect: None,
            near: Some((Vec3::new(1.0, 2.0, 3.0), 1.0)),
        };
        assert_eq!(kept(r#"{"at": [1, 2, 3]}"#), Ok(Some(Some(there))));
        let two = "t:two".to_owned();
        assert_eq!(
            kept(r#"{"only": "t:two"}"#),
            Err(ParticlesError::Unknown(two))
        );
        for place in [r#"{"within": 2}"#, r#"{"at": [1, 2, 3], "within": 0}"#] {
            assert_eq!(kept(place), Err(ParticlesError::Place), "{place}");
        }
        assert_eq!(
            kept(r#"{"all": true, "only": "t:one"}"#),
            Err(ParticlesError::Both)
        );
    }
}
