//! The send orders the streams share, built before the first tick (`sending` serves the streams).

use bevy::prelude::*;
use game_protocol::VIEW_DISTANCE_MIN;

use super::limits::StreamingLimits;
use super::{BELOW_STEP, ChunkStream};
use crate::streaming::Interest;
use crate::streaming::interest::MAX_BELOW;
use crate::streaming::order::{Order, ViewTables};

/// The view-aware send orders shared by every link ([`ViewTables`]: builds per tick and
/// memory capped whatever the clients send).
#[derive(Resource, Default, Debug, Deref, DerefMut)]
pub struct SendOrders(pub ViewTables);

pub(crate) fn plugin(app: &mut App) {
    app.init_resource::<StreamingLimits>()
        .init_resource::<SendOrders>()
        .add_plugins(crate::streaming::holders::plugin)
        .add_systems(Startup, warm_send_orders);
}

/// Builds, before the first tick, the nearest-first order of every cylinder a client can
/// reach (`2..=` the view distance cap, at the server's half-height, with each number of
/// layers below [`below_for`](super::below_for) gives), so neither a view distance request nor flying up or
/// down ever sorts on the tick. About 90 sorts with the defaults (at most 155), tens to a few
/// hundred milliseconds once.
fn warm_send_orders(limits: Res<'_, StreamingLimits>) {
    let tables = warm_orders(&limits);
    debug!(
        tables,
        half_height = limits.interest.half_height(),
        "nearest-first send orders built"
    );
}

/// [`warm_send_orders`]'s work: returns the shapes built.
pub(super) fn warm_orders(limits: &StreamingLimits) -> usize {
    let stream = ChunkStream::new(limits);
    let half_height = limits.interest.half_height();
    let mut tables = 0;
    for radius in i32::from(VIEW_DISTANCE_MIN)..=stream.max_view_radius {
        for below in reachable_below(stream.ground_layers) {
            if let Some(interest) =
                Interest::new(radius, half_height).and_then(|i| i.with_below(below))
            {
                let _ = Order::plain(interest);
                tables += 1;
            }
        }
    }
    tables
}

/// Every value [`below_for`](super::below_for) can give with at most `max` layers: the steps, then `max`.
pub(super) fn reachable_below(max: i32) -> impl Iterator<Item = i32> {
    let max = max.clamp(0, MAX_BELOW);
    (0..)
        .map(|k| k * BELOW_STEP)
        .take_while(move |&below| below < max)
        .chain(std::iter::once(max))
}
