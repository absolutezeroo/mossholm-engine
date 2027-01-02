//! The server's metrics, its edit decisions and what it says of a block, converted for the client's
//! debug tools.

use game_client::block_reports::BlockReport;
use game_client::edit_decisions::{ObservedCell, ServerEditDecision};
use game_client::server_metrics::{ServerMetricsSample, ServerTickTimes, ServerWork};
use game_server::{EditDecision, ServerMetrics};

/// The names of a world's biomes, in the order of its settings, for the debug overlay.
pub(super) struct BiomeNames {
    pub(super) surface: Vec<String>,
    pub(super) caves: Vec<String>,
}

impl BiomeNames {
    pub(super) fn new(settings: &game_content::worldgen::WorldgenSettings) -> Self {
        let caves = settings.caves.iter().flat_map(|caves| &caves.biomes);
        Self {
            surface: settings.biomes.iter().map(|b| b.name.clone()).collect(),
            caves: caves.map(|b| b.name.clone()).collect(),
        }
    }
}

/// The client's view of one server tick's snapshot: `game_client` may not depend on
/// `game_server`, so the binary that assembles both converts.
pub(super) fn metrics_sample(metrics: &ServerMetrics, names: &BiomeNames) -> ServerMetricsSample {
    let (times, counters) = (metrics.times, &metrics.counters);
    let blocks = &counters.blocks;
    let name = |names: &[String], index: Option<u8>| names.get(usize::from(index?)).cloned();
    ServerMetricsSample {
        tick: counters.tick,
        slowest: ServerTickTimes {
            total: times.total,
            period: times.period,
            receive: times.receive,
            simulation: times.simulation,
            update: times.update,
            send: times.send,
            fixed_steps: metrics.work.fixed_steps,
        },
        ticks: 1,
        slow_ticks: metrics.slow_ticks,
        clients: counters.clients,
        chunks_loaded: counters.chunks_loaded,
        chunks_generating: counters.chunks_generating,
        chunks_generated: counters.chunks_generated,
        chunks_read: counters.chunks_read,
        chunk_loads_failed: counters.chunk_loads_failed,
        chunks_quarantined: counters.chunks_quarantined,
        lookup_waits: counters.lookup_waits,
        acquire_updates: counters.acquire_updates,
        chunks_in_flight: counters.chunks_in_flight,
        chunks_sent: counters.chunks_sent,
        bytes_sent: counters.bytes_sent,
        edits_accepted: counters.edits_accepted,
        edits_rejected: counters.edits_rejected,
        work: ServerWork {
            fluid_steps: blocks.fluid_steps,
            fluid_waiting: blocks.fluid_waiting,
            signals_written: blocks.signals_written,
            signals_waiting: blocks.signals_waiting,
            responses_made: blocks.responses_made,
            responses_waiting: blocks.responses_waiting,
            scheduled_made: blocks.scheduled_made,
            scheduled_waiting: blocks.scheduled_waiting,
            pushes_moved: blocks.pushes_moved,
            pushes_waiting: blocks.pushes_waiting,
            lying: counters.lying,
            lying_moving: counters.lying_moving,
            creatures: counters.creatures,
            creatures_moving: counters.creatures_moving,
        },
        biome: name(&names.surface, metrics.host_biomes.surface),
        cave_biome: name(&names.caves, metrics.host_biomes.cave),
    }
}

/// What the server says of the block its host aims at, as the client keeps it.
pub(super) fn block_report(report: game_server::BlockReport) -> BlockReport {
    let game_server::BlockReport { pos, lines, light } = report;
    BlockReport { pos, lines, light }
}

/// The client's view of a server decision on one of its host's edits:
/// the reason in the server's words, what it read when it decided.
pub(super) fn host_decision(decision: &EditDecision) -> ServerEditDecision {
    ServerEditDecision {
        seq: decision.seq,
        refusal: decision.refusal.map(|refusal| refusal.to_string()),
        observed: decision.observed.map(|observed| ObservedCell {
            pos: observed.pos,
            cell: observed.cell,
            revision: observed.revision.map(|revision| revision.0),
        }),
    }
}
