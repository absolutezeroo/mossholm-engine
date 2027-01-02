//! `/body [name]` (capability `mossholm.body`, a cheat; ADR 0055): the issuer's player takes another
//! of the packs' bodies, or the players' own again without a name. Taken only where it fits, at the
//! same feet: nothing is pushed or lifted, and a box enlarged into a wall could walk through it
//! (`game_sim::move_aabb` ignores what the box already overlaps). It goes with the right
//! (`joining::follow_rights`). Not saved: a player that comes back has the players' body, lifted
//! if it only fitted there in a smaller one.

use bevy::prelude::*;
use game_protocol::ReplyText;
use game_sim::{Blocks, Bodies, BodyState, SimPos};

use super::{AppCommandExt, CommandCall, CommandResult, OwnPlayer};
use crate::command::{ArgKind, ArgSpec, ArgValue, CommandSpec};
use crate::realm::{RealmBlocks, Realms};
use crate::roles::BODY;
use crate::session::{Placing, posture_at};

pub(super) fn register(app: &mut App) {
    app.add_command(
        CommandSpec {
            name: "body".to_owned(),
            description: "Take another body, or the players' own without a name".to_owned(),
            capability: BODY.to_owned(),
            args: vec![ArgSpec::optional("name", ArgKind::Word)],
        },
        body,
    );
}

/// The issuer's own player, its feet, its body, and whether it is still being placed.
type Held<'a> = (&'a SimPos, &'a mut BodyState, Has<Placing>);

/// Commands run after the tick is simulated, so the change is one of the state its owner predicts
/// from: one correction, as for the abilities.
fn body(
    In(call): In<CommandCall>,
    own: OwnPlayer<'_, '_>,
    mut players: Query<'_, '_, Held<'_>>,
    worlds: Realms<'_, '_, &'static RealmBlocks>,
    (blocks, bodies): (Res<'_, Blocks>, Res<'_, Bodies>),
) -> CommandResult {
    let (next, reply) = match call.args.first() {
        Some(ArgValue::Word(name)) => (
            bodies
                .named(name)
                .ok_or_else(|| ReplyText::new("mossholm.body.unknown", &[name]))?,
            ReplyText::new("mossholm.body.taken", &[name]),
        ),
        _ => (
            bodies.players().body,
            ReplyText::new("mossholm.body.players", &[]),
        ),
    };
    let no_player = || ReplyText::new("mossholm.body.no_player", &[]);
    let entity = own.of(&call).ok_or_else(no_player)?;
    let (pos, mut held, placing) = players.get_mut(entity).map_err(|_| no_player())?;
    if held.body == next {
        return Ok(reply);
    }
    // One in blocks (noclipping, or still being placed) takes no other body there: it would have to
    // be rescued if the new one may not stay.
    let taken = BodyState {
        body: next,
        ..BodyState::default()
    };
    let posture = (!placing)
        .then(|| worlds.get(own.realm(&call)))
        .flatten()
        .and_then(|world| posture_at(world, &blocks, bodies.motion(Some(&taken)), pos.0))
        .ok_or_else(|| ReplyText::new("mossholm.body.no_room", &[]))?;
    *held = BodyState { posture, ..taken };
    Ok(reply)
}

#[cfg(test)]
mod tests;
