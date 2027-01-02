//! `/why [x y z]` (capability `mossholm.trace`): why the block aimed at, or the one there, did what it
//! did: what it hears and waits for, its last decisions and what they follow from
//! (`crate::explain`). Asking has the place watched for a few minutes, so the first answer often says
//! only what the block is now: do the thing again, and ask again. It ends with the light that creatures go by
//! there, which is not the one that is drawn.
//!
//! A creature nearer than the block aimed at is told of in its place: what it does, what it weighs, what it
//! needs and whom it knows (`Creatures::why`).
//!
//! It changes nothing, but tells of a cell however far: a right of its own, an admin's.

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use game_persistence::RealmId;
use game_protocol::{MAX_REPLY_ARG_BYTES, MAX_REPLY_ARGS, MoveInput, ReplyText};
use game_sim::{
    Bodies, BodyState, PlayModes, PlayerInput, PlayerMode, SimPos, Statuses, body_in, hands_of,
    ray_cell,
};
use game_voxel::{BlockPos, SUB_BLOCK_UNITS, raycast::raycast_cells};

use super::{AppCommandExt, CommandCall, CommandResult, OwnPlayer};
use crate::command::{ArgKind, ArgSpec, ArgValue, CommandSpec};
use crate::creatures::{Above, Creatures, Kinds};
use crate::explain::{Explains, ExplainsIn};
use crate::mechanisms::trace::{MechanismTrace, Watcher};
use crate::realm::Realms;
use crate::roles::TRACE;
use crate::session::SessionPlayer;

/// The farthest a block may be, on each axis: past any world.
const FARTHEST: i64 = 1 << 26;

pub(super) fn register(app: &mut App) {
    let (min, max) = (-FARTHEST, FARTHEST);
    let axes = ["x", "y", "z"].map(|axis| ArgSpec::optional(axis, ArgKind::Integer { min, max }));
    app.add_command(
        CommandSpec {
            name: "why".to_owned(),
            description:
                "Say why the block or the creature you aim at, or the block there, did what it did"
                    .to_owned(),
            capability: TRACE.to_owned(),
            args: axes.to_vec(),
        },
        why,
    )
    .add_observer(stop_watching);
}

/// A player who leaves watches no more: their place is free.
fn stop_watching(
    left: On<'_, '_, Remove<SessionPlayer>>,
    players: Query<'_, '_, &SessionPlayer>,
    mut traces: Realms<'_, '_, &'static mut MechanismTrace>,
) {
    let Ok(session) = players.get(left.entity) else {
        return;
    };
    // It may have asked in others than the one it leaves from.
    for &realm in &*traces.numbers() {
        if let Some(mut trace) = traces.get_mut(realm) {
            trace.leave(Watcher::Player(session.player));
        }
    }
}

/// A player who asks: where its eyes are and look, and who it is.
type Asking = (
    &'static SimPos,
    &'static SessionPlayer,
    Option<&'static BodyState>,
    Option<&'static PlayerInput>,
    Option<&'static PlayerMode>,
    Option<&'static Statuses>,
);

/// The creatures and what they live by, where there are any.
#[derive(SystemParam)]
struct Living<'w, 's> {
    creatures: Realms<'w, 's, Option<&'static Creatures>>,
    kinds: Option<Res<'w, Kinds>>,
    above: Above<'w, 's>,
}

impl Living<'_, '_> {
    /// What is said of the creature met first within `reach` blocks by the ray from `eyes` towards `way`.
    fn why(
        &mut self,
        (eyes, way, reach): ([f32; 3], [f32; 3], f32),
        (realm, explains): (RealmId, &ExplainsIn<'_>),
        bodies: &Bodies,
    ) -> Option<String> {
        let (creatures, kinds) = (self.creatures.get(realm)??, self.kinds.as_deref()?);
        let (id, _) = creatures.aimed_at((eyes, way), reach, (kinds, bodies))?;
        let creature = creatures.get(id)?;
        let name = &kinds.get(creature.kind)?.name;
        let land = explains.land(bodies);
        let lines = creatures.why(id, kinds, land, self.above.over(realm))?;
        Some(format!("{}: {}", name.as_str(), lines.join("; ")))
    }
}

/// The reply that says `text`.
fn reply(text: &str) -> CommandResult {
    let pieces = pieces(text);
    let pieces: Vec<&str> = pieces.iter().map(String::as_str).collect();
    Ok(ReplyText::new("mossholm.why.said", &pieces))
}

fn why(
    In(call): In<CommandCall>,
    own: OwnPlayer<'_, '_>,
    players: Query<'_, '_, Asking>,
    (bodies, modes): (Option<Res<'_, Bodies>>, PlayModes<'_>),
    explains: Explains<'_, '_>,
    mut living: Living<'_, '_>,
    mut traces: Realms<'_, '_, &'static mut MechanismTrace>,
) -> CommandResult {
    let refused = |key: &str| ReplyText::new(key, &[]);
    let realm = own.realm(&call);
    let (explains, mut trace) = (explains.of(realm).zip(traces.get_mut(realm)))
        .ok_or_else(|| refused("mossholm.why.not_loaded"))?;
    let player = own.of(&call).and_then(|player| players.get(player).ok());
    let axes: Vec<i32> = (call.args.iter())
        .filter_map(|arg| match arg {
            ArgValue::Integer(axis) => i32::try_from(*axis).ok(),
            _ => None,
        })
        .collect();
    let pos = match *axes.as_slice() {
        [x, y, z] => BlockPos::new(x, y, z),
        [] => {
            let (at, _, body, input, mode, statuses) =
                player.ok_or_else(|| refused("mossholm.why.no_player"))?;
            let bodies = bodies
                .as_deref()
                .ok_or_else(|| refused("mossholm.why.no_player"))?;
            let hands = hands_of(statuses, explains.tick);
            let body = hands.on(body_in(modes.rules(mode), bodies.of(body)));
            let input = input.map_or_else(MoveInput::default, |input| input.0);
            let units = |axis: i32| axis as f32 / SUB_BLOCK_UNITS as f32;
            let eyes = [at.0.x, at.0.y.saturating_add(body.eyes), at.0.z].map(units);
            let reach = units(body.reach);
            let hit = raycast_cells(eyes, look(input), reach, |pos| {
                ray_cell(explains.world, explains.blocks, pos)
            });
            let before = hit.map_or(reach, |hit| hit.distance);
            if let Some(text) = living.why((eyes, look(input), before), (realm, &explains), bodies)
            {
                return reply(&text);
            }
            hit.ok_or_else(|| refused("mossholm.why.nothing"))?.block
        }
        _ => return Err(refused("mossholm.why.place")),
    };
    let Some(cell) = explains.world.cell(pos) else {
        return Err(refused("mossholm.why.not_loaded"));
    };
    let who = match (call.link(), player) {
        (None, _) => Watcher::Console,
        (Some(_), Some((_, session, ..))) => Watcher::Player(session.player),
        (Some(_), None) => return Err(refused("mossholm.why.no_player")),
    };
    if !trace.watch(who, pos, explains.tick.0) {
        return Err(refused("mossholm.why.too_many"));
    }
    let BlockPos { x, y, z } = pos;
    let mut text = format!("{} at {x} {y} {z}", explains.name(cell.first));
    for line in explains.lines(&trace, who, pos) {
        text.push_str("; ");
        text.push_str(line.trim_start());
    }
    let light = bodies.as_deref().and_then(|bodies| {
        let land = explains.land(bodies);
        living.above.light_on(realm, land, pos)
    });
    if let Some((BlockPos { x, y, z }, level)) = light {
        text.push_str(&format!("; light for creatures at {x} {y} {z}: {level}"));
    }
    reply(&text)
}

/// Which way `input` looks: `yaw` turns from −Z towards −X, `pitch` goes up.
fn look(input: MoveInput) -> [f32; 3] {
    let yaw = f32::from(input.yaw) * std::f32::consts::TAU / 65_536.0;
    // -128 counts as -127 (`MoveInput::pitch`).
    let pitch = f32::from(input.pitch.max(-127)) * std::f32::consts::FRAC_PI_2 / 127.0;
    let level = pitch.cos();
    [-yaw.sin() * level, pitch.sin(), -yaw.cos() * level]
}

/// `text` cut to what a reply carries: every argument there is, each as long as one may be, the last
/// ones empty. What does not fit is lost, and `...` in the last one says so.
pub(super) fn pieces(text: &str) -> Vec<String> {
    let mut pieces = vec![String::new()];
    for one in text.chars() {
        match pieces.last_mut() {
            Some(piece) if piece.len() + one.len_utf8() <= MAX_REPLY_ARG_BYTES => piece.push(one),
            _ => pieces.push(one.to_string()),
        }
    }
    if pieces.len() > MAX_REPLY_ARGS {
        pieces.truncate(MAX_REPLY_ARGS - 1);
        pieces.push("...".to_owned());
    }
    pieces.resize(MAX_REPLY_ARGS, String::new());
    pieces
}

#[cfg(test)]
mod tests;
