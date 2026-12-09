//! Client metrics in Bevy's `DiagnosticsStore`, under `client/...`, sampled once per frame:
//! the history the debug graphs plot (and, later, the agent channel's telemetry).
//!
//! Bytes in/out are not measured yet: lightyear 0.31 counts them only with its `metrics`
//! feature, whose recorder is process-global (client and integrated server would mix in the
//! `game` binary, `research_notes/Debug tooling/agent_debug_channel.md`).

use bevy::diagnostic::{Diagnostic, DiagnosticPath, Diagnostics, RegisterDiagnostic};
use bevy::prelude::*;
use game_sim::VoxelWorld;
use lightyear::prelude::Link;
use lightyear::prelude::client::Client;

use super::DebugSettings;
use crate::terrain::chunks::ChunkEntities;
use crate::terrain::meshing::{MeshQueue, run_meshing};

/// Chunks in the mesh queue: pending, being meshed, meshed and waiting for upload.
pub const MESH_QUEUE: DiagnosticPath = DiagnosticPath::const_new("client/mesh/queue");
/// Meshes uploaded this frame (at most `meshing::UPLOAD_BUDGET`).
pub const MESH_UPLOADS: DiagnosticPath = DiagnosticPath::const_new("client/mesh/uploads");
pub const CHUNKS_LOADED: DiagnosticPath = DiagnosticPath::const_new("client/chunks/loaded");
/// Chunks with a mesh entity (chunks with no visible face have none).
pub const CHUNKS_MESHED: DiagnosticPath = DiagnosticPath::const_new("client/chunks/meshed");
/// Round-trip time and jitter of the link to the server (lightyear `Link::stats`), in ms.
pub const RTT: DiagnosticPath = DiagnosticPath::const_new("client/net/rtt");
pub const JITTER: DiagnosticPath = DiagnosticPath::const_new("client/net/jitter");

pub fn plugin(app: &mut App) {
    let history = app.world().resource::<DebugSettings>().graph_history;
    for (path, suffix) in [
        (MESH_QUEUE, ""),
        (MESH_UPLOADS, ""),
        (CHUNKS_LOADED, ""),
        (CHUNKS_MESHED, ""),
        (RTT, " ms"),
        (JITTER, " ms"),
    ] {
        app.register_diagnostic(
            Diagnostic::new(path)
                .with_suffix(suffix)
                .with_max_history_length(history),
        );
    }
    app.add_systems(Update, measure.after(run_meshing));
}

fn measure(
    mut diagnostics: Diagnostics<'_, '_>,
    queue: Res<'_, MeshQueue>,
    world: Res<'_, VoxelWorld>,
    chunk_entities: Res<'_, ChunkEntities>,
    links: Query<'_, '_, &Link, With<Client>>,
) {
    let (pending, in_flight, finished) = queue.counts();
    diagnostics.add_measurement(&MESH_QUEUE, || (pending + in_flight + finished) as f64);
    diagnostics.add_measurement(&MESH_UPLOADS, || queue.last_uploads() as f64);
    // ponytail: walks every loaded chunk each frame (a few µs for thousands); keep a count
    // in `VoxelWorld` if the loaded area grows much larger.
    diagnostics.add_measurement(&CHUNKS_LOADED, || world.chunk_positions().count() as f64);
    diagnostics.add_measurement(&CHUNKS_MESHED, || chunk_entities.len() as f64);
    if let Ok(link) = links.single() {
        diagnostics.add_measurement(&RTT, || link.stats.rtt.as_secs_f64() * 1000.0);
        diagnostics.add_measurement(&JITTER, || link.stats.jitter.as_secs_f64() * 1000.0);
    }
}
