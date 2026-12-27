//! `/gauge <name> [value]` (capability `mossholm.gauge`, a cheat; ADR 0086): what the issuer's own
//! player has of a gauge, or sets it. The gauge is named by its full name, or by the part after the
//! pack when one gauge alone has it; the value is brought within its bounds. A dead player's is read
//! only.

use bevy::prelude::*;
use game_protocol::ReplyText;
use game_sim::GaugeNames;
use lightyear::prelude::ControlledBy;

use super::{AppCommandExt, CommandCall, CommandResult};
use crate::command::{ArgKind, ArgSpec, ArgValue, CommandSpec};
use crate::gauges::{Dead, GaugeRules, PlayerGauges};
use crate::roles::GAUGE;
use crate::session::{LinkIdentity, Sessions};
use crate::world::WorldClock;

/// The furthest from 0 a value may be asked for: the furthest a gauge's bound may be.
const FURTHEST: i64 = game_content::gauges::MAX_GAUGE_VALUE as i64 / 1000;

pub(super) fn register(app: &mut App) {
    app.add_command(
        CommandSpec {
            name: "gauge".to_owned(),
            description: "Read or set one of your gauges".to_owned(),
            capability: GAUGE.to_owned(),
            args: vec![
                ArgSpec::required("name", ArgKind::Word),
                ArgSpec::optional(
                    "value",
                    ArgKind::Integer {
                        min: -FURTHEST,
                        max: FURTHEST,
                    },
                ),
            ],
        },
        gauge,
    );
}

fn gauge(
    In(call): In<CommandCall>,
    sessions: Res<'_, Sessions>,
    links: Query<'_, '_, &LinkIdentity>,
    mut players: Query<'_, '_, (&ControlledBy, &mut PlayerGauges, Has<Dead>)>,
    (rules, names): (Option<Res<'_, GaugeRules>>, Option<Res<'_, GaugeNames>>),
    clock: Res<'_, WorldClock>,
) -> CommandResult {
    let Some(ArgValue::Word(name)) = call.args.first() else {
        return Err(ReplyText::new("mossholm.gauge.unknown", &[""]));
    };
    let unknown = || ReplyText::new("mossholm.gauge.unknown", &[name]);
    let (rules, names) = rules.zip(names).ok_or_else(unknown)?;
    let number = names.named(name).ok_or_else(unknown)?;
    let no_player = || ReplyText::new("mossholm.gauge.no_player", &[]);
    let link = call.link().ok_or_else(no_player)?;
    let entity = sessions
        .player_of_link(link, links.get(link).ok(), |entity| {
            players.get(entity).ok().map(|(owner, ..)| owner.owner)
        })
        .ok_or_else(no_player)?;
    let (_, mut gauges, dead) = players.get_mut(entity).map_err(|_| no_player())?;
    let now = clock.ticks();
    let (key, value) = match call.args.get(1) {
        // What it comes back with is not its own to choose.
        Some(&ArgValue::Integer(_)) if dead => {
            return Err(ReplyText::new("mossholm.gauge.dead", &[]));
        }
        Some(&ArgValue::Integer(asked)) => {
            // Within `FURTHEST`: a value in thousandths fits.
            let asked = i32::try_from(asked.saturating_mul(1000)).map_err(|_| unknown())?;
            ("mossholm.gauge.set", gauges.set(&rules, number, asked, now))
        }
        _ => ("mossholm.gauge.is", gauges.value(&rules, number, now)),
    };
    let value = value.ok_or_else(unknown)?;
    Ok(ReplyText::new(key, &[name, &shown(value)]))
}

/// A value in thousandths as a person reads it: `12`, `12.5`, `-0.25`.
fn shown(value: i32) -> String {
    let (whole, part) = (value.unsigned_abs() / 1000, value.unsigned_abs() % 1000);
    let sign = if value < 0 { "-" } else { "" };
    if part == 0 {
        return format!("{sign}{whole}");
    }
    let part = format!("{part:03}");
    format!("{sign}{whole}.{}", part.trim_end_matches('0'))
}

#[cfg(test)]
mod tests;
