//! `game/sounds`: what is heard, for who cannot hear it. `card`: the sound card is open (never without a
//! window: what would be heard is then still followed). `room`: how open the place is and how much air is
//! around, 0 to 1 both, and the fluid the ear is in. `decoded_mib`: the recordings held decoded. `now`:
//! each sound that is heard; `recent`: those started of late, the last one last, with what was heard of them as they started. No parameter.

use bevy::prelude::*;
use bevy_remote::BrpResult;
use game_sim::Blocks;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{add_method, parse_params, to_result};
use crate::sounds::looks::Files;
use crate::sounds::places::Surroundings;
use crate::sounds::speaker::Speaker;
use crate::sounds::voices::{Told, Voices};

pub const METHOD: &str = "game/sounds";

pub fn plugin(app: &mut App) {
    add_method(app, METHOD, sounds);
}

#[derive(Deserialize, Debug, Clone, PartialEq, Default)]
#[serde(deny_unknown_fields)]
struct Params {}

#[derive(Serialize, Debug)]
struct Answer {
    card: bool,
    room: Room,
    /// The recordings held decoded.
    decoded_mib: f64,
    now: Vec<One>,
    recent: Vec<One>,
}

#[derive(Serialize, Debug)]
struct Room {
    open: f32,
    size: f32,
    fluid: Option<String>,
}

#[derive(Serialize, Debug)]
struct One {
    sound: String,
    file: String,
    category: String,
    goes_on: bool,
    /// Where it is; null for what is all around.
    at: Option<[f32; 3]>,
    /// Where it is heard from: elsewhere when it comes through an opening.
    heard_at: Option<[f32; 3]>,
    loud: f32,
    /// The highest tones left, in hertz.
    tones: f32,
    /// How much comes back after a short while, a longer one and the longest.
    echo: [f32; 3],
    /// Seconds since the game began.
    started_s: f64,
}

impl From<&Told> for One {
    fn from(told: &Told) -> Self {
        Self {
            sound: told.sound.clone(),
            file: told.file.clone(),
            category: format!("{:?}", told.category).to_lowercase(),
            goes_on: told.goes_on,
            at: told.at.map(|at| at.to_array()),
            heard_at: told.heard.at.map(|at| at.to_array()),
            loud: told.heard.loud,
            tones: told.heard.tones,
            echo: told.heard.echo,
            started_s: told.started_s,
        }
    }
}

fn sounds(
    In(params): In<Option<Value>>,
    voices: Option<Res<'_, Voices>>,
    speaker: Option<Res<'_, Speaker>>,
    around: Option<Res<'_, Surroundings>>,
    blocks: Option<Res<'_, Blocks>>,
    files: Option<Res<'_, Files>>,
) -> BrpResult {
    parse_params::<Params>(params)?;
    let fluid = || {
        let fluid = around.as_ref()?.fluid?;
        Some(blocks?.0.name(fluid)?.to_owned())
    };
    let room = around.as_ref().map(|around| &around.room);
    let voices = voices.as_deref();
    to_result(&Answer {
        card: speaker.is_some_and(|speaker| speaker.is_open()),
        room: Room {
            open: room.map_or(1.0, |room| room.open),
            size: room.map_or(0.0, |room| room.size),
            fluid: fluid(),
        },
        decoded_mib: files.map_or(0.0, |files| files.0.held() as f64 / (1024.0 * 1024.0)),
        now: voices.map_or_else(Vec::new, |voices| {
            voices.now().map(|told| One::from(&told)).collect()
        }),
        recent: voices.map_or_else(Vec::new, |voices| {
            voices.recent.iter().map(One::from).collect()
        }),
    })
}
