//! `/harm <name> [amount]` (capability `mossholm.gauge`, a cheat; ADR 0086): harms the issuer's own
//! player, 1 without an amount. The harm is named by its full name, or by the part after the pack when
//! one harm alone has it. It takes from its gauge even where players build freely, whom every other harm
//! spares: that is every world whose cheats are allowed. A dead player alone takes nothing.

use bevy::prelude::*;
use game_protocol::ReplyText;
use lightyear::prelude::ControlledBy;

use super::{AppCommandExt, CommandCall, CommandResult};
use crate::command::{ArgKind, ArgSpec, ArgValue, CommandSpec};
use crate::gauges::{BodyRules, Dead, GaugeRules, PlayerGauges};
use crate::roles::GAUGE;
use crate::session::{LinkIdentity, Sessions};
use crate::world::WorldClock;

/// The most one asks for: the furthest a gauge's bound may be.
const MOST: i64 = game_content::gauges::MAX_GAUGE_VALUE as i64 / 1000;

pub(super) fn register(app: &mut App) {
    app.add_command(
        CommandSpec {
            name: "harm".to_owned(),
            description: "Harm yourself".to_owned(),
            capability: GAUGE.to_owned(),
            args: vec![
                ArgSpec::required("name", ArgKind::Word),
                ArgSpec::optional("amount", ArgKind::Integer { min: 1, max: MOST }),
            ],
        },
        harm,
    );
}

fn harm(
    In(call): In<CommandCall>,
    sessions: Res<'_, Sessions>,
    links: Query<'_, '_, &LinkIdentity>,
    mut players: Query<'_, '_, (&ControlledBy, &mut PlayerGauges, Has<Dead>)>,
    (rules, bodies): (Option<Res<'_, GaugeRules>>, Option<Res<'_, BodyRules>>),
    clock: Res<'_, WorldClock>,
) -> CommandResult {
    let Some(ArgValue::Word(name)) = call.args.first() else {
        return Err(ReplyText::new("mossholm.harm.unknown", &[""]));
    };
    let unknown = || ReplyText::new("mossholm.harm.unknown", &[name]);
    let (rules, bodies) = rules.zip(bodies).ok_or_else(unknown)?;
    let kind = bodies.touch.named(name).ok_or_else(unknown)?;
    let no_player = || ReplyText::new("mossholm.gauge.no_player", &[]);
    let link = call.link().ok_or_else(no_player)?;
    let entity = sessions
        .player_of_link(link, links.get(link).ok(), |entity| {
            players.get(entity).ok().map(|(owner, ..)| owner.owner)
        })
        .ok_or_else(no_player)?;
    let (_, mut gauges, dead) = players.get_mut(entity).map_err(|_| no_player())?;
    let asked = match call.args.get(1) {
        Some(&ArgValue::Integer(asked)) => asked,
        _ => 1,
    };
    // Within `MOST`: an amount in thousandths fits.
    let amount = i32::try_from(asked.saturating_mul(1000)).map_err(|_| unknown())?;
    let took = !dead && gauges.harm((&bodies, &rules), kind, amount, clock.ticks());
    let key = if took {
        "mossholm.harm.done"
    } else {
        "mossholm.harm.spared"
    };
    Ok(ReplyText::new(key, &[name, &asked.to_string()]))
}

#[cfg(test)]
mod tests;
