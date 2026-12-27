//! The cores of the structures players build, in a frame (ADR 0094): after what blocks answer and before the
//! blocks settle, so that what the core gives is this tick's ([`FrameEdits::match_structures`]). What the
//! frame changes afterwards is followed at its end ([`FrameEdits::follow_matches`]), and seen at the next
//! tick.

use std::sync::Arc;

use game_sim::VoxelWorld;
use game_voxel::{Aabb, BlockPos};

use super::scheduled::Changing;
use crate::edit::{Built, FlowContext, FrameEdits};
use crate::mechanisms::matches::Verdict;
use crate::mechanisms::timed::alone;
use crate::mechanisms::trace::Cause;
use crate::mechanisms::{MatchLimits, MatchUpdates};

impl FrameEdits {
    /// Has the cores look around which something changed, within the tick's cells, and changes those whose
    /// structure came or went. No block closes on one of `bodies`.
    pub(crate) fn match_structures(
        &mut self,
        ctx: &mut FlowContext<'_>,
        matches: &mut MatchUpdates,
        limits: MatchLimits,
        bodies: &[Aabb],
    ) {
        if self.not_saving || matches.rules.is_empty() {
            return;
        }
        self.follow_matches(ctx.world, matches);
        matches.wake(ctx.now);
        let mut left = limits.cells;
        while left > 0 {
            let Some(pos) = matches.next() else {
                break;
            };
            let verdict = matches.look(ctx.world, pos, &mut left);
            // One that has nothing to look at counts too.
            left = left.saturating_sub(1);
            if let Some(Verdict::Known(is_there)) = verdict {
                self.show_structure(ctx, matches, limits, bodies, (pos, is_there));
            }
        }
    }

    /// The core at `pos` says whether its structure `is_there`.
    fn show_structure(
        &mut self,
        ctx: &mut FlowContext<'_>,
        matches: &mut MatchUpdates,
        limits: MatchLimits,
        bodies: &[Aabb],
        (pos, is_there): (BlockPos, bool),
    ) {
        let rules = Arc::clone(&matches.rules);
        let Some((id, core)) = matches
            .state(pos)
            .and_then(|id| Some((id, rules.core(id)?)))
            .filter(|(_, core)| core.shown != is_there)
        else {
            return;
        };
        let [not, there] = core.shows;
        let to = if is_there { there } else { not };
        let first = self.records.len();
        let changing = self.change(ctx, bodies, pos, id, to);
        self.note_change(
            ctx,
            bodies,
            (pos, [id, to]),
            Cause::Matched,
            first,
            &changing,
        );
        match changing {
            Changing::Made(_) => {
                matches.made = matches.made.saturating_add(1);
                if let Some(revision) = ctx.messages.revision(pos.chunk()) {
                    self.built.push(Built {
                        pos,
                        was: id,
                        block: to,
                        revision,
                        stands: matches.stands(pos),
                    });
                }
            }
            Changing::Later => {
                matches.put_off = matches.put_off.saturating_add(1);
                matches.wait(pos, ctx.now.saturating_add(limits.retry_ticks));
            }
            Changing::Gone | Changing::NotCached => {}
        }
    }

    /// What is kept of the structures follows what the frame wrote since the last call.
    pub(crate) fn follow_matches(&mut self, world: &VoxelWorld, matches: &mut MatchUpdates) {
        if matches.rules.is_empty() {
            return;
        }
        for record in self.records.iter().skip(self.matched) {
            matches.settled(record.pos, alone(world, record.pos));
            matches.changed(world, record.pos);
        }
        self.matched = self.records.len();
    }
}
