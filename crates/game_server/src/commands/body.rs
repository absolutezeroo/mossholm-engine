//! `/body [name]` (capability `mossholm.body`, a cheat; ADR 0055): the issuer's player takes another
//! of the packs' bodies, or the players' own again without a name. Taken only where it fits, at the
//! same feet: nothing is pushed or lifted, and a box enlarged into a wall could walk through it
//! (`game_sim::move_aabb` ignores what the box already overlaps). It goes with the right
//! (`session::follow_rights`). Not saved: a player that comes back has the players' body, lifted
//! if it only fitted there in a smaller one.

use bevy::prelude::*;
use game_protocol::ReplyText;
use game_sim::{Blocks, Bodies, BodyState, SimPos, VoxelWorld};
use lightyear::prelude::ControlledBy;

use super::{AppCommandExt, CommandCall, CommandResult};
use crate::command::{ArgKind, ArgSpec, ArgValue, CommandSpec};
use crate::roles::BODY;
use crate::session::{LinkIdentity, Placing, Sessions, posture_at};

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
type Held<'a> = (
    &'a SimPos,
    &'a mut BodyState,
    &'a ControlledBy,
    Has<Placing>,
);

/// Commands run after the tick is simulated, so the change is one of the state its owner predicts
/// from: one correction, as for the abilities.
fn body(
    In(call): In<CommandCall>,
    sessions: Res<'_, Sessions>,
    links: Query<'_, '_, &LinkIdentity>,
    mut players: Query<'_, '_, Held<'_>>,
    (world, blocks, bodies): (Res<'_, VoxelWorld>, Res<'_, Blocks>, Res<'_, Bodies>),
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
    let link = call.link().ok_or_else(no_player)?;
    let entity = sessions
        .player_of_link(link, links.get(link).ok(), |entity| {
            players.get(entity).ok().map(|(_, _, owner, _)| owner.owner)
        })
        .ok_or_else(no_player)?;
    let (pos, mut held, _, placing) = players.get_mut(entity).map_err(|_| no_player())?;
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
        .then(|| posture_at(&world, &blocks, bodies.motion(Some(&taken)), pos.0))
        .flatten()
        .ok_or_else(|| ReplyText::new("mossholm.body.no_room", &[]))?;
    *held = BodyState { posture, ..taken };
    Ok(reply)
}

#[cfg(test)]
mod tests;
