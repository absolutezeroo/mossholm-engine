//! The checks one edit goes through, in the order the parent module gives, and its application.

use std::collections::BTreeSet;

use crate::mechanisms::{ScheduledChanges, TimedUpdates};
use bevy::prelude::*;
use game_content::modes::ModeRules;
use game_content::recipes::{InHand, Work, WorkedTable};
use game_protocol::{Edit, PlayerId};
#[cfg(test)]
use game_sim::{Actor, Applied, try_edit_by};
use game_sim::{BodyMotion, EditError, HandsChange, Tick, VoxelWorld, part_at, worked_by};
use game_voxel::{
    Aabb, BlockId, BlockPos, BlockRegistry, Cell, ChunkPos, SUB_BLOCK_UNITS, SubBlockPos,
};

use super::EditLimiter;
use crate::world::{ChunkResidency, ModifiedCaps};

/// Reach tolerance on top of the body's reach, in 1/4096 block: one block, for latency and
/// for the client measuring from its predicted position (Minecraft's 1-block precedent).
pub const REACH_SLACK: i32 = SUB_BLOCK_UNITS;

/// Why the server refused an edit. The world and the limiter's cooldown are unchanged.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
pub enum EditRejection {
    #[error("edit rate limit exceeded")]
    RateLimited,
    #[error("the connection has no player")]
    NoPlayer,
    /// The player's rights lack the capability the edit needs (ADR 0041: `mossholm.build` to
    /// place and break, `mossholm.interact` to interact).
    #[error("the player may not do this")]
    Forbidden,
    #[error("block {0:?} is outside the world")]
    OutOfWorld(BlockPos),
    #[error("chunk of block {0:?} is not loaded on the server")]
    NotLoaded(BlockPos),
    #[error("block {0:?} is out of reach")]
    OutOfReach(BlockPos),
    /// A placement by a player who holds none of it.
    #[error("the block placed at {0:?} is not in the inventory")]
    NotHeld(BlockPos),
    /// One of several items would become another, by a fluid taken or poured, which no slot has room for.
    #[error("no room for what the item in hand becomes at {0:?}")]
    NoRoom(BlockPos),
    /// The break of a block that takes time, not started long enough before (ADR 0023).
    #[error("block {0:?} was not mined long enough")]
    NotMined(BlockPos),
    #[error("chunk {0:?} would be modified past the server's cap of modified chunks")]
    ModifiedChunksFull(ChunkPos),
    #[error("chunk {0:?} would be modified past the player's quota of modified chunks")]
    ModifiedChunkQuota(ChunkPos),
    #[error(transparent)]
    Rule(#[from] EditError),
    #[error("the world is not being saved (its database is behind or failed)")]
    NotSaving,
    /// The server holds the chunk but no cached message for it: an invariant broken (the two
    /// are loaded together). Refused **before** anything is applied, so an accepted edit is
    /// always one whose change can be broadcast and journaled.
    #[error("chunk {0:?} has no cached message on the server")]
    NotCached(ChunkPos),
    /// The edit would leave a state owed a later change in a chunk that holds the most it may
    /// (ADR 0052): a block is never pressed without its revert.
    #[error("chunk {0:?} holds the most scheduled changes it may")]
    ScheduleFull(ChunkPos),
    /// The edit would put a block that changes as time passes in a chunk that keeps something of the
    /// most of them it may (ADR 0053): none is set that would stay as it is.
    #[error("chunk {0:?} holds the most blocks that change with time it may")]
    TimedFull(ChunkPos),
}

/// Whether a body standing at `feet` reaches the cell `block` from its eyes, as for an edit.
pub(crate) fn reaches(feet: SubBlockPos, body: &BodyMotion, block: BlockPos) -> bool {
    let eyes = [
        i64::from(feet.x),
        i64::from(feet.y) + i64::from(body.eyes),
        i64::from(feet.z),
    ];
    within_reach(eyes, block, body.reach + REACH_SLACK)
}

/// Whether the closest point of `block` is within `reach` (1/4096 block) of `eye`. Integer
/// math: exact for in-world values; saturating, so any input gives an answer, never an
/// overflow (a saturated distance is out of reach).
pub fn within_reach(eye: [i64; 3], block: BlockPos, reach: i32) -> bool {
    let unit = i64::from(SUB_BLOCK_UNITS);
    let axis = |eye: i64, block: i32| {
        let min = i64::from(block) * unit;
        let d = eye.saturating_sub(eye.clamp(min, min + unit));
        d.saturating_mul(d)
    };
    let distance_squared = axis(eye[0], block.x)
        .saturating_add(axis(eye[1], block.y))
        .saturating_add(axis(eye[2], block.z));
    distance_squared <= i64::from(reach) * i64::from(reach)
}

/// The player who edits: its feet (the server's position), its body as its mode has it, and its id (whose quota
/// counts).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Editor {
    pub feet: SubBlockPos,
    pub body: BodyMotion,
    pub player: PlayerId,
    /// Whether its rights hold `mossholm.build` (placing, breaking) and `mossholm.interact`
    /// (ADR 0041), checked before the reach; `false` when its rights are unknown (fail closed).
    pub may_build: bool,
    pub may_interact: bool,
    /// Whether any block it breaks goes at once, whatever that takes (`game_sim::breaks_at_once`).
    pub breaks_at_once: bool,
    /// What it may work a block with, as the server knows it: `None` for nothing, or what still waits for its
    /// cooldown.
    pub hand: Option<InHand>,
    /// What its statuses change of its hands: its reach has it already.
    pub hands: HandsChange,
}

/// What an edit is checked against and applied to: the server's world and the state the rules
/// read, for one frame of requests.
pub struct EditContext<'a> {
    pub world: &'a mut VoxelWorld,
    pub registry: &'a BlockRegistry,
    /// Every player's box: `try_edit` never places a block inside one.
    pub players: &'a [Aabb],
    /// The modified chunks (rule 6); an accepted edit marks its chunk.
    pub residency: &'a mut ChunkResidency,
    /// The caps of the modified chunks (rule 6).
    pub caps: ModifiedCaps,
    pub now: Tick,
    /// The scheduled changes and the most a chunk may hold (ADR 0052); `None`: no block is owed
    /// any.
    pub scheduled: Option<(&'a ScheduledChanges, usize)>,
    /// The blocks that change as time passes (ADR 0053); `None`: there are none.
    pub timed: Option<&'a TimedUpdates>,
    /// What items make of blocks (ADR 0041, `worked`); `None`: nothing.
    pub worked: Option<&'a WorkedTable>,
}

/// The rule that `edit`, a press, follows when it works a block with what `editor` holds, and what it makes of
/// the block; `None` for any other edit, one of a block that is no longer the expected one included.
pub(super) fn worked<'a>(
    ctx: &EditContext<'a>,
    edit: Edit,
    editor: Option<Editor>,
) -> Option<(&'a Work, BlockId)> {
    let Edit::Interact {
        block,
        face,
        expected,
        ..
    } = edit
    else {
        return None;
    };
    let hand = ctx.worked.zip(editor?.hand)?;
    if ctx.world.block(block) != Some(expected) {
        return None;
    }
    worked_by(ctx.world, ctx.registry, block, face, hand)
}

/// Checks `edit` from `editor` (`None` if the connection has no player), made at `ctx.now`, and
/// applies it to `ctx.world`. Pure: the whole rule set of the handler, testable without a
/// network.
#[cfg(test)]
pub fn check_and_apply(
    ctx: &mut EditContext<'_>,
    edit: Edit,
    editor: Option<Editor>,
    limiter: &mut EditLimiter,
) -> Result<Applied, EditRejection> {
    check(ctx, edit, editor, limiter)?;
    let body = editor.map(|editor| editor.aabb());
    let hand = (ctx.worked).zip(editor.and_then(|editor| editor.hand));
    Ok(try_edit_by(
        ctx.world,
        ctx.registry,
        edit,
        ctx.players,
        body.as_ref().map(|body| Actor { body, hand }),
        &mut limiter.cooldown,
        ctx.now,
    )?)
}

/// What `rights` and the mode of these `rules` allow an editor (ADR 0041, ADR 0099): `(may_build,
/// may_interact)`, from `mossholm.build` and `mossholm.interact`, which the mode must let it do too; unknown
/// rights, or no `ServerRights`, allow nothing (fail closed).
pub(crate) fn edit_rights(
    server: Option<&crate::commands::ServerRights>,
    rights: Option<&crate::commands::Rights>,
    rules: &ModeRules,
) -> (bool, bool) {
    let holds = |name| holds(server, rights, name);
    (
        rules.builds && holds(crate::roles::BUILD),
        rules.interacts && holds(crate::roles::INTERACT),
    )
}

/// Whether `rights` and the mode of these `rules` let a player strike (ADR 0101): what its role lets it use, and
/// what its mode says of blows alone.
pub(crate) fn may_strike(
    server: Option<&crate::commands::ServerRights>,
    rights: Option<&crate::commands::Rights>,
    rules: &ModeRules,
) -> bool {
    rules.strikes && holds(server, rights, crate::roles::INTERACT)
}

fn holds(
    server: Option<&crate::commands::ServerRights>,
    rights: Option<&crate::commands::Rights>,
    name: &str,
) -> bool {
    server
        .and_then(|server| server.capabilities.id(name))
        .zip(rights)
        .is_some_and(|(id, rights)| rights.capabilities.contains(id))
}

impl Editor {
    /// Its collision box at its server-side feet: what an interact opens away from (ADR 0041).
    pub(super) fn aabb(&self) -> Aabb {
        self.body.aabb(self.feet)
    }

    /// Its eyes: where its reach is measured from.
    pub(super) fn eyes(&self) -> [i64; 3] {
        [
            i64::from(self.feet.x),
            i64::from(self.feet.y) + i64::from(self.body.eyes),
            i64::from(self.feet.z),
        ]
    }
}

/// The cell a break is aimed at and the block of it that goes, picked as `try_edit` picks it:
/// the part a hit lands on only in a mixed cell. A single block goes whole, its hit read there on
/// the shape its neighbours give it (a connected block's arm), which `part_at` does not know.
pub(super) fn broken(ctx: &EditContext<'_>, edit: Edit) -> Option<(Cell, BlockId)> {
    let (block, aimed) = match edit {
        Edit::Break { block } => (block, None),
        Edit::BreakPart { block, face, hit } => (block, Some((face, hit))),
        Edit::Place { .. } | Edit::Interact { .. } | Edit::Scoop { .. } | Edit::Pour { .. } => {
            return None;
        }
    };
    let cell = ctx.world.cell(block)?;
    if !cell.is_mixed() {
        return Some((cell, cell.first));
    }
    // A plain break of a mixed cell is the rules' to refuse.
    let (face, hit) = aimed?;
    Some((cell, part_at(ctx.registry, cell, face, hit)?))
}

/// The checks of `edit` up to the modified-chunk caps (module doc, 1 to 7), nothing applied;
/// the cell it changes when they pass (of a block of several cells, the one it names), and the
/// chunks of all of them. That cell (a placement's destination, ADR 0035) depends
/// on the world: it is decided only **after** the reach, so a refusal before it names nothing
/// but the message's own aimed cell (review of B3-2b: naming the destination of an
/// out-of-reach or rate-limited placement told any client whether a loaded block far away was
/// full and the cell beyond it free, an x-ray of other players' surroundings). The resolver
/// also runs only once a token was taken.
pub(super) fn check(
    ctx: &EditContext<'_>,
    edit: Edit,
    editor: Option<Editor>,
    limiter: &mut EditLimiter,
) -> Result<(BlockPos, BTreeSet<ChunkPos>), EditRejection> {
    if !limiter.take_token(ctx.now) {
        return Err(EditRejection::RateLimited);
    }
    let editor = editor.ok_or(EditRejection::NoPlayer)?;
    let allowed = match edit {
        Edit::Interact { .. } => editor.may_interact,
        Edit::Place { .. }
        | Edit::Break { .. }
        | Edit::BreakPart { .. }
        | Edit::Scoop { .. }
        | Edit::Pour { .. } => editor.may_build,
    };
    if !allowed {
        return Err(EditRejection::Forbidden);
    }
    if matches!(edit, Edit::Interact { .. }) && !limiter.presses.take(ctx.now) {
        return Err(EditRejection::RateLimited);
    }
    let targeted = edit.targeted();
    // `game_sim::try_edit` checks this again: here first, on purpose, so that the reach is
    // never measured against a cell that is not there (an out-of-world or unloaded target is
    // its own rejection, never "out of reach").
    if !targeted.is_in_world() {
        return Err(EditRejection::OutOfWorld(targeted));
    }
    if ctx.world.block(targeted).is_none() {
        return Err(EditRejection::NotLoaded(targeted));
    }
    if !within_reach(editor.eyes(), targeted, editor.body.reach + REACH_SLACK) {
        return Err(EditRejection::OutOfReach(targeted));
    }
    // One that works the block changes it as a break or a placement does: who may only use what is there may
    // not. After the reach: before it, the answer would say what the block is.
    let worked = worked(ctx, edit, Some(editor)).map(|(_, made)| made);
    if worked.is_some() && !editor.may_build {
        return Err(EditRejection::Forbidden);
    }
    // ADR 0023: a block that takes time breaks only once it has been mined. A break of no block
    // (a part not hit, a plain break of a mixed cell) is the rules' to refuse.
    if let Some((cell, block)) = broken(ctx, edit)
        && !editor.breaks_at_once
        && !limiter.has_mined(ctx.registry, targeted, (cell, block), editor.hands, ctx.now)
    {
        return Err(EditRejection::NotMined(targeted));
    }
    // The cells the edit changes (ADR 0035: a placement's destination, the aimed cell or its
    // neighbour, decided by the shared resolver, which also checks it is in the world and
    // loaded; ADR 0056: with it, the other cells of its block): the caps are on their chunks,
    // for all of them or none.
    let cells = game_sim::edit_cells(
        ctx.world,
        ctx.registry,
        edit,
        ctx.players,
        ctx.worked.zip(editor.hand),
    )
    .map_err(|error| {
        match error {
            // The same rejections as for the target: where the edit lands is not there.
            EditError::OutOfWorld(pos) => EditRejection::OutOfWorld(pos),
            EditError::NotLoaded(pos) => EditRejection::NotLoaded(pos),
            other => EditRejection::Rule(other),
        }
    })?;
    let chunks: BTreeSet<ChunkPos> = cells.iter().map(|cell| cell.chunk()).collect();
    let mut new = chunks
        .iter()
        .copied()
        .filter(|&chunk| !ctx.residency.is_modified(chunk));
    if let Some(chunk) = new.next() {
        let added = new.count().saturating_add(1);
        if ctx.residency.modified_len().saturating_add(added) > ctx.caps.global {
            return Err(EditRejection::ModifiedChunksFull(chunk));
        }
        let held = ctx.residency.modified_by(editor.player);
        if held.saturating_add(added) > ctx.caps.per_client {
            return Err(EditRejection::ModifiedChunkQuota(chunk));
        }
    }
    if let Some((scheduled, max)) = ctx.scheduled
        && let Some(chunk) = scheduled.refuses(ctx.world, ctx.registry, (edit, worked), &cells, max)
    {
        return Err(EditRejection::ScheduleFull(chunk));
    }
    if let Some(timed) = ctx.timed
        && let Some(chunk) = timed.refuses(ctx.registry, (edit, worked), &cells)
    {
        return Err(EditRejection::TimedFull(chunk));
    }
    // An edit always changes the cell it names.
    let cell = cells.first().copied().unwrap_or(targeted);
    Ok((cell, chunks))
}
