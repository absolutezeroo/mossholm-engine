//! The single reader of `ClientIntent` (INV-02): each connected client's intents of a frame,
//! routed to their owner. Edit requests go to the edit rules ([`crate::edit`]: a
//! [`FrameEdits`] for the frame), chunk acks and view distance requests to the link's
//! [`ChunkStream`].

use bevy::prelude::*;
use game_net::WorldChannel;
use game_protocol::{ClientIntent, WorldToClient};
use game_sim::{Blocks, SimPos, Tick, VoxelWorld, player_aabb};
use game_voxel::Aabb;
use lightyear::prelude::server::ClientOf;
use lightyear::prelude::{Connected, ControlledBy, MessageReceiver, MessageSender};

use crate::edit::{
    EditContext, EditLimiter, EditLimits, FrameEdits, MAX_EDIT_REQUESTS_PER_FRAME, Requester,
};
use crate::streaming::ChunkStream;
use crate::world::{ChunkMessages, ChunkResidency, ChunkSaves, WorldLimits};

pub(crate) fn plugin(app: &mut App) {
    // Off while stopping: the world being saved stops changing.
    app.add_systems(Update, handle_intents.run_if(crate::shutdown::running));
}

/// Reads every connected client's intents. Chunk acks go to the link's [`ChunkStream`]
/// ([`ChunkStream::ack`] bounds them), view distance requests too
/// ([`ChunkStream::request_view`]: recorded only, `stream_chunks` applies them under the rate
/// limit). Edit requests: applies the valid ones, sends their
/// `BlockChanged` to every connected client holding the chunk, then sends each editor its
/// acks. On the ordered `World` channel, an editor thus sees the change of its edit before
/// the edit's ack.
pub(crate) fn handle_intents(
    mut links: Query<
        '_,
        '_,
        (Entity, &mut MessageReceiver<ClientIntent>, &mut EditLimiter),
        With<ClientOf>,
    >,
    mut senders: Query<
        '_,
        '_,
        (&mut MessageSender<WorldToClient>, Option<&mut ChunkStream>),
        (With<ClientOf>, With<Connected>),
    >,
    players: Query<'_, '_, (&SimPos, Option<&ControlledBy>)>,
    mut world: ResMut<'_, VoxelWorld>,
    mut messages: ResMut<'_, ChunkMessages>,
    mut residency: ResMut<'_, ChunkResidency>,
    blocks: Res<'_, Blocks>,
    tick: Res<'_, Tick>,
    limits: Res<'_, EditLimits>,
    world_limits: Res<'_, WorldLimits>,
    mut saves: ResMut<'_, ChunkSaves>,
) {
    let max_requests = limits
        .max_requests_per_frame
        .min(MAX_EDIT_REQUESTS_PER_FRAME);
    // Every player's box, built at the frame's first edit request only.
    let mut bodies: Option<Vec<Aabb>> = None;
    let mut frame = FrameEdits::new(!saves.accepts_edits());
    for (link, mut receiver, mut limiter) in &mut links {
        if !receiver.has_messages() {
            continue;
        }
        let editor = players
            .iter()
            .find(|(_, owner)| owner.is_some_and(|o| o.owner == link))
            .map(|(pos, _)| pos.0);
        let (mut requests, mut acks) = (0_usize, 0_usize);
        for message in receiver.receive() {
            match message {
                ClientIntent::EditRequest { .. } if requests >= max_requests => {
                    limiter.dropped = limiter.dropped.saturating_add(1);
                }
                ClientIntent::EditRequest { seq, edit } => {
                    requests += 1;
                    let bodies = bodies.get_or_insert_with(|| {
                        players.iter().map(|(pos, _)| player_aabb(pos.0)).collect()
                    });
                    let mut ctx = EditContext {
                        world: &mut world,
                        registry: &blocks,
                        players: bodies,
                        residency: &mut residency,
                        caps: world_limits.modified_caps(),
                        now: *tick,
                    };
                    let from = Requester {
                        link,
                        editor,
                        limiter: &mut limiter,
                    };
                    frame.request(&mut ctx, &mut messages, from, seq, edit);
                }
                ClientIntent::ChunkAck { count } => {
                    // A link without a stream (not connected yet) has nothing in flight.
                    if let Ok((_, Some(mut stream))) = senders.get_mut(link) {
                        if stream.ack(count, acks) {
                            // Once per link: a `warn` per packet would be a DoS vector.
                            // ponytail: throttle, not disconnect: lightyear 0.31.0 does not
                            // reliably disconnect a single client (#1812, barrier X1).
                            warn!(
                                ?link,
                                excess_acks = stream.excess_acks,
                                dropped_acks = stream.dropped_acks,
                                "abusive chunk acks: chunk stream throttled"
                            );
                        }
                        acks += 1;
                    }
                }
                ClientIntent::SetViewDistance { chunks } => {
                    // Constant work per message: the value replaces the pending one.
                    if let Ok((_, Some(mut stream))) = senders.get_mut(link) {
                        stream.request_view(chunks);
                    } else {
                        // Never for a connected client: its stream is inserted with
                        // `Connected`, before any of its messages is read.
                        debug!(
                            ?link,
                            chunks, "view distance request without a stream ignored"
                        );
                    }
                }
            }
        }
    }
    // Journaled before anything is sent: committed with this tick (`commit_chunk_saves`).
    frame.journal(&mut saves, world_limits.checkpoint_edits(), *tick);
    // ponytail: no disconnection past a rejection threshold yet: lightyear 0.31.0 does not
    // reliably disconnect a single client (#1812, barrier X1). The counters are there for it.
    if frame.has_changes() {
        for (mut sender, stream) in &mut senders {
            for change in frame.changes_for(stream.as_deref()) {
                sender.send::<WorldChannel>(change);
            }
        }
    }
    let acks: Vec<_> = frame
        .acks(&world, |link, chunk| {
            senders
                .get(link)
                .is_ok_and(|(_, stream)| stream.is_some_and(|s| s.holds(chunk)))
        })
        .collect();
    for (link, ack) in acks {
        if let Ok((mut sender, _)) = senders.get_mut(link) {
            sender.send::<WorldChannel>(ack);
        }
    }
}
