//! `/vitals [gauge]` (capability `mossholm.trace`): what the issuer's own gauges do and why
//! (`crate::gauges::Explains`): how fast each goes, what it does that they ask about, its statuses, what it
//! resists, and what last struck it. With a gauge, each thing that moves it or would. The gauge is named as
//! for `/gauge`.
//!
//! It changes nothing: a right of its own, an admin's, since a gauge may be kept from its player.

use bevy::prelude::*;
use game_protocol::ReplyText;
use game_sim::{GaugeNames, Statuses, Tick};
use lightyear::prelude::ControlledBy;

use super::why::pieces;
use super::{AppCommandExt, CommandCall, CommandResult};
use crate::command::{ArgKind, ArgSpec, ArgValue, CommandSpec};
use crate::gauges::{BodyRules, Dead, Explains, GaugeRules, Moment, PlayerGauges};
use crate::roles::TRACE;
use crate::session::{LinkIdentity, Sessions};
use crate::world::WorldClock;

pub(super) fn register(app: &mut App) {
    app.add_command(
        CommandSpec {
            name: "vitals".to_owned(),
            description: "Say what your gauges do and why, and what last struck you".to_owned(),
            capability: TRACE.to_owned(),
            args: vec![ArgSpec::optional("gauge", ArgKind::Word)],
        },
        vitals,
    );
}

/// A player and all that its gauges go by.
type Asking = (
    &'static ControlledBy,
    &'static PlayerGauges,
    Option<&'static Statuses>,
    Has<Dead>,
);

fn vitals(
    In(call): In<CommandCall>,
    sessions: Res<'_, Sessions>,
    links: Query<'_, '_, &LinkIdentity>,
    players: Query<'_, '_, Asking>,
    (rules, names, bodies): (
        Option<Res<'_, GaugeRules>>,
        Option<Res<'_, GaugeNames>>,
        Option<Res<'_, BodyRules>>,
    ),
    (clock, tick): (Res<'_, WorldClock>, Option<Res<'_, Tick>>),
) -> CommandResult {
    let no_player = || ReplyText::new("mossholm.gauge.no_player", &[]);
    let link = call.link().ok_or_else(no_player)?;
    let player = sessions.player_of_link(link, links.get(link).ok(), |entity| {
        players.get(entity).ok().map(|(owner, ..)| owner.owner)
    });
    let player = player.and_then(|player| players.get(player).ok());
    let (_, gauges, statuses, dead) = player.ok_or_else(no_player)?;
    let (Some(rules), Some(names), Some(bodies), Some(tick)) = (rules, names, bodies, tick) else {
        return Err(no_player());
    };
    let explains = Explains {
        names: &names,
        rules: &rules,
        bodies: &bodies,
        gauges,
        statuses,
        dead,
        at: Moment::after(*tick, *clock),
    };
    let lines = match call.args.first() {
        Some(ArgValue::Word(name)) => {
            let unknown = || ReplyText::new("mossholm.gauge.unknown", &[name]);
            explains.one(names.named(name).ok_or_else(unknown)?)
        }
        _ => explains.all(),
    };
    let pieces = pieces(&lines.join("; "));
    let pieces: Vec<&str> = pieces.iter().map(String::as_str).collect();
    Ok(ReplyText::new("mossholm.vitals.said", &pieces))
}
