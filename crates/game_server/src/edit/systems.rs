//! The edit systems of a frame, in stage `Intents` after the intent reader: the requests whose
//! tick has come applied ([`apply_edit_requests`]), their consequences settled and journaled
//! ([`settle_edits`]), then sent ([`send_edit_results`]). They pass one
//! [`FrameEdits`] along; the rules themselves are [`check_and_apply`](super::check_and_apply)'s.
//!
//! A server that is late simulates several ticks in one frame: the requests are then applied
//! after each of them ([`another_tick_follows`]), or the one a player made at the first would
//! come after the last (ADR 0070). What follows from them is still settled once a frame.

use bevy::prelude::*;
use game_net::WorldChannel;
use game_protocol::WorldToClient;
use game_sim::{Blocks, SimPos, Tick, VoxelWorld, player_aabb};
use game_voxel::Aabb;
use lightyear::prelude::server::ClientOf;
use lightyear::prelude::{Connected, ControlledBy, MessageSender};

use super::{
    BlockUpdates, CollapseRules, EditContext, EditDecisionSink, EditLimiter, Editor, FlowContext,
    FrameEdits, HeldEdit, HeldEdits, Requester, edit_rights,
};
use crate::commands::{Rights, ServerRights};
use crate::far::ServerSurface;
use crate::schedule::ServerSet;
use crate::session::{HostLink, LinkIdentity, SessionPlayer, Sessions};
use crate::streaming::ChunkStream;
use crate::world::{
    ChunkMessages, ChunkResidency, ChunkSaves, ServerSky, StaleChunks, WorldLimits,
};

pub(super) fn plugin(app: &mut App) {
    app.init_resource::<FrameEdits>().add_systems(
        Update,
        (apply_edit_requests, settle_edits, send_edit_results)
            .chain()
            .in_set(ServerSet::Intents)
            // Every request of the frame read and queued first.
            .after(crate::intents::read_intents)
            // Off while stopping: the world being saved stops changing.
            .run_if(crate::shutdown::running),
    );
    app.add_systems(
        FixedLast,
        apply_edit_requests
            .run_if(crate::shutdown::running)
            .run_if(another_tick_follows),
    );
}

/// Whether this frame simulates one more tick after the one just simulated: the last one's
/// requests are applied in `Update`, once this frame's messages are read.
fn another_tick_follows(time: Res<'_, Time<Fixed>>) -> bool {
    time.overstep() >= time.timestep()
}

/// Applies the edit requests whose tick has come ([`HeldEdits`]), link by link in arrival order,
/// through the edit rules (refusing everything while the world cannot be saved), each accepted
/// break followed by the collapse it may bring (ADR 0045). This runs after the tick is simulated,
/// so the players stand where the client that asked saw its own at that tick. The editor is the
/// link's own player ([`Sessions::player_of_link`]), never a message field; what it may do comes
/// from the link's rights (ADR 0041; unknown rights allow nothing).
pub(crate) fn apply_edit_requests(
    mut frame: ResMut<'_, FrameEdits>,
    mut links: Query<
        '_,
        '_,
        (
            Entity,
            &mut EditLimiter,
            &mut HeldEdits,
            Option<&Rights>,
            Has<HostLink>,
            Option<&LinkIdentity>,
        ),
        With<ClientOf>,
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
    sessions: Res<'_, Sessions>,
    server_rights: Option<Res<'_, ServerRights>>,
    mut world: ResMut<'_, VoxelWorld>,
    mut messages: ResMut<'_, ChunkMessages>,
    mut residency: ResMut<'_, ChunkResidency>,
    blocks: Res<'_, Blocks>,
    tick: Res<'_, Tick>,
    world_limits: Res<'_, WorldLimits>,
    saves: Res<'_, ChunkSaves>,
    mut collapse_rules: Option<ResMut<'_, CollapseRules>>,
    decision_sink: Option<Res<'_, EditDecisionSink>>,
) {
    // The decisions when a binary asked for them (audit D12 O02-c: the `game` binary's
    // inspector).
    frame.open(!saves.accepts_edits(), decision_sink.is_some());
    // Every player's box, built at the frame's first edit request only.
    let mut bodies: Option<Vec<Aabb>> = None;
    for (link, mut limiter, mut held, rights, host, identity) in &mut links {
        let mut editor = None;
        while let Some(HeldEdit {
            seq,
            tick: asked_at,
            edit,
        }) = held.take_due(*tick)
        {
            // The same for every request of the link: looked up at its first one.
            let editor = *editor.get_or_insert_with(|| {
                let player = sessions.player_of_link(link, identity, |entity| {
                    players
                        .get(entity)
                        .ok()
                        .and_then(|(_, _, owner, _)| owner.map(|o| o.owner))
                })?;
                let (_, pos, _, session) = players.get(player).ok()?;
                let (may_build, may_interact) = edit_rights(server_rights.as_deref(), rights);
                Some(Editor {
                    feet: pos.0,
                    player: session?.player,
                    may_build,
                    may_interact,
                })
            });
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
                asked_at,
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
    }
}

/// Every frame, edits or not: the changes' consequences (blocks losing their support, the
/// queued cascade and the support catch-up, within the tick's budgets), each changed chunk
/// marked stale (its bytes are made when read), the open sky and the far view's surface brought
/// up to date, then the frame journaled before anything is sent (committed with this tick,
/// `commit_chunk_saves`).
pub(crate) fn settle_edits(
    mut frame: ResMut<'_, FrameEdits>,
    mut world: ResMut<'_, VoxelWorld>,
    blocks: Res<'_, Blocks>,
    mut residency: ResMut<'_, ChunkResidency>,
    mut messages: ResMut<'_, ChunkMessages>,
    mut stale: ResMut<'_, StaleChunks>,
    mut updates: ResMut<'_, BlockUpdates>,
    world_limits: Res<'_, WorldLimits>,
    mut sky: ResMut<'_, ServerSky>,
    mut saves: ResMut<'_, ChunkSaves>,
    mut surface: Option<ResMut<'_, ServerSurface>>,
    tick: Res<'_, Tick>,
    streams: Query<'_, '_, &ChunkStream>,
    players: Query<'_, '_, &SimPos, With<SessionPlayer>>,
) {
    // The fluids whose turn has come (ADR 0047), before the blocks settle: what they wash away
    // or make is a change of this frame.
    let bodies: Vec<Aabb> = players.iter().map(|at| player_aabb(at.0)).collect();
    let mut flow = FlowContext {
        world: &mut world,
        registry: &blocks,
        residency: &mut residency,
        caps: world_limits.modified_caps(),
        messages: &mut messages,
        now: tick.0,
    };
    frame.flow(
        &mut flow,
        &mut updates.flow,
        world_limits.flow_budget(),
        |chunk| streams.iter().any(|stream| stream.holds(chunk)),
        &bodies,
    );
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
    frame.wake(&world, &blocks, &mut updates.flow, tick.0);
    // The cached bytes of each changed chunk are old: whoever reads them next encodes them.
    frame.mark_stale(&mut stale);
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
    frame.journal(&mut saves, world_limits.checkpoint_edits(), *tick);
}

/// The frame's changes to every connected client holding their chunk, then each editor its
/// acks: on the ordered `World` channel an editor sees the change of its edit before the
/// edit's ack. Then the frame's decisions to the binary that asked for them.
pub(crate) fn send_edit_results(
    mut frame: ResMut<'_, FrameEdits>,
    world: Res<'_, VoxelWorld>,
    mut senders: Query<
        '_,
        '_,
        (&mut MessageSender<WorldToClient>, Option<&ChunkStream>),
        (With<ClientOf>, With<Connected>),
    >,
    mut decision_sink: Option<ResMut<'_, EditDecisionSink>>,
) {
    // Taken: a frame is sent once, and the next starts empty.
    let mut frame = std::mem::take(&mut *frame);
    // ponytail: no disconnection past a rejection threshold yet: lightyear 0.31.0 does not
    // reliably disconnect a single client (#1812, barrier X1). The counters are there for it.
    if frame.has_changes() {
        for (mut sender, stream) in &mut senders {
            for change in frame.changes_for(stream) {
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
    if let Some(sink) = decision_sink.as_mut() {
        for decision in frame.take_decisions() {
            (sink.0)(&decision);
        }
    }
}
