//! `/pour <fluid>` and `/drain [radius]` (capability `mossholm.fluid`, a cheat; ADR 0047): a source
//! of a fluid where the issuer stands, and the fluid around them removed. Both
//! only ask: the edit systems write the cells, within the flow's budget and through its one
//! path (`mechanisms::FlowUpdates`), and what is poured flows like any fluid.

use bevy::prelude::*;
use game_protocol::ReplyText;
use game_sim::{Blocks, SimPos, VoxelWorld};
use game_voxel::{BlockId, BlockPos, fluid::FluidState};
use lightyear::prelude::ControlledBy;

use super::{AppCommandExt, CommandCall, CommandResult};
use crate::command::{ArgKind, ArgSpec, ArgValue, CommandSpec};
use crate::mechanisms::BlockUpdates;
use crate::roles::FLUID;
use crate::session::{LinkIdentity, Sessions};

/// The widest cube `/drain` empties around the issuer's cell: 17 cells a side.
const MAX_DRAIN_RADIUS: i32 = 8;
/// Cells asked for and not written yet, at most: past it a command is refused.
const MAX_WAITING_WRITES: usize = 8192;

pub(super) fn register(app: &mut App) {
    app.add_command(
        CommandSpec {
            name: "pour".to_owned(),
            description: "Pour a source of a fluid where you stand".to_owned(),
            capability: FLUID.to_owned(),
            args: vec![ArgSpec::required("fluid", ArgKind::Word)],
        },
        pour,
    )
    .add_command(
        CommandSpec {
            name: "drain".to_owned(),
            description: "Remove the fluid around you (within a radius of 0 to 8 cells)".to_owned(),
            capability: FLUID.to_owned(),
            args: vec![ArgSpec::optional(
                "radius",
                ArgKind::Integer {
                    min: 0,
                    max: MAX_DRAIN_RADIUS.into(),
                },
            )],
        },
        drain,
    );
}

/// The cell the feet of the issuer's own player are in ([`Sessions::player_of_link`]).
pub(super) fn feet(
    call: &CommandCall,
    sessions: &Sessions,
    links: &Query<'_, '_, &LinkIdentity>,
    players: &Query<'_, '_, (&SimPos, &ControlledBy)>,
    none: &str,
) -> Result<BlockPos, ReplyText> {
    call.link()
        .and_then(|link| {
            sessions.player_of_link(link, links.get(link).ok(), |entity| {
                players.get(entity).ok().map(|(_, owner)| owner.owner)
            })
        })
        .and_then(|entity| players.get(entity).ok())
        .map(|(pos, _)| pos.0.block())
        .ok_or_else(|| ReplyText::new(none, &[]))
}

/// The source of the fluid `name` names: its full name, or the part after the namespace when
/// one fluid alone has it.
fn source_named(blocks: &Blocks, name: &str) -> Option<BlockId> {
    let mut found = blocks.ids().filter(|&id| {
        blocks.fluid(id).is_some_and(|state| {
            state
                == FluidState {
                    level: 0,
                    falling: false,
                }
        }) && blocks.canonical(id) == id
            && blocks
                .block_type(id)
                .and_then(|block| blocks.type_name(block))
                .is_some_and(|full| {
                    full == name || full.split_once(':').is_some_and(|(_, path)| path == name)
                })
    });
    let first = found.next()?;
    found.next().is_none().then_some(first)
}

fn pour(
    In(call): In<CommandCall>,
    sessions: Res<'_, Sessions>,
    links: Query<'_, '_, &LinkIdentity>,
    players: Query<'_, '_, (&SimPos, &ControlledBy)>,
    blocks: Res<'_, Blocks>,
    world: Res<'_, VoxelWorld>,
    mut updates: ResMut<'_, BlockUpdates>,
) -> CommandResult {
    let Some(ArgValue::Word(name)) = call.args.first() else {
        return Err(ReplyText::new("mossholm.fluid.unknown", &[""]));
    };
    let source = source_named(&blocks, name)
        .ok_or_else(|| ReplyText::new("mossholm.fluid.unknown", &[name]))?;
    let pos = feet(
        &call,
        &sessions,
        &links,
        &players,
        "mossholm.fluid.no_player",
    )?;
    let fits = world
        .cell(pos)
        .is_some_and(|cell| pos.is_in_world() && blocks.fits_fluid(cell, source));
    if !fits || updates.flow.writes() >= MAX_WAITING_WRITES {
        return Err(ReplyText::new("mossholm.fluid.no_room", &[]));
    }
    updates.flow.write(pos, source);
    Ok(ReplyText::new("mossholm.fluid.poured", &[name]))
}

fn drain(
    In(call): In<CommandCall>,
    sessions: Res<'_, Sessions>,
    links: Query<'_, '_, &LinkIdentity>,
    players: Query<'_, '_, (&SimPos, &ControlledBy)>,
    world: Res<'_, VoxelWorld>,
    mut updates: ResMut<'_, BlockUpdates>,
) -> CommandResult {
    let radius = match call.args.first() {
        Some(&ArgValue::Integer(radius)) => i32::try_from(radius)
            .unwrap_or(0)
            .clamp(0, MAX_DRAIN_RADIUS),
        _ => 0,
    };
    let feet = feet(
        &call,
        &sessions,
        &links,
        &players,
        "mossholm.fluid.no_player",
    )?;
    let around = || -radius..=radius;
    let cells: Vec<BlockPos> = around()
        .flat_map(|dy| {
            around().flat_map(move |dz| {
                around().map(move |dx| BlockPos::new(feet.x + dx, feet.y + dy, feet.z + dz))
            })
        })
        .filter(|&pos| {
            pos.is_in_world() && world.fluid(pos).is_some_and(|fluid| fluid != BlockId::AIR)
        })
        .collect();
    if updates.flow.writes() + cells.len() > MAX_WAITING_WRITES {
        return Err(ReplyText::new("mossholm.fluid.no_room", &[]));
    }
    let count = cells.len().to_string();
    for pos in cells {
        updates.flow.write(pos, BlockId::AIR);
    }
    Ok(ReplyText::new("mossholm.fluid.drained", &[&count]))
}

#[cfg(test)]
mod tests;
