//! `game/light`: why a cell has its light, and whether the light around it is the one its blocks give, whatever F3
//! shows.
//!
//! - `{"block": [x, y, z]}`: its levels, the way of its strongest colour and of the sky's light with what took some of
//!   it, and what comes in by each side;
//! - `"radius"` (8 unless said, 16 at most): how far around it the light is checked, each cell against its neighbours.
//!   `check.wrong` is 0 for a light that is right; while `awaited` is not 0, changes of blocks are still being lit, so
//!   ask again.
//!
//! The cell of a block that hides its sides is dark: ask the one before the face looked at. `creatures` is the level
//! that creatures go by there, which the server works out by itself: in single player alone, of the block aimed at and
//! while the panel `light` or the inspector is shown; `/why x y z` says it anywhere.

use bevy::prelude::*;
use bevy_remote::{BrpError, BrpResult};
use game_voxel::BlockPos;
use game_voxel::light::{LightCheck, WrongLight};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{add_method, invalid_params, parse_params, to_result};
use crate::debug::block_reports::BlockReports;
use crate::debug::lighting::Lit;
use crate::debug::lighting::report::{CHANNELS, CellLight};

pub const METHOD: &str = "game/light";

/// How far the light is checked unless it is said, and at most: some thirty thousand cells, on the main thread.
const RADIUS: u8 = 8;
const MAX_RADIUS: u8 = 16;
/// The wrong cells told, of all those counted.
const MOST_WRONG: usize = 16;

pub fn plugin(app: &mut App) {
    add_method(app, METHOD, light);
}

#[derive(Deserialize, Debug, Clone, PartialEq)]
#[serde(deny_unknown_fields)]
struct Params {
    block: [i32; 3],
    radius: Option<u8>,
}

#[derive(thiserror::Error, Debug, Clone, PartialEq, Eq)]
enum LightError {
    #[error("out of the world")]
    Outside,
    #[error("`radius` is {} at most", MAX_RADIUS)]
    Radius,
    #[error("the light of {0} {1} {2} is not known: its chunk is not loaded, or not lit yet")]
    NotLit(i32, i32, i32),
}

impl From<LightError> for BrpError {
    fn from(error: LightError) -> Self {
        invalid_params(error)
    }
}

impl Params {
    fn place(&self) -> Result<(BlockPos, i32), LightError> {
        let [x, y, z] = self.block;
        let at = BlockPos::new(x, y, z);
        if !at.is_in_world() {
            return Err(LightError::Outside);
        }
        let radius = self.radius.unwrap_or(RADIUS);
        if radius > MAX_RADIUS {
            return Err(LightError::Radius);
        }
        Ok((at, radius.into()))
    }
}

/// A level that is not what the cells around give.
#[derive(Serialize, Debug)]
struct Wrong {
    at: [i32; 3],
    of: &'static str,
    has: u8,
    should: u8,
}

impl From<&WrongLight> for Wrong {
    fn from(wrong: &WrongLight) -> Self {
        let BlockPos { x, y, z } = wrong.at;
        Self {
            at: [x, y, z],
            of: CHANNELS.get(wrong.channel).copied().unwrap_or("?"),
            has: wrong.has,
            should: wrong.should,
        }
    }
}

#[derive(Serialize, Debug)]
struct Check {
    radius: i32,
    cells: usize,
    wrong: usize,
    first: Vec<Wrong>,
}

impl Check {
    fn of(radius: i32, check: &LightCheck) -> Self {
        Self {
            radius,
            cells: check.cells,
            wrong: check.wrong,
            first: check.first.iter().map(Wrong::from).collect(),
        }
    }
}

#[derive(Serialize, Debug)]
struct Answer {
    cell: CellLight,
    creatures: Option<u8>,
    check: Check,
    awaited: u64,
}

fn light(
    In(params): In<Option<Value>>,
    lit: Lit<'_>,
    reports: Option<Res<'_, BlockReports>>,
) -> BrpResult {
    let params: Params = parse_params(params)?;
    let (at, radius) = params.place()?;
    let not_lit = LightError::NotLit(at.x, at.y, at.z);
    let (cell, check) = lit
        .of(at)
        .zip(lit.check(at, radius, MOST_WRONG))
        .ok_or(not_lit)?;
    let creatures = reports.and_then(|reports| reports.light());
    to_result(&Answer {
        cell,
        creatures: creatures
            .filter(|(stands, _)| *stands == at)
            .map(|(_, level)| level),
        check: Check::of(radius, &check),
        awaited: lit.awaited(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_in_the_world_is_asked_for_and_no_farther_than_the_most() {
        let place = |params: &str| {
            let params: Params = serde_json::from_str(params).unwrap();
            params.place()
        };
        let at = BlockPos::new(3, -1, 64);
        assert_eq!(place(r#"{"block": [3, -1, 64]}"#), Ok((at, 8)));
        assert_eq!(
            place(r#"{"block": [3, -1, 64], "radius": 16}"#),
            Ok((at, 16))
        );
        assert_eq!(
            place(r#"{"block": [3, -1, 64], "radius": 17}"#),
            Err(LightError::Radius)
        );
        let far = format!(r#"{{"block": [{}, 0, 0]}}"#, i32::MAX);
        assert_eq!(place(&far), Err(LightError::Outside));
        assert!(serde_json::from_str::<Params>("{}").is_err());
    }
}
