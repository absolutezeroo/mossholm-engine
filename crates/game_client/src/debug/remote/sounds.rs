//! `game/sounds`: what is heard, for who cannot hear it. `card`: the sound card is open (never without a
//! window: what would be heard is then still followed). `room`: how open the place is and how much air is
//! around, 0 to 1 both, and the fluid the ear is in. `decoded_mib`: the recordings held decoded. `now`:
//! each sound that is heard; `recent`: those started of late, the last one last, with what was heard of them as they started.
//! `unheard`: the last ones that were to start and are not heard, the latest first, and those that should go
//! on, each with why; `counts`: how many there were since the world was entered, by why; `warnings_lost`: how
//! many of those that warn found no room; `twice`: how many the server told of and the client had started
//! too. No parameter.

use std::collections::BTreeMap;

use bevy::prelude::*;
use bevy_remote::BrpResult;
use game_sim::Blocks;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{add_method, parse_params, to_result};
use crate::sounds::looks::Files;
use crate::sounds::places::Surroundings;
use crate::sounds::speaker::Speaker;
use crate::sounds::voices::{Missed, Told, Unheard, Voices};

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
    unheard: Vec<NotHeard>,
    counts: BTreeMap<&'static str, u64>,
    warnings_lost: u64,
    twice: u64,
    last_twice: Option<String>,
}

#[derive(Serialize, Debug)]
struct NotHeard {
    sound: String,
    at: Option<[f32; 3]>,
    why: &'static str,
    /// It should go on, and is asked for at each frame.
    goes_on: bool,
    /// Seconds since the game began.
    when_s: f64,
}

impl NotHeard {
    fn of(missed: &Missed, goes_on: bool) -> Self {
        Self {
            sound: missed.sound.name.clone(),
            at: missed.at.map(|at| at.to_array()),
            why: missed.why.words(),
            goes_on,
            when_s: missed.when_s,
        }
    }
}

/// What makes it as loud as it is: `loud` is their product.
#[derive(Serialize, Debug)]
struct Shares {
    asked: f32,
    distance: f32,
    between: f32,
    setting: f32,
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
    /// The server told of it.
    from_server: bool,
    /// Room is kept for it.
    warns: bool,
    /// Where it is; null for what is all around.
    at: Option<[f32; 3]>,
    /// Where it is heard from: elsewhere when it comes through an opening.
    heard_at: Option<[f32; 3]>,
    loud: f32,
    shares: Shares,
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
            from_server: told.from_server,
            warns: told.warns,
            at: told.at.map(|at| at.to_array()),
            heard_at: told.heard.at.map(|at| at.to_array()),
            loud: told.heard.loud,
            shares: Shares {
                asked: told.shares.asked,
                distance: told.shares.distance,
                between: told.shares.between,
                setting: told.shares.setting,
            },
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
    let unheard = voices.map(Voices::unheard);
    let (twice, last_twice) = unheard.map_or((0, None), |unheard| unheard.twice());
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
        unheard: unheard.map_or_else(Vec::new, |unheard| {
            let going = unheard.going().iter();
            let last = unheard.last();
            (going.map(|one| NotHeard::of(one, true)))
                .chain(last.map(|one| NotHeard::of(one, false)))
                .collect()
        }),
        counts: unheard.map_or_else(BTreeMap::new, |unheard| {
            let counts = unheard.counts();
            counts.map(|(why, count)| (why.words(), count)).collect()
        }),
        warnings_lost: unheard.map_or(0, Unheard::warnings),
        twice,
        last_twice: last_twice.map(str::to_owned),
    })
}
