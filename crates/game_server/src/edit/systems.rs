//! The edit systems of a frame, in stage `Intents` after the intent reader: the frame's
//! requests applied in arrival order ([`apply_edit_requests`]), their consequences settled,
//! encoded and journaled ([`settle_edits`]), then sent ([`send_edit_results`]). They pass one
//! [`FrameEdits`] along; the rules themselves are [`check_and_apply`](super::check_and_apply)'s.

use bevy::prelude::*;
use game_net::WorldChannel;
use game_protocol::{Edit, PlayerId, WorldToClient};
use game_sim::{Blocks, SimPos, Tick, VoxelWorld, player_aabb};
use game_voxel::Aabb;
use lightyear::prelude::server::ClientOf;
use lightyear::prelude::{Connected, ControlledBy, MessageSender};

use super::{
    BlockUpdates, CollapseRules, EditContext, EditDecisionSink, EditLimiter, Editor, FlowContext,
    FrameEdits, Requester, edit_rights,
};
use crate::commands::{Rights, ServerRights};
use crate::far::ServerSurface;
use crate::schedule::ServerSet;
use crate::session::{HostLink, LinkIdentity, SessionPlayer, Sessions};
use crate::streaming::ChunkStream;
use crate::world::{ChunkMessages, ChunkResidency, ChunkSaves, ServerSky, WorldClock, WorldLimits};

pub(super) fn plugin(app: &mut App) {
    app.init_resource::<EditQueue>()
        .init_resource::<FrameEdits>()
        .add_systems(
            Update,
            (apply_edit_requests, settle_edits, send_edit_results)
                .chain()
                .in_set(ServerSet::Intents)
                // Every request of the frame read and queued first.
                .after(crate::intents::read_intents)
                // Off while stopping: the world being saved stops changing.
                .run_if(crate::shutdown::running),
        );
}

/// One edit request of the frame, as its link sent it.
#[derive(Debug)]
pub(crate) struct QueuedEdit {
    pub link: Entity,
    pub seq: u32,
    pub edit: Edit,
}

/// The frame's edit requests, in arrival order, link by link: queued by the intent reader
/// (at most `max_requests_per_frame` per link, the rest dropped and counted there), taken by
/// [`apply_edit_requests`]. Bounded by the links.
#[derive(Resource, Default, Debug)]
pub(crate) struct EditQueue(Vec<QueuedEdit>);

impl EditQueue {
    pub(crate) fn push(&mut self, link: Entity, seq: u32, edit: Edit) {
        self.0.push(QueuedEdit { link, seq, edit });
    }

    /// Empties the queue, returning how many requests were left in it: none, unless the edit
    /// systems did not run after the last read (an app missing one of their resources). The
    /// reader calls it first, so the queue never holds more than one frame, whatever runs.
    pub(crate) fn clear(&mut self) -> usize {
        let left = self.0.len();
        self.0.clear();
        left
    }
}

/// Applies the frame's edit requests in arrival order through the edit rules (a fresh
/// [`FrameEdits`] each frame, refusing everything while the world cannot be saved), each
/// accepted break followed by the collapse it may bring (ADR 0045). The editor is the link's
/// own player ([`Sessions::player_of_link`]), never a message field; what it may do comes from
/// the link's rights (ADR 0041; unknown rights allow nothing).
pub(crate) fn apply_edit_requests(
    mut queue: ResMut<'_, EditQueue>,
    mut frame: ResMut<'_, FrameEdits>,
    mut links: Query<
        '_,
        '_,
        (
            &mut EditLimiter,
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
    updates: Res<'_, BlockUpdates>,
) {
    *frame = FrameEdits::new(!saves.accepts_edits());
    // A binary asked for the decisions (audit D12 O02-c: the `game` binary's inspector).
    if decision_sink.is_some() {
        frame.trace_decisions();
    }
    // Every player's box, built at the frame's first edit request only.
    let mut bodies: Option<Vec<Aabb>> = None;
    for QueuedEdit { link, seq, edit } in std::mem::take(&mut queue.0) {
        // Queued by the reader this frame, from a link with a limiter: never missing.
        let Ok((mut limiter, rights, host, identity)) = links.get_mut(link) else {
            debug!(?link, "an edit request of a link gone ignored");
            continue;
        };
        let editor = sessions
            .player_of_link(link, identity, |entity| {
                players
                    .get(entity)
                    .ok()
                    .and_then(|(_, _, owner, _)| owner.map(|o| o.owner))
            })
            .and_then(|entity| players.get(entity).ok())
            .and_then(|(_, pos, _, session)| {
                let (may_build, may_interact) = edit_rights(server_rights.as_deref(), rights);
                session.map(|session| Editor {
                    feet: pos.0,
                    player: session.player,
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
            scheduled: Some((
                &updates.scheduled,
                world_limits.schedule_limits().max_per_chunk,
            )),
            timed: Some(&updates.timed),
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
                &applied,
                editor,
                world_limits.collapse_max_cells(),
            );
        }
    }
}

/// A player in the world: where it is, who it is, and the link that plays it.
type Standing = (
    &'static SimPos,
    &'static SessionPlayer,
    Option<&'static ControlledBy>,
);

/// The players blocks feel (ADR 0058), each with its box: those who may interact, as for a press
/// (ADR 0041). A step is an interaction made with the feet: whoever may press nothing would else
/// open with a plate what they may not open by hand. No link, or unknown rights: not felt.
fn felt(
    players: &Query<'_, '_, Standing>,
    rights: &Query<'_, '_, &Rights>,
    server: Option<&ServerRights>,
) -> Vec<(PlayerId, Aabb)> {
    let may_interact = |link: Option<&ControlledBy>| {
        let rights = link.and_then(|link| rights.get(link.owner).ok());
        edit_rights(server, rights).1
    };
    players
        .iter()
        .filter(|(_, _, link)| may_interact(*link))
        .map(|(at, session, _)| (session.player, player_aabb(at.0)))
        .collect()
}

/// Every frame, edits or not: what time does, the changes' consequences (blocks losing their support
/// or coming down, the queued cascade and the support catch-up, within the tick's budgets), each
/// changed chunk re-encoded once, the open sky and the far view's surface brought up to date, then
/// the frame journaled before anything is sent (committed with this tick, `commit_chunk_saves`).
pub(crate) fn settle_edits(
    mut frame: ResMut<'_, FrameEdits>,
    mut world: ResMut<'_, VoxelWorld>,
    blocks: Res<'_, Blocks>,
    mut residency: ResMut<'_, ChunkResidency>,
    mut messages: ResMut<'_, ChunkMessages>,
    mut updates: ResMut<'_, BlockUpdates>,
    world_limits: Res<'_, WorldLimits>,
    mut sky: ResMut<'_, ServerSky>,
    mut saves: ResMut<'_, ChunkSaves>,
    mut surface: Option<ResMut<'_, ServerSurface>>,
    tick: Res<'_, Tick>,
    streams: Query<'_, '_, &ChunkStream>,
    players: Query<'_, '_, Standing>,
    rights: Query<'_, '_, &Rights>,
    server_rights: Option<Res<'_, ServerRights>>,
    clock: Res<'_, WorldClock>,
) {
    // The changes blocks were owed by now (ADR 0052), those time makes (ADR 0053), the cells covers take
    // (ADR 0060), what blocks answer to what happened to them (ADR 0058), then the fluids whose turn has come (ADR 0047), before the
    // blocks settle: what they make is a change of this frame.
    let updates = &mut *updates;
    let clock = clock.ticks();
    frame.arrive(&world, &blocks, updates);
    let bodies: Vec<Aabb> = players.iter().map(|(at, ..)| player_aabb(at.0)).collect();
    let felt = felt(&players, &rights, server_rights.as_deref());
    let mut flow = FlowContext {
        world: &mut world,
        registry: &blocks,
        residency: &mut residency,
        caps: world_limits.modified_caps(),
        messages: &mut messages,
        now: tick.0,
    };
    let observed = |chunk| streams.iter().any(|stream| stream.holds(chunk));
    frame.fire(
        &mut flow,
        &mut updates.scheduled,
        world_limits.schedule_limits(),
        observed,
        &bodies,
    );
    frame.age(
        &mut flow,
        updates,
        world_limits.timed_limits(),
        clock,
        observed,
        &bodies,
    );
    frame.spread(
        &mut flow,
        updates,
        world_limits.spread_limits(),
        &sky,
        observed,
        &bodies,
    );
    frame.respond(
        &mut flow,
        updates,
        world_limits.response_limits(),
        &sky,
        observed,
        &felt,
        &bodies,
    );
    frame.flow(
        &mut flow,
        &mut updates.flow,
        world_limits.flow_budget(),
        observed,
        &bodies,
    );
    frame.settle(&mut flow, updates, world_limits.settle_budget(), &bodies);
    frame.wake(&world, &blocks, &mut updates.flow, tick.0);
    frame.schedule(&mut updates.scheduled, tick.0);
    frame.notice(
        &world,
        &blocks,
        &mut updates.responses,
        world_limits.response_limits(),
        tick.0,
    );
    // Each changed chunk re-encoded once, before the journal reads its checkpoint bytes.
    frame.encode(&mut messages, &world);
    // The masks below a changed column; sent by `world::send_sky_changes` after this.
    frame.update_sky(&mut sky, &world, &blocks.0, &mut messages);
    // What is kept of the blocks that change with time follows the frame's changes, and how fast they
    // go what these changed around them.
    frame.judge_time(
        &world,
        &blocks,
        &sky,
        &mut updates.timed,
        world_limits.timed_limits(),
        clock,
        tick.0,
    );
    // And the cells these changes let a cover take, or take from it.
    frame.judge_spreads(
        &world,
        &blocks,
        &sky,
        &mut updates.spreads,
        world_limits.spread_limits(),
        tick.0,
    );
    // Their stored rows ride this tick's batch, with the edits that changed them.
    saves.record_sky(sky.take_rows());
    saves.record_timed(updates.timed.take_writes());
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
    // Taken: a frame is sent once, never journaled or sent again by a later frame whose
    // `apply_edit_requests` did not run.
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

#[cfg(test)]
mod tests;
