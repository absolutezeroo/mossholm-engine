//! A request taken into a frame: checked and applied, each cell it changed recorded.

use bevy::prelude::*;
use game_protocol::{Edit, PlayerId};
use game_sim::{Actor, Applied, try_edit_by};
use game_voxel::{BlockId, BlockPos, Cell};

use super::check::{check, worked};
use super::decisions::{EditDecision, ObservedEdit};
use super::judge::{Ask, Doing, Judge};
use super::means::Unmet;
use super::{EditContext, EditRejection, FrameEdits, Requester, check::broken};
use crate::mechanisms::EditRecord;
use crate::world::ChunkMessages;

impl FrameEdits {
    /// Checks and applies request `seq` of `from`, updating the cached chunk in `messages`;
    /// the change made, when accepted (a break may bring a structure down:
    /// [`FrameEdits::collapse_from`]). Each cell it changes is a change of the frame; one ack
    /// answers for all of them.
    pub(crate) fn request(
        &mut self,
        ctx: &mut EditContext<'_>,
        messages: &mut ChunkMessages,
        from: Requester<'_>,
        seq: u32,
        edit: Edit,
    ) -> Option<Applied> {
        let Requester {
            link,
            host,
            editor,
            asked_at,
            unmet,
            areas,
            judge,
            holds,
            limiter,
        } = from;
        // What the server reads when it decides, only when asked for.
        let mut observed = None;
        // A refusal names a cell, with the server's block there: the aimed one (from the
        // message alone) until the checks decided the cell the edit changes, that one after
        // (`check`: never before the reach, or the answer would describe the world far away).
        let (result, cell) = match check(ctx, edit, editor, limiter) {
            Err(rejection) => (Err(rejection), edit.targeted()),
            Ok((cell, chunks)) => {
                if self.decisions.is_some() {
                    observed = ctx.world.cell(cell).map(|held| ObservedEdit {
                        pos: cell,
                        cell: held,
                        revision: messages.revision(cell.chunk()),
                    });
                }
                let uncached = chunks.into_iter().find(|&chunk| {
                    ctx.world.chunk(chunk).is_some() && messages.revision(chunk).is_none()
                });
                let player = editor.map(|editor| editor.player);
                // To work a block is to change it: an area whose blocks may be used keeps it.
                let used =
                    matches!(edit, Edit::Interact { .. }) && worked(ctx, edit, editor).is_none();
                // Refused as a missing right: after the reach, like any refusal of a cell.
                let kept_out = areas.is_some_and(|areas| areas.forbids(player, cell, used));
                let result = if self.not_saving {
                    Err(EditRejection::NotSaving)
                } else if kept_out {
                    Err(EditRejection::Forbidden)
                } else if let Some(unmet) = unmet {
                    Err(match unmet {
                        Unmet::NotHeld => EditRejection::NotHeld(cell),
                        Unmet::NoRoom => EditRejection::NoRoom(cell),
                        Unmet::WrongGround => EditRejection::WrongGround(cell),
                    })
                } else if let Some(chunk) = uncached {
                    // Checked before anything is applied: an edit is accepted only when its
                    // change can be broadcast. Never expected (world and cache
                    // load together).
                    error!(?chunk, "a loaded chunk has no cached message: edit refused");
                    Err(EditRejection::NotCached(chunk))
                } else {
                    let body = editor.map(|editor| editor.aabb());
                    let hand = (ctx.worked).zip(editor.and_then(|editor| editor.hand));
                    let made_at = limiter.made_at(asked_at, ctx.now);
                    // A container stays until what it holds is known.
                    let pinned = matches!(edit, Edit::Break { .. } | Edit::BreakPart { .. })
                        && holds.is_some_and(|holds| {
                            broken(ctx, edit)
                                .is_some_and(|(_, block)| !holds.may_break(block, edit.targeted()))
                        });
                    // Not asked about what the cooldown refuses anyway.
                    let judged = !pinned
                        && judge
                            .zip(player)
                            .filter(|_| limiter.cooldown.is_ready(made_at))
                            .is_none_or(|(judge, player)| allowed(ctx, judge, player, edit, cell));
                    if judged {
                        try_edit_by(
                            ctx.world,
                            ctx.registry,
                            edit,
                            ctx.players,
                            body.as_ref().map(|body| Actor { body, hand }),
                            &mut limiter.cooldown,
                            made_at,
                        )
                        .map_err(EditRejection::from)
                    } else {
                        Err(EditRejection::Forbidden)
                    }
                };
                (result, cell)
            }
        };
        if let Some(decisions) = self.decisions.as_mut() {
            decisions.push(EditDecision {
                link,
                host,
                seq,
                edit,
                refusal: result.as_ref().err().copied(),
                observed,
                rank: decisions.len(),
            });
        }
        let mut made = None;
        let rejected = match result {
            Ok(applied) => {
                limiter.accepted = limiter.accepted.saturating_add(1);
                for change in applied.cells() {
                    // A press that changes nothing: nothing to save nor to tell.
                    if change.old == change.new && change.old_fluid == change.new_fluid {
                        continue;
                    }
                    // First: the edit is in `world`, the chunk must not unload before it is saved.
                    ctx.residency
                        .mark_modified_by(change.pos.chunk(), editor.map(|editor| editor.player));
                    if change.old == change.new {
                        self.answered.fluid_alone(self.records.len());
                    }
                    let cells = [change.old, change.new];
                    self.record(messages, change.pos, cells, change.new_fluid);
                }
                if matches!(edit, Edit::Interact { .. }) {
                    self.answered.pressed(applied.pos);
                }
                // The next block is mined from its own start, even one put back here.
                if matches!(edit, Edit::Break { .. } | Edit::BreakPart { .. }) {
                    limiter.mining = None;
                }
                made = Some(applied);
                None
            }
            Err(rejection) => {
                limiter.rejected = limiter.rejected.saturating_add(1);
                // Each `warn` at most once (per server, per connection): a `warn` per request
                // would be a DoS vector.
                match rejection {
                    EditRejection::ModifiedChunksFull(_) if ctx.residency.alert_full() => warn!(
                        modified = ctx.residency.modified_len(),
                        max_modified_chunks = ctx.caps.global,
                        "operator alert: the server holds the most modified chunks it may \
                         (an idle one unloads once its edits are on disk); edits that would \
                         modify a new chunk are refused for every player"
                    ),
                    EditRejection::ModifiedChunkQuota(_)
                        if let Some(editor) = editor
                            && ctx.residency.warn_quota_once(editor.player) =>
                    {
                        warn!(
                            ?link,
                            player_id = editor.player.get(),
                            quota = ctx.caps.per_client,
                            "a player used up its quota of modified chunks in memory: its \
                             edits of unmodified chunks are refused until some unload"
                        );
                    }
                    _ => {}
                }
                debug!(?link, seq, ?edit, %rejection, "edit rejected");
                Some(cell)
            }
        };
        self.acks.push((link, seq, rejected));
        made
    }

    /// The change of `pos` from `was` to `cell` holding `fluid` (air for none), applied to the world: its chunk's revision bumped (its
    /// cached payload is old from then on, [`FrameEdits::mark_stale`]) and its record
    /// kept for the journal and the `BlockChanged`. The caller checked the chunk is cached.
    pub(crate) fn record(
        &mut self,
        messages: &mut ChunkMessages,
        pos: BlockPos,
        [was, cell]: [Cell; 2],
        fluid: BlockId,
    ) {
        let chunk = pos.chunk();
        match messages.bump_revision(chunk) {
            Some(revision) => {
                self.touched.insert(chunk);
                if was != cell {
                    self.changed.push(crate::edit::CellChanged {
                        pos,
                        was,
                        now: cell,
                        quiet: self.quiet,
                        unnetworked: self.unnetworked,
                        revision,
                    });
                }
                self.records.push(EditRecord {
                    pos,
                    revision,
                    block: cell.first,
                    second: cell.second,
                    fluid,
                });
            }
            None => {
                error!(
                    ?pos,
                    "changed chunk has no cached message: change not broadcast"
                );
                self.unjournaled = true;
            }
        }
    }
}

/// Asks `judge` about `edit` of `player`, which changes `cell` first. An edit of no block is left
/// to the rules.
fn allowed(
    ctx: &mut EditContext<'_>,
    judge: &mut dyn Judge,
    player: PlayerId,
    edit: Edit,
    cell: BlockPos,
) -> bool {
    let asked = match edit {
        Edit::Break { .. } | Edit::BreakPart { .. } => {
            broken(ctx, edit).map(|(_, block)| (Doing::Breaking, edit.targeted(), block))
        }
        Edit::Place { block, .. } => Some((Doing::Placing, cell, block)),
        Edit::Interact { .. } => {
            let held = ctx.world.cell(edit.targeted());
            held.map(|held| (Doing::Using, edit.targeted(), held.first))
        }
        // A fluid is a block of the packs: taken as one is broken, poured as one is placed.
        Edit::Scoop { expected, .. } => Some((Doing::Breaking, cell, expected)),
        Edit::Pour { fluid, .. } => Some((Doing::Placing, cell, fluid)),
    };
    asked.is_none_or(|(doing, at, block)| {
        let ask = Ask {
            player,
            doing,
            at,
            block,
        };
        judge.allows(ctx.world, &ask)
    })
}
