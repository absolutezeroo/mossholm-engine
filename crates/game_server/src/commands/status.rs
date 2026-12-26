//! `/status <name> [seconds]` (capability `mossholm.gauge`, a cheat; ADR 0086): gives the issuer's own
//! player a status, for as long as its file says without a time; 0 takes it off. The status is named by
//! its full name, or by the part after the pack when one status alone has it.

use bevy::prelude::*;
use game_protocol::ReplyText;
use game_sim::{Statuses, Tick, status_ticks};
use lightyear::prelude::ControlledBy;

use super::{AppCommandExt, CommandCall, CommandResult};
use crate::command::{ArgKind, ArgSpec, ArgValue, CommandSpec};
use crate::gauges::{BodyRules, Dead, GaugeRules, Lasting, Moment, PlayerGauges};
use crate::roles::GAUGE;
use crate::session::{LinkIdentity, Sessions};
use crate::world::WorldClock;

/// The longest one asks for, in seconds: what a file may say.
const LONGEST: i64 = game_content::statuses::MAX_STATUS_MS as i64 / 1000;

pub(super) fn register(app: &mut App) {
    app.add_command(
        CommandSpec {
            name: "status".to_owned(),
            description: "Give yourself a status, or take it off".to_owned(),
            capability: GAUGE.to_owned(),
            args: vec![
                ArgSpec::required("name", ArgKind::Word),
                ArgSpec::optional(
                    "seconds",
                    ArgKind::Integer {
                        min: 0,
                        max: LONGEST,
                    },
                ),
            ],
        },
        status,
    );
}

fn status(
    In(call): In<CommandCall>,
    sessions: Res<'_, Sessions>,
    links: Query<'_, '_, &LinkIdentity>,
    mut players: Query<'_, '_, (&ControlledBy, &mut PlayerGauges, &mut Statuses, Has<Dead>)>,
    (rules, bodies): (Option<Res<'_, GaugeRules>>, Option<Res<'_, BodyRules>>),
    (clock, tick): (Res<'_, WorldClock>, Res<'_, Tick>),
) -> CommandResult {
    let Some(ArgValue::Word(name)) = call.args.first() else {
        return Err(ReplyText::new("mossholm.status.unknown", &[""]));
    };
    let unknown = || ReplyText::new("mossholm.status.unknown", &[name]);
    let (rules, bodies) = rules.zip(bodies).ok_or_else(unknown)?;
    let kind = bodies.statuses.named(name).ok_or_else(unknown)?;
    let no_player = || ReplyText::new("mossholm.gauge.no_player", &[]);
    let link = call.link().ok_or_else(no_player)?;
    let entity = sessions
        .player_of_link(link, links.get(link).ok(), |entity| {
            players.get(entity).ok().map(|(owner, ..)| owner.owner)
        })
        .ok_or_else(no_player)?;
    let (_, mut gauges, mut statuses, dead) = players.get_mut(entity).map_err(|_| no_player())?;
    if dead {
        return Err(ReplyText::new("mossholm.gauge.dead", &[]));
    }
    let mut lasting = Lasting {
        bodies: &bodies,
        rules: &rules,
        gauges: &mut gauges,
        statuses: &mut statuses,
        at: Moment::after(*tick, *clock),
    };
    let asked = match call.args.get(1) {
        // Within `LONGEST`: one in milliseconds fits.
        Some(&ArgValue::Integer(asked)) => {
            Some(u32::try_from(asked.saturating_mul(1000)).map_err(|_| unknown())?)
        }
        _ => None,
    };
    let key = if asked == Some(0) {
        if lasting.end(kind) {
            "mossholm.status.ended"
        } else {
            "mossholm.status.none"
        }
    } else if lasting.give(kind, asked.map(status_ticks)) {
        "mossholm.status.given"
    } else {
        "mossholm.status.kept"
    };
    Ok(ReplyText::new(key, &[name]))
}

#[cfg(test)]
mod tests;
