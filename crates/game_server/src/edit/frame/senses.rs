//! The blocks that count what is around them, in a frame: after what blocks answer, so that a player who
//! steps on a plate and into a box in one tick is told of in that order, and before the blocks settle, so that
//! the signal they give is this tick's ([`FrameEdits::sense`]). What the frame changes afterwards is
//! followed at its end ([`FrameEdits::follow_senses`]).

use std::sync::Arc;

use game_content::blocks::Counted;
use game_content::items::ItemRegistry;
use game_protocol::PlayerId;
use game_sim::VoxelWorld;
use game_voxel::fluid::MAX_FLUID_LEVEL;
use game_voxel::{Aabb, BlockId, BlockPos, BlockRegistry};

use super::scheduled::Changing;
use crate::edit::{FlowContext, FrameEdits};
use crate::lying::{Lying, Watcher};
use crate::mechanisms::senses::{Sensor, Tally, Wait};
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
        senses.follow_players(players, ctx.now);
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
        let tally = match (sensor.counts, lying) {
            (Counted::Players, _) => {
                let inside = players.iter().filter(|&&(player, body)| {
                    sensor.holds(pos, body) && senses.takes_player(pos, sensor, player)
                });
                Tally::of(inside.count(), true)
            }
            // Counted by who keeps the containers, which has it look again.
            (Counted::Held | Counted::Fullness, _) => match senses.tally(pos) {
                Some(tally) => tally,
                None => return,
            },
            (Counted::Fluid, _) => fluid_in(ctx.world, ctx.registry, sensor, pos),
            (Counted::Stacks | Counted::Items, None) => Tally::of(0_u64, true),
            (counts @ (Counted::Stacks | Counted::Items), Some(lying)) => {
                let takes = |kind| {
                    sensor.takes.is_none() || {
                        let item = items.and_then(|items| items.get(kind));
                        item.is_some_and(|item| sensor.takes(&item.name))
                    }
                };
                let found = lying.count(sensor.cells(pos), takes);
                let count = if counts == Counted::Items {
                    found.items
                } else {
                    found.stacks
                };
                Tally::of(count, found.known)
            }
        };
        let Some((step, to)) = sensor.showing(tally) else {
            return;
        };
        // What is in a chunk not there, or not read yet, may be what it showed: nothing is taken off on a
        // guess.
        if step == sensor.level || (step < sensor.level && !tally.known) {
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
        let since = || self.records.iter().skip(self.sensed);
        for record in since() {
            senses.settled(record.pos, alone(world, record.pos));
        }
        senses.wrote(since().map(|record| record.pos));
        self.sensed = self.records.len();
    }
}

/// The fluid in the box of `sensor`, at `pos`: as many for a cell full of it as the steps it flows and one.
fn fluid_in(world: &VoxelWorld, registry: &BlockRegistry, sensor: &Sensor, pos: BlockPos) -> Tally {
    let (low, high) = sensor.cells(pos);
    let (mut count, mut known) = (0_u64, true);
    let takes = |fluid: BlockId| {
        let name = registry
            .block_type(fluid)
            .and_then(|kind| registry.type_name(kind));
        name.is_some_and(|name| sensor.takes(name))
    };
    for x in low.x..=high.x {
        for y in low.y..=high.y {
            for z in low.z..=high.z {
                let cell = BlockPos::new(x, y, z);
                let Some(fluid) = world.fluid(cell) else {
                    // Beyond the world there is none, and never will be.
                    known &= !cell.is_in_world();
                    continue;
                };
                let Some(state) = registry.fluid(fluid).filter(|_| takes(fluid)) else {
                    continue;
                };
                let steps = if state.falling { 0 } else { state.level };
                count += u64::from((MAX_FLUID_LEVEL + 1).saturating_sub(steps));
            }
        }
    }
    Tally::of(count, known)
}
