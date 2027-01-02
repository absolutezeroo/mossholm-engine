//! `/time` (capability `mossholm.time`, a cheat; ADR 0080): says the hour and the day, or moves
//! them. `set` takes an hour (`18:30`, `18.5`) or the name of a part of the day, and always goes
//! forward to the next one, so the number of the day never falls; `skip` goes to the next part;
//! `rate` makes the hours pass faster or slower, `freeze` stops them, `follow` undoes all that in a realm. Only the sky moves: the
//! world's clock, which what grows is counted in, is never touched.

use crate::realm::EachOwn;
use bevy::prelude::*;
use game_persistence::MetaKey;
use game_protocol::ReplyText;
use game_sim::{DAY_HOURS, DayAnchor, HOUR, HOURS_PER_THOUSANDTH, MAX_RATE, NORMAL_RATE, Skies};

use super::follow::{FOLLOW, follow};
use super::{AppCommandExt, CommandCall, CommandResult, OwnPlayer};
use crate::command::{ArgKind, ArgSpec, ArgValue, CommandSpec};
use crate::roles::TIME;
use crate::skies::WorldDay;
use crate::world::{ChunkSaves, WorldClock};

/// What `/time` does, the places of these words being the constants below.
const ACTIONS: [&str; 5] = ["set", "skip", "rate", "freeze", FOLLOW];
const SET: usize = 0;
const SKIP: usize = 1;
const RATE: usize = 2;
const FOLLOWS: usize = 4;

pub(super) fn register(app: &mut App) {
    let actions = ACTIONS.map(str::to_owned).to_vec();
    app.add_command(
        CommandSpec {
            name: "time".to_owned(),
            description: "Say the hour, set it, skip to the next part of the day, change how \
                          fast it passes or stop it"
                .to_owned(),
            capability: TIME.to_owned(),
            args: vec![
                ArgSpec::optional("action", ArgKind::Choice(actions)),
                ArgSpec::optional("value", ArgKind::Word),
            ],
        },
        time,
    );
}

fn time(
    In(call): In<CommandCall>,
    clock: Res<'_, WorldClock>,
    skies: Option<Res<'_, Skies>>,
    (own, mut days): (OwnPlayer<'_, '_>, EachOwn<'_, '_, WorldDay>),
    (mut saves, mut commands): (ResMut<'_, ChunkSaves>, Commands<'_, '_>),
) -> CommandResult {
    let now = clock.ticks();
    let realm = own.realm(&call);
    let fixed = || ReplyText::new("mossholm.time.fixed", &[]);
    let mut day = days.get_mut(realm).ok_or_else(fixed)?;
    let Some(&ArgValue::Choice(action)) = call.args.first() else {
        return Ok(said(day.anchor(), now));
    };
    if action == FOLLOWS {
        return follow(&mut commands, &mut saves, realm, MetaKey::DayAnchor);
    }
    let value = match call.args.get(1) {
        Some(ArgValue::Word(word)) => word.as_str(),
        _ => "",
    };
    if day.anchor().parts.parts().is_empty() {
        return Err(fixed());
    }
    let names: Vec<&str> = (skies.as_deref())
        .and_then(|skies| skies.world())
        .map(|(_, rules)| rules.parts.iter().map(|part| part.name.as_str()).collect())
        .unwrap_or_default();
    let anchor = day.anchor();
    let next = match action {
        SET => {
            let hour = (names.iter().position(|name| *name == value))
                .and_then(|index| hour_of(anchor, index))
                .or_else(|| hour(value))
                .ok_or_else(|| {
                    let names = names.join(", ");
                    ReplyText::new("mossholm.time.not_an_hour", &[value, &names])
                })?;
            anchor.forward_to(now, hour)
        }
        SKIP => {
            let part = anchor.parts.part_at(anchor.moment(now).ticks);
            let next = part.map_or(0, |part| (part + 1) % anchor.parts.parts().len());
            anchor.forward_to(now, hour_of(anchor, next).unwrap_or_default())
        }
        RATE => {
            let rate = thousandths(value)
                .map(|times| u64::from(times) * u64::from(NORMAL_RATE) / 1_000)
                .and_then(|rate| u32::try_from(rate).ok())
                .filter(|rate| *rate <= MAX_RATE)
                .ok_or_else(|| {
                    let most = (MAX_RATE / NORMAL_RATE).to_string();
                    ReplyText::new("mossholm.time.not_a_rate", &[value, &most])
                })?;
            anchor.at_rate(now, rate)
        }
        _ => anchor.at_rate(now, 0),
    };
    let reply = if action == RATE && next.rate != 0 {
        ReplyText::new("mossholm.time.rate", &[value])
    } else {
        said(&next, now)
    };
    if !day.change(next, realm, &mut saves) {
        return Err(ReplyText::new("mossholm.saves.halted", &[]));
    }
    days.is_its_own(realm);
    Ok(reply)
}

/// The hour and the day at `clock`, days from 1 as people count them.
fn said(anchor: &DayAnchor, clock: u64) -> ReplyText {
    // At most a day's: far under what a `u32` holds.
    let minutes = anchor.hour(clock) * 60 / HOUR;
    let hour = format!("{:02}:{:02}", minutes / 60, minutes % 60);
    let day = (u64::from(anchor.moment(clock).day) + 1).to_string();
    let key = if anchor.rate == 0 {
        "mossholm.time.stopped"
    } else {
        "mossholm.time.now"
    };
    ReplyText::new(key, &[&hour, &day])
}

/// The hour part number `index` begins at.
fn hour_of(anchor: &DayAnchor, index: usize) -> Option<u32> {
    let part = anchor.parts.parts().get(index)?;
    Some(u32::from(part.from) * HOURS_PER_THOUSANDTH)
}

/// An hour of the clock as people write one: `18`, `18.5` or `18:30`.
fn hour(text: &str) -> Option<u32> {
    let hour = match text.split_once(':') {
        Some((hours, minutes)) => {
            let minutes = whole(minutes).filter(|minutes| *minutes < 60)?;
            // Up: down, it would be read again as the minute before.
            whole(hours)?
                .checked_mul(HOUR)?
                .checked_add((minutes * HOUR).div_ceil(60))?
        }
        None => thousandths(text)?.checked_mul(HOURS_PER_THOUSANDTH)?,
    };
    (hour < DAY_HOURS).then_some(hour)
}

/// A decimal number of at most three digits after its point, in thousandths.
fn thousandths(text: &str) -> Option<u32> {
    let (units, rest) = text.split_once('.').unwrap_or((text, "0"));
    if rest.len() > 3 {
        return None;
    }
    let scale = [1_000, 100, 10, 1].get(rest.len())?;
    whole(units)?
        .checked_mul(1_000)?
        .checked_add(whole(rest)? * scale)
}

/// Digits alone, few enough to be a number here.
fn whole(text: &str) -> Option<u32> {
    let digits = !text.is_empty() && text.len() <= 6 && text.bytes().all(|b| b.is_ascii_digit());
    digits.then(|| text.parse().ok()).flatten()
}

#[cfg(test)]
mod tests;
