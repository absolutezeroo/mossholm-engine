//! The blocks that count what is around them, in a frame: after what blocks answer, so that a player who
//! steps on a plate and into a box in one tick is told of in that order, and before the blocks settle, so that
//! the signal they give is this tick's ([`FrameEdits::sense`]). What the frame changes afterwards is
//! followed at its end ([`FrameEdits::follow_senses`]).

use std::sync::Arc;

use game_content::blocks::Counted;
use game_content::items::ItemRegistry;
use game_protocol::PlayerId;
use game_sim::VoxelWorld;
use game_voxel::{Aabb, BlockPos};

use super::scheduled::Changing;
use crate::edit::{FlowContext, FrameEdits};
use crate::lying::{Lying, Watcher};
use crate::mechanisms::senses::Wait;
use crate::mechanisms::timed::alone;
use crate::mechanisms::trace::Cause;
use crate::mechanisms::{ResponseLimits, SenseUpdates};

/// Who and what is there to be counted.
pub(crate) struct Counts<'a> {
    /// The players blocks feel.
    pub players: &'a [(PlayerId, Aabb)],
    pub lying: Option<&'a mut Lying>,
    pub items: Option<&'a ItemRegistry>,
}

impl FrameEdits {
    /// Has the blocks count around which something changed, and changes those that show another number,
    /// within the tick's bound, the one of the blocks that answer (`responses_per_tick`). No block closes on
    /// one of `bodies`.
    pub(crate) fn sense(
        &mut self,
        ctx: &mut FlowContext<'_>,
        senses: &mut SenseUpdates,
        limits: ResponseLimits,
        counts: Counts<'_>,
        bodies: &[Aabb],
    ) {
        if self.not_saving || senses.rules.is_empty() {
            return;
        }
        let Counts {
            players,
            mut lying,
            items,
        } = counts;
        self.follow_senses(ctx.world, senses);
        senses.follow_players(players);
        if let Some(lying) = lying.as_deref_mut() {
            let (cells, chunks) = lying.take_stirred(Watcher::Counting, senses.has_any());
            senses.stirred(cells);
            for chunk in chunks {
                senses.known(chunk);
            }
        }
        for _ in 0..limits.per_tick {
            let Some(turn) = senses.next(ctx.now) else {
                break;
            };
            let seen = (players, lying.as_deref(), items);
            self.count(ctx, senses, limits, seen, bodies, turn);
        }
    }

    /// Has the block of `pos` count, `why` saying what it waited for if it did.
    fn count(
        &mut self,
        ctx: &mut FlowContext<'_>,
        senses: &mut SenseUpdates,
        limits: ResponseLimits,
        (players, lying, items): (&[(PlayerId, Aabb)], Option<&Lying>, Option<&ItemRegistry>),
        bodies: &[Aabb],
        (pos, why): (BlockPos, Option<Wait>),
    ) {
        let rules = Arc::clone(&senses.rules);
        let Some((id, sensor)) = senses
            .state(pos)
            .and_then(|id| Some((id, rules.sensor(id)?)))
        else {
            return;
        };
        let (count, known) = match (sensor.counts, lying) {
            (Counted::Players, _) => {
                let inside = players.iter().filter(|(_, body)| sensor.holds(pos, *body));
                (u32::try_from(inside.count()).unwrap_or(u32::MAX), true)
            }
            (Counted::Stacks | Counted::Items, None) => (0, true),
            (counts, Some(lying)) => {
                let takes = |kind| {
                    sensor.takes.as_ref().is_none_or(|names| {
                        let item = items.and_then(|items| items.get(kind));
                        item.is_some_and(|item| names.contains(&item.name))
                    })
                };
                let found = lying.count(sensor.cells(pos), takes);
                let count = if counts == Counted::Items {
                    found.items
                } else {
                    found.stacks
                };
                (count, found.known)
            }
        };
        let Some((step, to)) = sensor.showing(count) else {
            return;
        };
        // What lies in a chunk not read yet may be what it showed: nothing is taken off on a guess.
        if step == sensor.level || (step < sensor.level && !known) {
            senses.calm(pos);
            return;
        }
        let lower = step < sensor.level;
        if lower && why != Some(Wait::Lower) && sensor.keeps > 0 {
            senses.wait(pos, ctx.now.saturating_add(sensor.keeps), Wait::Lower);
            return;
        }
        let first = self.records.len();
        let changing = self.change(ctx, bodies, pos, id, to);
        self.note_change(
            ctx,
            bodies,
            (pos, [id, to]),
            Cause::Counted,
            first,
            &changing,
        );
        match changing {
            Changing::Made(_) => {
                senses.made = senses.made.saturating_add(1);
                senses.calm(pos);
            }
            Changing::Later => {
                senses.put_off = senses.put_off.saturating_add(1);
                senses.calm(pos);
                // One that lasted does not have to again.
                let why = if lower { Wait::Lower } else { Wait::Retry };
                let due = ctx.now.saturating_add(limits.retry_ticks.max(1));
                senses.wait(pos, due, why);
            }
            Changing::Gone | Changing::NotCached => {}
        }
    }

    /// What is kept of the blocks that count follows what the frame wrote since the last call.
    pub(crate) fn follow_senses(&mut self, world: &VoxelWorld, senses: &mut SenseUpdates) {
        if senses.rules.is_empty() {
            return;
        }
        for record in self.records.iter().skip(self.sensed) {
            senses.settled(record.pos, alone(world, record.pos));
        }
        self.sensed = self.records.len();
    }
}
