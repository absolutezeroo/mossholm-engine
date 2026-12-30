//! Handing each tick's [`ServerMetrics`] to the outside: the `game` binary passes them to its
//! client app (single player), which shows them. The dedicated server does not publish.

use bevy::prelude::*;

use super::ServerMetrics;
use super::tick::end_tick;
use crate::schedule::TickEnd;

/// Where the snapshots go.
#[derive(Resource)]
struct MetricsSink(Box<dyn FnMut(&ServerMetrics) + Send + Sync>);

/// Calls `sink` at the end of every server tick with its [`ServerMetrics`], once measured.
/// Call it once, after `add_server_plugins`. `sink` runs in the tick: it must never block
/// (INV-09) nor allocate per call; hand the snapshot to a bounded, latest-wins mailbox (the
/// `game` binary uses `game_client::server_metrics::ServerMetricsPublisher`).
pub fn publish_metrics(
    app: &mut App,
    sink: impl FnMut(&ServerMetrics) + Send + Sync + 'static,
) -> &mut App {
    app.insert_resource(MetricsSink(Box::new(sink)))
        .add_systems(TickEnd, publish.after(end_tick))
}

fn publish(metrics: Res<'_, ServerMetrics>, mut sink: ResMut<'_, MetricsSink>) {
    (sink.0)(&metrics);
}
