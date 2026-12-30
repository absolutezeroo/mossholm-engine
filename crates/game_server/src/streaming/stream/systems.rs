//! The systems of chunk streaming: every link's stream served once per tick, and the send orders
//! they share, built before the first one.

use bevy::prelude::*;
use game_net::{UnconfirmedBytes, WorldChannel};
use game_protocol::{VIEW_DISTANCE_MIN, WorldToClient};
use game_sim::{PlayerInput, SimPos, VoxelWorld};
use lightyear::prelude::server::ClientOf;
use lightyear::prelude::{Connected, ControlledBy, MessageSender};

use super::limits::StreamingLimits;
use super::{BELOW_STEP, ChunkStream};
use crate::schedule::{ServerSet, Step};
use crate::streaming::interest::MAX_BELOW;
use crate::streaming::order::{Order, ViewTables};
use crate::streaming::{ChunkHolders, Interest};
use crate::world::{ChunkGeneration, ChunkMessages, CurrentBytes, ServerSky, StaleChunks};

/// The view-aware send orders shared by every link ([`ViewTables`]: builds per tick and
/// memory capped whatever the clients send).
#[derive(Resource, Default, Debug, Deref, DerefMut)]
pub struct SendOrders(pub ViewTables);

pub(crate) fn plugin(app: &mut App) {
    app.init_resource::<StreamingLimits>()
        .init_resource::<SendOrders>()
        .add_plugins(crate::streaming::holders::plugin)
        .add_systems(Startup, warm_send_orders)
        .add_systems(
            Update,
            stream_chunks
                .in_set(ServerSet::Send)
                .in_set(Step::SendChunks)
                .run_if(crate::schedule::running),
        );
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

/// For every connected client: applies its pending view distance request when its cooldown
/// allows (`ChunkUnload` for what leaves the new retained cylinder, then the `ViewDistance`
/// answer), turns its send order to its player's heading sector (rate limited,
/// [`ChunkStream::follow_heading`]), recentres its stream on its player's chunk (a no-op
/// unless the player changed chunk), sends `ChunkUnload` for what left the retained
/// cylinder, then sends the `ChunkData` its byte budget, its window and what it has not
/// confirmed allow, first in its order (nearest, favouring the heading), up to the first chunk
/// not generated yet. A link cut off ([`ChunkStream::cut_off`]) is sent nothing. After the intent reader (stage `Intents`), so this frame's acks are counted first, and after
/// `collect_generated`, so chunks generated this frame go out at once. A link without a player yet streams nothing. One
/// server frame is one tick (`add_server_plugins`).
fn stream_chunks(
    mut links: Query<
        '_,
        '_,
        (
            Entity,
            &mut ChunkStream,
            &mut MessageSender<WorldToClient>,
            &UnconfirmedBytes,
        ),
        (With<ClientOf>, With<Connected>),
    >,
    players: Query<'_, '_, (&SimPos, &ControlledBy, Option<&PlayerInput>)>,
    mut messages: ResMut<'_, ChunkMessages>,
    mut stale: ResMut<'_, StaleChunks>,
    world: Res<'_, VoxelWorld>,
    generation: Res<'_, ChunkGeneration>,
    mut orders: ResMut<'_, SendOrders>,
    sky: Option<Res<'_, ServerSky>>,
    mut holders: ResMut<'_, ChunkHolders>,
) {
    orders.begin_tick();
    for (link, mut stream, _, unconfirmed) in &mut links {
        let cut_off = stream.follow_unconfirmed(unconfirmed.total(), unconfirmed.span())
            || stream.follow_updates(unconfirmed.updates());
        if cut_off {
            // Once per link. Not a disconnection: lightyear 0.31.0 does not reliably
            // disconnect a single client (#1812, barrier X1).
            warn!(
                ?link,
                unconfirmed = unconfirmed.total(),
                messages = unconfirmed.span(),
                updates = unconfirmed.updates(),
                "a client does not confirm what it is sent: it is sent nothing more, and refused"
            );
            holders.release(stream.chunks().held());
        }
        let Some(change) = stream.apply_view_request() else {
            continue;
        };
        if stream.cut_off() {
            continue;
        }
        stream.view_answer = Some(change.chunks);
        debug!(
            ?link,
            view_distance = change.chunks,
            unloaded = change.unload.len(),
            queue = ?stream.chunks().queue_cursor(),
            superseded = stream.superseded_view_requests,
            "view distance applied"
        );
        holders.release(change.unload.iter().copied());
        stream.leave(change.unload);
    }
    for (pos, owner, input) in &players {
        let Ok((link, mut stream, _, _)) = links.get_mut(owner.owner) else {
            continue;
        };
        if let Some(input) = input
            && stream.follow_heading(input.0.yaw, &mut orders)
        {
            debug!(
                ?link,
                sector = stream.chunks().heading_sector(),
                "send order follows the heading"
            );
        }
        let centre = pos.0.block().chunk();
        let ground = sky
            .as_ref()
            .and_then(|sky| sky.ground_near(centre.x, centre.z));
        let (moved, below) = (
            stream.chunks().centre() != Some(centre),
            stream.chunks().interest().below(),
        );
        let unload = stream.follow_player(centre, ground);
        if stream.cut_off() {
            continue;
        }
        if moved || below != stream.chunks().interest().below() {
            debug!(
                ?link,
                ?centre,
                ?ground,
                below = stream.chunks().interest().below(),
                unloaded = unload.len(),
                queue = ?stream.chunks().queue_cursor(),
                "player changed chunk or the cylinder followed the ground"
            );
        }
        holders.release(unload.iter().copied());
        stream.leave(unload);
    }
    // The changed chunks the links need are encoded here, once for all of them.
    let mut bytes = CurrentBytes::new(&mut messages, &mut stale, &world);
    for (link, mut stream, mut sender, _) in &mut links {
        for pos in stream.next_unloads() {
            sender.send::<WorldChannel>(WorldToClient::ChunkUnload { pos });
        }
        if let Some(chunks) = stream.view_answer.take() {
            sender.send::<WorldChannel>(WorldToClient::ViewDistance { chunks });
        }
        let next = stream.next_messages(&mut bytes, |pos| generation.not_waited_for(pos));
        if next.is_empty() {
            continue;
        }
        let sent = next.len();
        for message in next {
            if let WorldToClient::ChunkData { pos, .. } = &message {
                holders.hold(*pos);
            }
            sender.send::<WorldChannel>(message);
        }
        debug!(
            ?link,
            sent,
            total_sent = stream.sent,
            total_acked = stream.acked,
            in_flight = stream.chunks().in_flight_len(),
            queue = ?stream.chunks().queue_cursor(),
            budget = stream.budget,
            unconfirmed = stream.unconfirmed,
            "chunks streamed"
        );
    }
}
