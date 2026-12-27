//! `/why [x y z]` (capability `mossholm.trace`): why the block aimed at, or the one there, did what it
//! did: what it hears and waits for, its last decisions and what they follow from
//! (`crate::explain`). Asking has the place watched for a few minutes, so the first answer often says
//! only what the block is now: do the thing again, and ask again.
//!
//! It changes nothing, but tells of a cell however far: a right of its own, an admin's.

use bevy::prelude::*;
use game_protocol::{MAX_REPLY_ARG_BYTES, MAX_REPLY_ARGS, MoveInput, ReplyText};
use game_sim::{Bodies, BodyState, PlayModes, PlayerInput, PlayerMode, SimPos, body_in, ray_cell};
use game_voxel::{BlockPos, SUB_BLOCK_UNITS, spatial::raycast_cells};
use lightyear::prelude::ControlledBy;

use super::{AppCommandExt, CommandCall, CommandResult};
use crate::command::{ArgKind, ArgSpec, ArgValue, CommandSpec};
use crate::explain::Explains;
use crate::mechanisms::trace::{MechanismTrace, Watcher};
use crate::roles::TRACE;
use crate::session::{LinkIdentity, SessionPlayer, Sessions};

/// The farthest a block may be, on each axis: past any world.
const FARTHEST: i64 = 1 << 26;

pub(super) fn register(app: &mut App) {
    let (min, max) = (-FARTHEST, FARTHEST);
    let axes = ["x", "y", "z"].map(|axis| ArgSpec::optional(axis, ArgKind::Integer { min, max }));
    app.add_command(
        CommandSpec {
            name: "why".to_owned(),
            description: "Say why the block you aim at, or the one there, did what it did"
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
    trace: Option<ResMut<'_, MechanismTrace>>,
) {
    if let (Ok(session), Some(mut trace)) = (players.get(left.entity), trace) {
        trace.leave(Watcher::Player(session.player));
    }
}

/// A player who asks: where its eyes are and look, and who it is.
type Asking = (
    &'static SimPos,
    &'static ControlledBy,
    &'static SessionPlayer,
    Option<&'static BodyState>,
    Option<&'static PlayerInput>,
    Option<&'static PlayerMode>,
);

fn why(
    In(call): In<CommandCall>,
    sessions: Res<'_, Sessions>,
    links: Query<'_, '_, &LinkIdentity>,
    players: Query<'_, '_, Asking>,
    (bodies, modes): (Option<Res<'_, Bodies>>, PlayModes<'_>),
    explains: Explains<'_>,
    mut trace: ResMut<'_, MechanismTrace>,
) -> CommandResult {
    let refused = |why: &str| ReplyText::new(&format!("mossholm.why.{why}"), &[]);
    let player = call.link().and_then(|link| {
        let player = sessions.player_of_link(link, links.get(link).ok(), |entity| {
            players.get(entity).ok().map(|(_, owner, ..)| owner.owner)
        });
        players.get(player?).ok()
    });
    let axes: Vec<i32> = (call.args.iter())
        .filter_map(|arg| match arg {
            ArgValue::Integer(axis) => i32::try_from(*axis).ok(),
            _ => None,
        })
        .collect();
    let pos = match *axes.as_slice() {
        [x, y, z] => BlockPos::new(x, y, z),
        [] => {
            let (at, _, _, body, input, mode) = player.ok_or_else(|| refused("no_player"))?;
            let body = bodies
                .as_deref()
                .ok_or_else(|| refused("no_player"))?
                .of(body);
            let body = body_in(modes.rules(mode), body);
            let input = input.map_or_else(MoveInput::default, |input| input.0);
            let units = |axis: i32| axis as f32 / SUB_BLOCK_UNITS as f32;
            let eyes = [at.0.x, at.0.y.saturating_add(body.eyes), at.0.z].map(units);
            let reach = units(body.reach);
            let hit = raycast_cells(eyes, look(input), reach, |pos| {
                ray_cell(&explains.world, &explains.blocks, pos)
            });
            hit.ok_or_else(|| refused("nothing"))?.block
        }
        _ => return Err(refused("place")),
    };
    let Some(cell) = explains.world.cell(pos) else {
        return Err(refused("not_loaded"));
    };
    let who = match (call.link(), player) {
        (None, _) => Watcher::Console,
        (Some(_), Some((_, _, session, ..))) => Watcher::Player(session.player),
        (Some(_), None) => return Err(refused("no_player")),
    };
    if !trace.watch(who, pos, explains.tick.0) {
        return Err(refused("too_many"));
    }
    let BlockPos { x, y, z } = pos;
    let mut text = format!("{} at {x} {y} {z}", explains.name(cell.first));
    for line in explains.lines(&trace, who, pos) {
        text.push_str("; ");
        text.push_str(line.trim_start());
    }
    let pieces = pieces(&text);
    let pieces: Vec<&str> = pieces.iter().map(String::as_str).collect();
    Ok(ReplyText::new("mossholm.why.said", &pieces))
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
fn pieces(text: &str) -> Vec<String> {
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
