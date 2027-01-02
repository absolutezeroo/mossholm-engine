//! Spreading in a frame: the cells due are taken after what time changes and before what
//! blocks answer ([`FrameEdits::spread`]), so what follows from it is this tick's. Once every change of
//! the frame is made and the open sky follows them, the cells near them are judged
//! ([`FrameEdits::judge_spreads`]).

use std::sync::Arc;

use game_sim::VoxelWorld;
use game_voxel::{Aabb, BlockPos, BlockRegistry, ChunkPos};

use super::scheduled::Changing;
use crate::edit::{FlowContext, FrameEdits};
use crate::mechanisms::BlockUpdates;
use crate::mechanisms::around::Around;
use crate::mechanisms::marks::Marks;
use crate::mechanisms::spreads::updates::Owed;
use crate::mechanisms::spreads::{SpreadLimits, SpreadUpdates};
use crate::mechanisms::timed::alone;
use crate::mechanisms::updates::Judges;
use crate::world::ServerSky;

impl FrameEdits {
    /// Takes the cells due, within the tick's bounds: those of the chunks some client holds
    /// (`observed`), in turn. `sky`: as the last tick left it. No block closes on one of `bodies`.
    pub(crate) fn spread(
        &mut self,
        ctx: &mut FlowContext<'_>,
        updates: &mut BlockUpdates,
        limits: &mut SpreadLimits,
        sky: &ServerSky,
        observed: impl Fn(ChunkPos) -> bool,
        bodies: &[Aabb],
    ) {
        if self.not_saving || updates.spreads.rules.is_empty() {
            return;
        }
        let mut stands = Vec::new();
        let each = *limits;
        let left = &mut limits.per_tick;
        for chunk in updates.spreads.chunks() {
            if *left == 0 {
                break;
            }
            updates.spreads.served(chunk);
            if updates.spreads.due(chunk, ctx.now).is_none() || !observed(chunk) {
                continue;
            }
            let mut share = (*left).min(each.per_chunk);
            while share > 0 {
                let Some((pos, owed)) = updates.spreads.due(chunk, ctx.now) else {
                    break;
                };
                // Judged again first: one that reads much counts for more.
                let cost = updates.spreads.rules.cost(Some(owed.here));
                stands.extend(self.cover(
                    ctx,
                    &mut updates.spreads,
                    each,
                    sky,
                    bodies,
                    (pos, owed),
                ));
                share = share.saturating_sub(cost);
                *left = left.saturating_sub(cost);
            }
        }
        // Nothing says that what holds a block holds the one that took its place.
        for pos in stands {
            updates.owe(pos, Judges::Queue);
        }
    }

    /// The cell `pos`, which is due, becomes its nearest cover, if one still takes it; the cell when
    /// what stands there now needs something to stand on. It is not due any more, whatever comes of it.
    fn cover(
        &mut self,
        ctx: &mut FlowContext<'_>,
        spreads: &mut SpreadUpdates,
        limits: SpreadLimits,
        sky: &ServerSky,
        bodies: &[Aabb],
        (pos, owed): (BlockPos, Owed),
    ) -> Option<BlockPos> {
        let around = Around {
            world: &*ctx.world,
            registry: ctx.registry,
            sky,
            bodies: &[],
            now: ctx.now,
        };
        let taken = match spreads.rules.judge(around, pos) {
            Ok(Some(taken)) => taken,
            Ok(None) => {
                spreads.release(pos);
                return None;
            }
            Err(missing) => {
                spreads.release(pos);
                spreads.park(pos, missing);
                return None;
            }
        };
        if taken.here != owed.here {
            // Another block since: it begins.
            let turn = ctx.now.saturating_add(taken.after);
            spreads.owe(pos, taken.here, turn, limits.max_per_chunk);
            return None;
        }
        match self.change_by_time(ctx, bodies, pos, taken.here, taken.to) {
            Changing::Made(_) => {
                spreads.taken(pos);
                (ctx.registry.held_faces(taken.to) != 0).then_some(pos)
            }
            Changing::Later => {
                spreads.put_off(pos, ctx.now.saturating_add(limits.retry_ticks.max(1)));
                None
            }
            Changing::Gone | Changing::NotCached => {
                spreads.release(pos);
                None
            }
        }
    }

    /// After every change of the frame, `sky` being what they left: the cells near them that a cover
    /// may take are judged, within the tick's bound. `now`: the tick.
    pub(crate) fn judge_spreads(
        &self,
        world: &VoxelWorld,
        registry: &BlockRegistry,
        sky: &ServerSky,
        spreads: &mut SpreadUpdates,
        limits: &mut SpreadLimits,
        now: u32,
    ) {
        if spreads.rules.is_empty() {
            return;
        }
        let rules = Arc::clone(&spreads.rules);
        let mut marks = Marks::default();
        let has = |chunk| world.chunk(chunk).is_some();
        let changed = self.records.iter().map(|record| record.pos);
        for pos in changed.chain(self.aged.arrived().iter().copied()) {
            if let Some(reach) = rules.looks.around {
                marks.around(pos, reach, has);
            }
            if let Some(spread) = rules.looks.up {
                marks.under(pos, spread, has);
            }
        }
        if let Some(spread) = rules.looks.up {
            for (&chunk, &columns) in &self.turned {
                marks.sky(chunk, columns, spread, has);
            }
        }
        spreads.mark(world, &marks);
        let around = Around {
            world,
            registry,
            sky,
            bodies: &[],
            now,
        };
        let most = limits.max_per_chunk;
        let left = &mut limits.checks;
        while *left > 0 {
            let Some(chunk) = spreads.next_to_check() else {
                break;
            };
            // One is judged at each turn, whatever finding them took.
            *left = left.saturating_sub(spreads.read(world, chunk));
            while let Some(pos) = spreads.take_check(chunk) {
                *left = left.saturating_sub(rules.cost(alone(world, pos)));
                match rules.judge(around, pos) {
                    Ok(Some(taken)) => {
                        let turn = now.saturating_add(taken.after);
                        spreads.owe(pos, taken.here, turn, most);
                    }
                    Ok(None) => spreads.release(pos),
                    // What it is owed stays: it is judged again when that is due.
                    Err(missing) => spreads.park(pos, missing),
                }
                if *left == 0 {
                    break;
                }
            }
        }
    }
}
