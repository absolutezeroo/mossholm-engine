//! `/weather` (capability `mossholm.weather`, a cheat; ADR 0081): says what weather it is, or chooses
//! it. `set` takes the name of a weather of the world's sky, whole or without its pack where one alone
//! ends so, and how many seconds it holds, for ever when left out; `free` lets the weather go on by
//! itself; `follow` undoes all that in a realm. What it was before stays: only what comes changes.

use crate::realm::{EachOwn, Realms};
use bevy::prelude::*;
use game_content::skies::SkyRules;
use game_persistence::MetaKey;
use game_protocol::{MAX_REPLY_ARG_BYTES, ReplyText};
use game_sim::{Skies, TICK_HZ};

use super::follow::{FOLLOW, follow};
use super::{AppCommandExt, CommandCall, CommandResult, OwnPlayer};
use crate::command::{ArgKind, ArgSpec, ArgValue, CommandSpec};
use crate::roles::WEATHER;
use crate::skies::{MAX_FORCED, RealmSky, Refused, WorldWeather};
use crate::world::{ChunkSaves, WorldClock};

/// What `/weather` does, the place of the first word being the constant below.
const ACTIONS: [&str; 3] = ["set", "free", FOLLOW];
const SET: usize = 0;
const FOLLOWS: usize = 2;

/// The longest one may ask for: a week.
const MOST_SECONDS: i64 = 7 * 24 * 60 * 60;

pub(super) fn register(app: &mut App) {
    let actions = ACTIONS.map(str::to_owned).to_vec();
    let seconds = ArgKind::Integer {
        min: 1,
        max: MOST_SECONDS,
    };
    app.add_command(
        CommandSpec {
            name: "weather".to_owned(),
            description: "Say the weather, choose it, or let it go on by itself".to_owned(),
            capability: WEATHER.to_owned(),
            args: vec![
                ArgSpec::optional("action", ArgKind::Choice(actions)),
                ArgSpec::optional("weather", ArgKind::Word),
                ArgSpec::optional("seconds", seconds),
            ],
        },
        weather,
    );
}

fn weather(
    In(call): In<CommandCall>,
    clock: Res<'_, WorldClock>,
    skies: Option<Res<'_, Skies>>,
    (own, of_realms): (OwnPlayer<'_, '_>, Realms<'_, '_, Option<&'static RealmSky>>),
    mut weathers: EachOwn<'_, '_, WorldWeather>,
    (mut saves, mut commands): (ResMut<'_, ChunkSaves>, Commands<'_, '_>),
) -> CommandResult {
    let now = clock.ticks();
    let realm = own.realm(&call);
    if call.args.first() == Some(&ArgValue::Choice(FOLLOWS)) {
        return follow(&mut commands, &mut saves, realm, MetaKey::Weather);
    }
    let none = || ReplyText::new("mossholm.weather.none", &[]);
    let sky = of_realms.get(realm).flatten().copied().unwrap_or_default();
    let sky = skies.as_deref().and_then(|skies| sky.rules(skies));
    let (_, rules) = sky.ok_or_else(none)?;
    let mut weather = weathers.get_mut(realm).ok_or_else(none)?;
    if weather.at(rules, now).is_none() {
        return Err(none());
    }
    if let Some(&ArgValue::Choice(action)) = call.args.first() {
        let asked = if action == SET {
            let word = match call.args.get(1) {
                Some(ArgValue::Word(word)) => word.as_str(),
                _ => "",
            };
            let lasts = match call.args.get(2) {
                Some(&ArgValue::Integer(seconds)) => u64::try_from(seconds).ok(),
                _ => None,
            };
            let name = named(rules, word).ok_or_else(|| {
                ReplyText::new("mossholm.weather.unknown", &[word, &listed(rules)])
            })?;
            Some((name, lasts.map(|lasts| lasts * u64::from(TICK_HZ))))
        } else {
            None
        };
        weather
            .force(asked, now, (realm, &mut saves))
            .map_err(|refused| match refused {
                Refused::Halted => ReplyText::new("mossholm.saves.halted", &[]),
                Refused::Full => {
                    ReplyText::new("mossholm.weather.too_many", &[&MAX_FORCED.to_string()])
                }
            })?;
    }
    let said = said(&weather, rules, now).unwrap_or_else(none);
    // An argument left out is there too, as `Absent`: to ask changes nothing.
    if matches!(call.args.first(), Some(ArgValue::Choice(_))) {
        weathers.is_its_own(realm);
    }
    Ok(said)
}

/// The weather `word` names: whole, or without its pack where one alone ends so.
fn named<'a>(rules: &'a SkyRules, word: &str) -> Option<&'a str> {
    let names = || rules.weathers.iter().map(|(name, _)| name.as_str());
    if let Some(name) = names().find(|name| *name == word) {
        return Some(name);
    }
    let mut found = names().filter(|name| {
        let stem = name.split_once(':').map(|(_, stem)| stem);
        stem == Some(word)
    });
    let name = found.next()?;
    found.next().is_none().then_some(name)
}

/// The weathers of `rules`, each as short as [`named`] takes it back, as many as a reply holds.
fn listed(rules: &SkyRules) -> String {
    const MORE: &str = "...";
    const NEXT: &str = ", ";
    let mut list = String::new();
    for (name, _) in &rules.weathers {
        let stem = name.split_once(':').map_or(&**name, |(_, stem)| stem);
        let alone = named(rules, stem) == Some(name);
        let said = if alone { stem } else { name };
        if list.len() + said.len() + NEXT.len() + MORE.len() > MAX_REPLY_ARG_BYTES {
            return list + MORE;
        }
        list.push_str(said);
        list.push_str(NEXT);
    }
    list.truncate(list.len().saturating_sub(NEXT.len()));
    list
}

/// The weather at `clock`, and the minutes left of it.
fn said(weather: &WorldWeather, rules: &SkyRules, clock: u64) -> Option<ReplyText> {
    let present = weather.at(rules, clock)?;
    let (name, _) = rules.weathers.get(usize::from(present.weather))?;
    let Some(until) = present.until else {
        return Some(ReplyText::new("mossholm.weather.held", &[name]));
    };
    let minutes = until
        .saturating_sub(clock)
        .div_ceil(u64::from(TICK_HZ) * 60);
    let key = if weather.is_forced(rules, clock) {
        "mossholm.weather.asked"
    } else {
        "mossholm.weather.now"
    };
    Some(ReplyText::new(key, &[name, &minutes.to_string()]))
}

#[cfg(test)]
mod tests;
