//! The single reader of `ClientIntent` (INV-02): each connected client's intents of a frame,
//! routed to their owner. Edit requests go to the edit rules ([`crate::edit`]: a
//! [`FrameEdits`] for the frame), chunk acks and view distance requests to the link's
//! [`ChunkStream`], far view requests and tile acks to its [`TileStream`] (ADR 0046), looks to
//! the link's player ([`AppearanceRequest`]).

use bevy::prelude::*;
use game_net::WorldChannel;
use game_protocol::{ClientIntent, WorldToClient};
use game_sim::{Blocks, SimPos, Tick, VoxelWorld, player_aabb};
use game_voxel::Aabb;
use lightyear::prelude::server::ClientOf;
use lightyear::prelude::{Connected, ControlledBy, MessageReceiver, MessageSender};

use crate::appearance::AppearanceRequest;
use crate::commands::{
    CommandLimiter, FrameCommands, MAX_COMMANDS_PER_FRAME, Rights, ServerRights,
};
use crate::edit::{
    BlockUpdates, CollapseRules, EditContext, EditDecisionSink, EditLimiter, EditLimits, Editor,
    FrameEdits, MAX_EDIT_REQUESTS_PER_FRAME, Requester,
};
use crate::far::{ServerSurface, TileStream};
use crate::session::{HostLink, Joining, LinkIdentity, LinkPhase, SessionPlayer, Sessions};
use crate::streaming::ChunkStream;
use crate::world::{ChunkMessages, ChunkResidency, ChunkSaves, ServerSky, WorldLimits};

pub(crate) fn plugin(app: &mut App) {
    // Off while stopping: the world being saved stops changing.
    app.add_systems(
        Update,
        (
            handle_intents,
            // After: a player spawned this frame (its limiter inserted before `handle_intents`)
            // has its intents read there, not dropped here.
            read_intents_without_player.after(handle_intents),
        )
            .in_set(crate::schedule::ServerSet::Intents)
            .run_if(crate::shutdown::running),
    );
}

/// Reads every connected client's intents. Chunk acks go to the link's [`ChunkStream`]
/// ([`ChunkStream::ack`] bounds them), view distance requests too
/// ([`ChunkStream::request_view`]: recorded only, `stream_chunks` applies them under the rate
/// limit). A look (`SetAppearance`) is kept on the link's player, the latest replacing the
/// pending one ([`AppearanceRequest`]; `appearance::apply_appearances` applies it under the
/// cooldown). Edit requests: applies the valid ones, sends their
/// `BlockChanged` to every connected client holding the chunk, then sends each editor its
/// acks. On the ordered `World` channel, an editor thus sees the change of its edit before
/// the edit's ack.
pub(crate) fn handle_intents(
    mut links: Query<
        '_,
        '_,
        (
            Entity,
            &mut MessageReceiver<ClientIntent>,
            &mut EditLimiter,
            Option<&Rights>,
            Has<HostLink>,
            Option<&LinkIdentity>,
        ),
        With<ClientOf>,
    >,
    mut senders: Query<
        '_,
        '_,
        (
            &mut MessageSender<WorldToClient>,
            Option<&mut ChunkStream>,
            Option<&mut TileStream>,
        ),
        (With<ClientOf>, With<Connected>),
    >,
    players: Query<
        '_,
        '_,
        (
            Entity,
            &SimPos,
            Option<&ControlledBy>,
            Option<&SessionPlayer>,
        ),
    >,
    mut world: ResMut<'_, VoxelWorld>,
    mut messages: ResMut<'_, ChunkMessages>,
    mut residency: ResMut<'_, ChunkResidency>,
    blocks: Res<'_, Blocks>,
    tick: Res<'_, Tick>,
    limits: Res<'_, EditLimits>,
    world_limits: Res<'_, WorldLimits>,
    mut saves: ResMut<'_, ChunkSaves>,
    mut updates: ResMut<'_, BlockUpdates>,
    (
        mut frame_commands,
        mut command_limiters,
        server_rights,
        mut sky,
        mut decision_sink,
        mut looks,
        mut collapse_rules,
        sessions,
        mut surface,
    ): (
        ResMut<'_, FrameCommands>,
        Query<'_, '_, &mut CommandLimiter>,
        Option<Res<'_, ServerRights>>,
        ResMut<'_, ServerSky>,
        Option<ResMut<'_, EditDecisionSink>>,
        Query<'_, '_, &mut AppearanceRequest>,
        Option<ResMut<'_, CollapseRules>>,
        Res<'_, Sessions>,
        Option<ResMut<'_, ServerSurface>>,
    ),
) {
    let max_requests = limits
        .max_requests_per_frame
        .min(MAX_EDIT_REQUESTS_PER_FRAME);
    // Every player's box, built at the frame's first edit request only.
    let mut bodies: Option<Vec<Aabb>> = None;
    let mut frame = FrameEdits::new(!saves.accepts_edits());
    // A binary asked for the decisions (audit D12 O02-c: the `game` binary's inspector).
    if decision_sink.is_some() {
        frame.trace_decisions();
    }
    for (link, mut receiver, mut limiter, rights, host, identity) in &mut links {
        if !receiver.has_messages() {
            continue;
        }
        // The link's player (spawned by a join, with its `SessionPlayer`): looked up, never
        // searched for, so a frame costs the same whatever the number of players.
        let player = player_of_link(&sessions, link, identity, |entity| {
            players
                .get(entity)
                .ok()
                .and_then(|(_, _, owner, _)| owner.map(|o| o.owner))
        })
        .and_then(|entity| players.get(entity).ok());
        let player_entity = player.map(|(entity, ..)| entity);
        let editor = player.and_then(|(_, pos, _, session)| {
            // What its rights allow (ADR 0041); unknown rights allow nothing.
            let (may_build, may_interact) =
                crate::edit::edit_rights(server_rights.as_deref(), rights);
            session.map(|session| Editor {
                feet: pos.0,
                player: session.player,
                may_build,
                may_interact,
            })
        });
        let (mut requests, mut acks, mut tile_acks, mut command_lines) =
            (0_usize, 0_usize, 0_usize, 0_usize);
        for message in receiver.receive() {
            match message {
                ClientIntent::EditRequest { .. } if requests >= max_requests => {
                    limiter.dropped = limiter.dropped.saturating_add(1);
                }
                ClientIntent::EditRequest { seq, edit } => {
                    requests += 1;
                    let bodies = bodies.get_or_insert_with(|| {
                        players
                            .iter()
                            .map(|(_, pos, _, _)| player_aabb(pos.0))
                            .collect()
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
                        host,
                        editor,
                        limiter: &mut limiter,
                    };
                    let applied = frame.request(&mut ctx, &mut messages, from, seq, edit);
                    // A break may bring a structure down with it (ADR 0045).
                    if let (Some(applied), Some(rules)) = (applied, collapse_rules.as_deref_mut()) {
                        frame.collapse_from(
                            &mut ctx,
                            &mut messages,
                            rules,
                            applied,
                            editor,
                            world_limits.collapse_max_cells(),
                        );
                    }
                }
                ClientIntent::ChunkAck { count } => {
                    // A link without a stream (not connected yet) has nothing in flight.
                    if let Ok((_, Some(mut stream), _)) = senders.get_mut(link) {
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
                    if let Ok((_, Some(mut stream), _)) = senders.get_mut(link) {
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
                // The far view (ADR 0046): recorded only, constant work (`TileStream::request`:
                // clamped, the latest replacing the pending one); `far::stream_tiles` applies it
                // under the cooldown.
                ClientIntent::SetFarView { chunks } => {
                    if let Ok((_, _, Some(mut tiles))) = senders.get_mut(link) {
                        tiles.request(chunks);
                    } else {
                        debug!(?link, chunks, "far view request without a stream ignored");
                    }
                }
                // At most a window of acks read per frame, never more freed than in flight
                // (`TileStream::ack`); abusive acks throttle the link's one byte budget.
                ClientIntent::TileAck { count } => {
                    if let Ok((_, Some(mut chunks), Some(mut tiles))) = senders.get_mut(link) {
                        if tiles.ack(count, tile_acks) && chunks.throttle() {
                            // Once per link: a `warn` per packet would be a DoS vector.
                            warn!(
                                ?link,
                                excess_acks = tiles.excess_acks,
                                dropped_acks = tiles.dropped_acks,
                                "abusive tile acks: chunk stream throttled"
                            );
                        }
                        tile_acks += 1;
                    }
                }
                ClientIntent::SetAppearance(look) => {
                    // Constant work per message: the look replaces the pending one.
                    match player_entity.and_then(|player| looks.get_mut(player).ok()) {
                        Some(mut request) => request.request(look),
                        // A link with a limiter has its player (both come with the spawn).
                        None => debug!(?link, "a look without a player ignored"),
                    }
                }
                // Queued for `commands::dispatch_commands` (rate limit, parse, run, reply);
                // past the per-frame cap, dropped unanswered and counted.
                ClientIntent::Command { request_id, line } => {
                    if command_lines < MAX_COMMANDS_PER_FRAME {
                        command_lines += 1;
                        frame_commands.push(link, request_id, line);
                    } else if let Ok(mut limiter) = command_limiters.get_mut(link) {
                        limiter.dropped = limiter.dropped.saturating_add(1);
                    }
                }
            }
        }
    }
    // The changes' consequences (blocks losing their support), within the tick's budget.
    frame.settle(
        &mut world,
        &blocks,
        &mut residency,
        world_limits.modified_caps(),
        &mut messages,
        &mut updates,
        world_limits.block_updates_per_tick(),
        world_limits.support_catch_up_per_tick(),
    );
    // Each changed chunk re-encoded once, before the journal reads its checkpoint bytes.
    frame.encode(&mut messages, &world);
    // The masks below a changed column; sent by `world::send_sky_changes` after this.
    frame.update_sky(&mut sky, &world, &blocks.0, &mut messages);
    // Their stored rows ride this tick's batch, with the edits that changed them.
    saves.record_sky(sky.take_rows());
    // The far view's surface (ADR 0046): the new tops of the changed columns, their tiles
    // dirty, and the rows whose stored row is known in this tick's batch too.
    if let Some(surface) = surface.as_deref_mut() {
        frame.update_surface(surface, &world, &sky, *tick);
        saves.record_surface(surface.take_writes());
    }
    // Journaled before anything is sent: committed with this tick (`commit_chunk_saves`).
    frame.journal(&mut saves, world_limits.checkpoint_edits(), *tick);
    // ponytail: no disconnection past a rejection threshold yet: lightyear 0.31.0 does not
    // reliably disconnect a single client (#1812, barrier X1). The counters are there for it.
    if frame.has_changes() {
        for (mut sender, stream, _) in &mut senders {
            for change in frame.changes_for(stream.as_deref()) {
                sender.send::<WorldChannel>(change);
            }
        }
    }
    let acks: Vec<_> = frame
        .acks(&world, |link, chunk| {
            senders
                .get(link)
                .is_ok_and(|(_, stream, _)| stream.is_some_and(|s| s.holds(chunk)))
        })
        .collect();
    for (link, ack) in acks {
        if let Ok((mut sender, _, _)) = senders.get_mut(link) {
            sender.send::<WorldChannel>(ack);
        }
    }
    if let Some(sink) = decision_sink.as_mut() {
        for decision in frame.take_decisions() {
            (sink.0)(&decision);
        }
    }
}

/// The player entity `link` controls: its identity's player this run ([`Sessions::player_of`]),
/// that player's entity if online ([`Sessions::player_entity`]), kept only when `owner_of`
/// (its `ControlledBy` link) is `link` itself. Never a walk over the players (ADR 0029: the
/// intent reader's cost per link must not grow with the server's population). The owner check
/// is what keeps a second link of an online identity (refused, quarantined, INV-28) from
/// acting on the first link's player.
fn player_of_link(
    sessions: &Sessions,
    link: Entity,
    identity: Option<&LinkIdentity>,
    owner_of: impl Fn(Entity) -> Option<Entity>,
) -> Option<Entity> {
    let player = sessions.player_of(&identity?.0)?;
    let entity = sessions.player_entity(player)?;
    (owner_of(entity) == Some(link)).then_some(entity)
}

/// The intents of a connected link without a player: a view distance request of a link
/// awaiting content ([`LinkPhase`]) or joining is kept for its spawn, a far view request on
/// the link's [`TileStream`] (the client asks once,
/// when connected, before `Ready` and usually before its player is loaded: dropped, the
/// player kept the default radius); anything else is dropped, counted at
/// `debug` only (no chunk is in flight and nothing can be edited yet). Left unread, lightyear
/// would drop them itself with a `warn` per frame: a log flood a client could drive (review of
/// S4c-5c). Constant work per message.
pub(crate) fn read_intents_without_player(
    mut links: Query<
        '_,
        '_,
        (
            Entity,
            &mut MessageReceiver<ClientIntent>,
            Option<&mut Joining>,
            Option<&mut LinkPhase>,
            Option<&mut TileStream>,
        ),
        (With<ClientOf>, Without<EditLimiter>),
    >,
) {
    for (link, mut receiver, mut joining, mut phase, mut tiles) in &mut links {
        if !receiver.has_messages() {
            continue;
        }
        let mut dropped = 0_usize;
        for message in receiver.receive() {
            match message {
                ClientIntent::SetViewDistance { chunks } => {
                    if let Some(joining) = joining.as_mut() {
                        joining.request_view(chunks);
                    } else if !phase
                        .as_mut()
                        .is_some_and(|phase| phase.request_view(chunks))
                    {
                        dropped += 1;
                    }
                }
                // The far view asked before the spawn: kept on the link's stream (inserted at
                // `Connected`, removed by a refusal), applied once the player exists.
                ClientIntent::SetFarView { chunks } => match tiles.as_mut() {
                    Some(tiles) => tiles.request(chunks),
                    None => dropped += 1,
                },
                // A look comes again: the client sends it when its player appears. No tile is
                // in flight before the player exists.
                ClientIntent::EditRequest { .. }
                | ClientIntent::ChunkAck { .. }
                | ClientIntent::Command { .. }
                | ClientIntent::SetAppearance(_)
                | ClientIntent::TileAck { .. } => dropped += 1,
            }
        }
        if dropped > 0 {
            debug!(?link, dropped, "intents of a link without a player dropped");
        }
    }
}

#[cfg(test)]
mod tests;
