//! What time did of a chunk's cells before the chunk came: worked out off the tick, by the
//! task that acquires it, from what the world database kept of them. A chunk that was away for long
//! costs what one that was away for a second does, and is what it would be had someone looked at it
//! all along, but for the time a pack or the server says does not count
//! ([`TimedWorld::max_unloaded_ticks`](super::TimedWorld::max_unloaded_ticks), `while_unloaded`) and
//! for what changed around its cells meanwhile: nothing did, no chunk around it being looked at
//! either, or it is known once this one is here.

use std::collections::BTreeMap;

use game_persistence::{StoredTimed, TimedRecord};
use game_sim::{FULL_SPEED, ProcessRecord, Reached, process_seed};
use game_voxel::{
    BlockId, BlockPos, BlockRegistry, Cell, ChunkPos, ChunkRevision, LocalPos,
    light::is_sky_blocker,
};

use super::updates::TimedRows;
use super::{Held, Rule, TimedRules};
use crate::mechanisms::EditRecord;
use crate::mechanisms::Layers;

/// What the task that acquired a chunk found of its cells that change with time: nothing for most
/// chunks.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct TimedArrival {
    /// What is kept of its cells.
    pub(crate) cells: Vec<(LocalPos, Held)>,
    /// What time made of them, each at the revision it brings the chunk to, for its layers
    /// (`ChunkCells::write`) and for the world database.
    pub(crate) edits: Vec<EditRecord>,
    /// Whether one of those opens a cell to the sky's fall, or closes it.
    pub(crate) turns_sky: bool,
    /// What the rows of its cells are to say.
    pub(crate) rows: TimedRows,
    /// Whether the world database says since when it was away, which it is not any more.
    pub(crate) was_away: bool,
    /// Its cells left as they are, past the most it may keep something of.
    pub(crate) dormant: usize,
    /// Times the world database had of it that are ahead of the world's clock (part of a backup put
    /// back, a file changed by hand): taken as now.
    pub(crate) ahead: usize,
}

/// A cell whose block changes with time.
struct Found {
    at: LocalPos,
    id: BlockId,
    stored: Option<TimedRecord>,
}

impl TimedRules {
    /// What the chunk `chunk` of these `layers`, at `revision`, is at the tick `now` of the world's
    /// clock, `stored` being what was kept of its cells: nothing for one just generated, whose blocks
    /// all begin.
    pub(crate) fn arrive(
        &self,
        registry: &BlockRegistry,
        chunk: ChunkPos,
        layers: Layers<'_>,
        revision: ChunkRevision,
        stored: &StoredTimed,
        now: u64,
    ) -> TimedArrival {
        let mut arrival = TimedArrival {
            was_away: stored.released.is_some(),
            ahead: stored
                .cells
                .iter()
                .map(|(_, record)| record.anchor)
                .chain(stored.released)
                .filter(|&time| time > now)
                .count(),
            ..TimedArrival::default()
        };
        let mut rows: BTreeMap<LocalPos, TimedRecord> = stored.cells.iter().copied().collect();
        let second = |at| layers.parts.map_or(BlockId::AIR, |parts| parts.get(at));
        let mut found = Vec::new();
        if self.may_change(layers.blocks) {
            for at in LocalPos::all() {
                let id = layers.blocks.get(at);
                if self.changes(id) && second(at) == BlockId::AIR {
                    let stored = rows.remove(&at);
                    found.push(Found { at, id, stored });
                }
            }
        }
        // Rows of cells that hold no such block any more: a pack changed.
        let gone = rows.into_keys().map(|at| ((chunk, at), None));
        arrival.rows.extend(gone);
        // Nothing says when once the saves of this run stopped: since what is known of its cells, or
        // since the world was opened.
        let anchors = stored.cells.iter().map(|(_, record)| record.anchor);
        let since = anchors.fold(self.world.opened, u64::max);
        let released = stored.released.unwrap_or(since).min(now);
        // Those something is kept of go on, whatever the bound is now.
        let known = found.iter().filter(|cell| cell.stored.is_some()).count();
        let mut room = self.world.max_per_chunk.saturating_sub(known);
        let mut revision = revision;
        for Found { at, id, stored } in found {
            let pos = chunk.block(at);
            let held = match stored {
                Some(record) => self.back(at_rest(record, released), id, pos, [released, now]),
                None if room == 0 => {
                    arrival.dormant += 1;
                    continue;
                }
                None => {
                    room -= 1;
                    self.begin(pos, id, now)
                }
            };
            let Some(held) = held else {
                continue;
            };
            let (to, held) = if registry.is_part(id) {
                // Its other parts may be in other chunks: it changes in the tick, once they are all
                // there.
                (id, Some(self.to_come(held, now)))
            } else {
                self.aged(registry, pos, held, now)
            };
            if to != id {
                revision.0 = revision.0.wrapping_add(1);
                let fluid = layers.fluids.map_or(BlockId::AIR, |fluids| fluids.get(at));
                arrival.edits.push(EditRecord {
                    pos,
                    revision,
                    block: to,
                    second: BlockId::AIR,
                    // As a block written in the world does ([`game_sim::VoxelWorld::write_cell`]).
                    fluid: Some(fluid)
                        .filter(|&fluid| registry.fits_fluid(Cell::single(to), fluid))
                        .unwrap_or(BlockId::AIR),
                });
                arrival.turns_sky |= is_sky_blocker(registry, id) != is_sky_blocker(registry, to);
            }
            let row = held.map(|held| row_of(held.record));
            if row != stored {
                arrival.rows.insert((chunk, at), row);
            }
            arrival.cells.extend(held.map(|held| (at, held)));
        }
        arrival
    }

    /// What is kept of the state `id` at `at`, `record` having been kept of it when its chunk left at
    /// `released`, now that it is back at `now`.
    fn back(
        &self,
        record: ProcessRecord,
        id: BlockId,
        at: BlockPos,
        [released, now]: [u64; 2],
    ) -> Option<Held> {
        let (rule, stage) = self.rule(id)?;
        let mut record = record;
        if !rule.is_tested() && record.speed != FULL_SPEED {
            // Its pack took its tests away: the time it waited stays so.
            record = record.at_speed(FULL_SPEED, released);
        }
        if rule.is_behind(&record, stage, released) {
            // Its stages last longer than they did when it came to this one.
            let seed = process_seed(self.world.seed, at, released);
            record = rule.process.begin(stage, released, record.speed, seed);
        }
        let away = now.saturating_sub(released);
        let skipped = if rule.while_unloaded {
            away.saturating_sub(self.world.max_unloaded_ticks)
        } else {
            away
        };
        Some(Held {
            id,
            record: record.without(skipped),
            judged: true,
            turn: None,
        })
    }
}

impl Rule {
    /// Whether the time of `record` puts its block, at `at`, in a stage before `stage`, the one it is
    /// in. One that starts again may be there because it did.
    fn is_behind(&self, record: &ProcessRecord, stage: usize, at: u64) -> bool {
        let reached = self.process.reached(record, at);
        !self.restarts && matches!(reached, Reached::Stage(reached) if reached < stage)
    }
}

/// `record` as the world database has it, for a chunk that left at `released`: nothing was looked at
/// later than that.
fn at_rest(record: TimedRecord, released: u64) -> ProcessRecord {
    ProcessRecord {
        anchor: record.anchor.min(released),
        progress: record.progress,
        speed: record.speed,
        seed: record.seed,
    }
}

/// `record` as the world database keeps it.
pub(crate) fn row_of(record: ProcessRecord) -> TimedRecord {
    TimedRecord {
        anchor: record.anchor,
        progress: record.progress,
        speed: record.speed,
        seed: record.seed,
    }
}
