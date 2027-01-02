//! The single reader of `ClientIntent` (INV-02): each connected client's intents of a frame,
//! routed to their owner, at constant work per message. Edit requests are queued for the edit
//! systems ([`HeldEdits`], applied by `edit::systems::apply_edit_requests` at their tick), chunk acks and
//! view distance requests go to the link's [`ChunkStream`], far view requests and tile acks to
//! its [`TileStream`] (ADR 0046), looks to the link's player ([`AppearanceRequest`]), command
//! lines to the dispatcher ([`FrameCommands`]).

use bevy::prelude::*;
use game_protocol::ClientIntent;
use lightyear::prelude::server::ClientOf;
use lightyear::prelude::{Connected, ControlledBy, MessageReceiver};

use crate::appearance::AppearanceRequest;
use crate::commands::{CommandLimiter, FrameCommands, MAX_COMMANDS_PER_FRAME};
use crate::consuming::Consuming;
use crate::creatures::TouchesCreature;
use crate::drawing::Drawing;
use crate::edit::{
    EditLimiter, EditLimits, HeldEdit, HeldEdits, HeldRequest, MAX_EDIT_REQUESTS_PER_FRAME,
};
use crate::emotes::AskedEmote;
use crate::far::TileStream;
use crate::gauges::Dead;
use crate::gaze::SaidHand;
use crate::inventory::{UiRequest, UiRequests};
use crate::item_use::UsingItem;
use crate::joining::{Joining, LinkPhase, PreGameViolations};
use crate::realm::LandShown;
use crate::schedule::{ServerSet, Step};
use crate::session::{LinkIdentity, Sessions};
use crate::streaming::ChunkStream;
use crate::striking::{Behind, Striking};

/// Default of `max_intents_per_frame` in `server.ron`: far more than an honest client sends in a
/// frame (an ack of the chunks, one of the tiles, a few requests), what waited during a hung frame
/// included.
pub const DEFAULT_MAX_INTENTS_PER_FRAME: usize = 1024;
/// Range of `max_intents_per_frame`.
pub const MAX_INTENTS_PER_FRAME_RANGE: std::ops::RangeInclusive<usize> = 512..=65_536;

/// How many intents are read (`ServerConfig::intent_limits`).
#[derive(Resource, Clone, Copy, PartialEq, Eq, Debug)]
pub struct IntentLimits {
    /// Intents of every kind read per link and frame; the rest is dropped and the frame counts
    /// as a violation (`max_intents_per_frame`).
    pub max_per_frame: usize,
}

impl Default for IntentLimits {
    fn default() -> Self {
        Self {
            max_per_frame: DEFAULT_MAX_INTENTS_PER_FRAME,
        }
    }
}

pub(crate) fn plugin(app: &mut App) {
    app.init_resource::<IntentLimits>();
    // Off while stopping: the world being saved stops changing.
    app.add_systems(
        Update,
        (
            read_intents.in_set(Step::ReadIntents),
            // After: a player spawned this frame (its limiter inserted before `read_intents`)
            // has its intents read there, not dropped here.
            read_intents_without_player.after(read_intents),
        )
            .in_set(ServerSet::Intents)
            .run_if(crate::schedule::running),
    );
}

/// Reads every intent of each link with a player (its [`EditLimiter`] comes with the spawn).
/// Edit requests are queued on the link in arrival order ([`HeldEdits`], where each waits for its
/// tick), at most `max_requests_per_frame` per frame (the rest, and those past the queue's
/// bound, dropped and counted on the limiter). Chunk acks go to the link's [`ChunkStream`]
/// ([`ChunkStream::ack`] bounds them), view distance requests too
/// ([`ChunkStream::request_view`]: recorded only, `stream_chunks` applies them under the rate
/// limit). A look (`SetAppearance`) is kept on the link's player, the latest replacing the
/// pending one ([`AppearanceRequest`]; `appearance::apply_appearances` applies it under the
/// cooldown).
///
/// A player just put in another realm (ADR 0109) is heard of it once its client says that it forgot the land it was shown
/// ([`LandShown`]); what it did in that land before ([`is_of_a_land`]) is dropped, its commands answered as refused.
///
/// At most `max_intents_per_frame` intents are read ([`drop_excess`]).
pub(crate) fn read_intents(
    mut links: Query<
        '_,
        '_,
        (
            Entity,
            &mut MessageReceiver<ClientIntent>,
            &mut EditLimiter,
            &mut HeldEdits,
            Option<&LinkIdentity>,
            Option<&mut PreGameViolations>,
            Option<&mut LandShown>,
        ),
        With<ClientOf>,
    >,
    mut streams: Query<
        '_,
        '_,
        (Option<&mut ChunkStream>, Option<&mut TileStream>),
        (With<ClientOf>, With<Connected>),
    >,
    owners: Query<'_, '_, &ControlledBy>,
    mut looks: Query<'_, '_, &mut AppearanceRequest>,
    sessions: Res<'_, Sessions>,
    limits: Res<'_, EditLimits>,
    intent_limits: Res<'_, IntentLimits>,
    mut frame_commands: ResMut<'_, FrameCommands>,
    mut command_limiters: Query<'_, '_, &mut CommandLimiter>,
    (
        mut ui_requests,
        mut hands,
        mut emotes,
        mut consuming,
        mut drawing,
        mut using,
        mut touching,
        mut striking,
        mut dead,
    ): (
        Query<'_, '_, &mut UiRequests>,
        Query<'_, '_, &mut SaidHand>,
        Query<'_, '_, &mut AskedEmote>,
        Query<'_, '_, &mut Consuming>,
        Query<'_, '_, &mut Drawing>,
        Query<'_, '_, &mut UsingItem>,
        Query<'_, '_, &mut TouchesCreature>,
        Query<'_, '_, &mut Striking>,
        Query<'_, '_, &mut Dead>,
    ),
) {
    let max_requests = limits
        .max_requests_per_frame
        .min(MAX_EDIT_REQUESTS_PER_FRAME);
    for (link, mut receiver, mut limiter, mut held, identity, violations, mut land) in &mut links {
        if !receiver.has_messages() {
            continue;
        }
        let (mut requests, mut acks, mut tile_acks, mut command_lines) =
            (0_usize, 0_usize, 0_usize, 0_usize);
        // The link's own player, looked up for each message that is for it, never searched for nor kept.
        let own_player = || {
            sessions.player_of_link(link, identity, |entity| {
                owners.get(entity).ok().map(|owner| owner.owner)
            })
        };
        // Queued on the link's own player for `inventory::requests`: constant work per message,
        // a bounded queue.
        let mut queue_ui = |request: UiRequest| {
            let queue = own_player().and_then(|player| ui_requests.get_mut(player).ok());
            match queue {
                Some(mut queue) => queue.push(request),
                None => debug!(?link, "an inventory request without a player ignored"),
            }
        };
        let mut messages = receiver.receive();
        for message in messages.by_ref().take(intent_limits.max_per_frame) {
            // Sent before the client forgot the land it was shown (ADR 0109): in the order of its messages, this one is
            // of the land left.
            if land.as_ref().is_some_and(|land| !land.is_entered()) && is_of_a_land(&message) {
                match message {
                    ClientIntent::Command { request_id, .. }
                        if command_lines < MAX_COMMANDS_PER_FRAME =>
                    {
                        command_lines += 1;
                        frame_commands.push_late(link, request_id);
                    }
                    _ => debug!(?link, "an intent of the land left ignored"),
                }
                continue;
            }
            match message {
                ClientIntent::RealmEntered { epoch } => {
                    let awaited = land.as_mut().is_some_and(|land| land.answer(epoch));
                    if !awaited {
                        debug!(?link, epoch, "the answer to no land awaited ignored");
                    }
                }
                ClientIntent::EditRequest { .. } if requests >= max_requests => {
                    limiter.dropped = limiter.dropped.saturating_add(1);
                }
                ClientIntent::EditRequest { seq, .. } if !limiter.is_new(seq) => {
                    limiter.dropped = limiter.dropped.saturating_add(1);
                }
                ClientIntent::EditRequest { seq, tick, edit } => {
                    requests += 1;
                    let tick = game_sim::Tick(tick);
                    let request = HeldRequest::Edit { seq, edit };
                    if !held.push(HeldEdit { tick, request }) {
                        limiter.dropped = limiter.dropped.saturating_add(1);
                    }
                }
                // Waits its turn among the edits: the break it times comes after it. Outside
                // their per-frame cap: the last one is the one that counts and nothing answers
                // it, so the client would mine for nothing and see its break refused. Constant
                // work, and `HeldEdits` keeps one between two edits.
                ClientIntent::Mine { tick, block, item } => {
                    let tick = game_sim::Tick(tick);
                    let request = HeldRequest::Mine { block, item };
                    if !held.push(HeldEdit { tick, request }) {
                        limiter.dropped = limiter.dropped.saturating_add(1);
                    }
                }
                // In order with them too, outside the cap for the same reason.
                ClientIntent::StopMining { tick } => {
                    let tick = game_sim::Tick(tick);
                    let request = HeldRequest::StopMining;
                    if !held.push(HeldEdit { tick, request }) {
                        limiter.dropped = limiter.dropped.saturating_add(1);
                    }
                }
                ClientIntent::ChunkAck { count } => {
                    // A link without a stream (not connected yet) has nothing in flight.
                    if let Ok((Some(mut stream), _)) = streams.get_mut(link) {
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
                    if let Ok((Some(mut stream), _)) = streams.get_mut(link) {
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
                    if let Ok((_, Some(mut tiles))) = streams.get_mut(link) {
                        tiles.request(chunks);
                    } else {
                        debug!(?link, chunks, "far view request without a stream ignored");
                    }
                }
                // At most a window of acks read per frame, never more freed than in flight
                // (`TileStream::ack`); abusive acks throttle the link's one byte budget.
                ClientIntent::TileAck { count } => {
                    if let Ok((Some(mut chunks), Some(mut tiles))) = streams.get_mut(link) {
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
                    match own_player().and_then(|player| looks.get_mut(player).ok()) {
                        Some(mut request) => request.request(look),
                        // A link with a limiter has its player (both come with the spawn).
                        None => debug!(?link, "a look without a player ignored"),
                    }
                }
                ClientIntent::Slot(action) => queue_ui(UiRequest::Slot(action)),
                ClientIntent::OpenInventory => queue_ui(UiRequest::OpenInventory),
                ClientIntent::ScreenAction { session, action } => {
                    queue_ui(UiRequest::ScreenAction { session, action });
                }
                ClientIntent::ScreenInput {
                    session,
                    input,
                    value,
                } => queue_ui(UiRequest::ScreenInput {
                    session,
                    input,
                    value,
                }),
                ClientIntent::ScreenConfirm {
                    session,
                    action,
                    offer,
                } => queue_ui(UiRequest::ScreenConfirm {
                    session,
                    action,
                    offer,
                }),
                // Constant work: it takes the place of the last one, on the link's own player.
                // `gaze::show_hands` reads it at the player's turn.
                ClientIntent::Hold { item } => {
                    match own_player().and_then(|player| hands.get_mut(player).ok()) {
                        Some(mut hand) => hand.0 = item,
                        None => debug!(?link, "a hand without a player ignored"),
                    }
                }
                // As a hand: `emotes::play_emotes` answers the last one of a tick.
                ClientIntent::Emote { tick, emote } => {
                    match own_player().and_then(|player| emotes.get_mut(player).ok()) {
                        Some(mut asked) => asked.ask(game_sim::Tick(tick), emote),
                        None => debug!(?link, "an emote without a player ignored"),
                    }
                }
                // As an emote: `consuming::consume` answers the last one of a tick, and so does `drawing::draw`,
                // each of the items that are its own.
                ClientIntent::Consume { tick, item } => {
                    let tick = game_sim::Tick(tick);
                    let both = own_player().and_then(|player| {
                        let both = (consuming.get_mut(player).ok(), drawing.get_mut(player).ok());
                        both.0.zip(both.1)
                    });
                    match both {
                        Some((mut consuming, mut drawing)) => {
                            consuming.ask(tick, item);
                            drawing.ask(tick, item);
                        }
                        None => debug!(?link, "an item consumed without a player ignored"),
                    }
                }
                ClientIntent::LetGo { tick } => {
                    match own_player().and_then(|player| drawing.get_mut(player).ok()) {
                        Some(mut drawing) => drawing.let_go(game_sim::Tick(tick)),
                        None => debug!(?link, "an item let go without a player ignored"),
                    }
                }
                // As an emote: `item_use::answer_uses` answers the last one of a tick.
                ClientIntent::UseItem { tick, item, at } => {
                    match own_player().and_then(|player| using.get_mut(player).ok()) {
                        Some(mut using) => using.ask(game_sim::Tick(tick), item, at),
                        None => debug!(?link, "an item used without a player ignored"),
                    }
                }
                // As an emote: `creatures::answer_touches` answers the last one of a tick.
                ClientIntent::UseOn {
                    tick,
                    item,
                    creature,
                } => match own_player().and_then(|player| touching.get_mut(player).ok()) {
                    Some(mut asks) => asks.ask(game_sim::Tick(tick), item, creature),
                    None => debug!(?link, "a creature touched without a player ignored"),
                },
                // As an emote: `striking::strike` answers it at its tick, once the last blow is over.
                ClientIntent::Strike {
                    tick,
                    players_behind,
                    creatures_behind,
                } => match own_player().and_then(|player| striking.get_mut(player).ok()) {
                    Some(mut striking) => {
                        let behind = Behind {
                            players: players_behind,
                            creatures: creatures_behind,
                        };
                        striking.ask(game_sim::Tick(tick), behind);
                    }
                    None => debug!(?link, "a blow without a player ignored"),
                },
                // Only noted, on a player that is dead (`gauges::death::come_back` reads it).
                ClientIntent::ComeBack => {
                    match own_player().and_then(|player| dead.get_mut(player).ok()) {
                        Some(mut dead) => dead.ask_back(),
                        None => debug!(?link, "a player that is not dead asks to come back"),
                    }
                }
                ClientIntent::CloseScreen { session } => {
                    queue_ui(UiRequest::CloseScreen { session });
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
        drop_excess(link, messages, violations);
    }
}

/// Whether `intent` names a place, a creature or a chunk of the land the client was shown when it sent it, or does
/// something there: nothing of another land.
fn is_of_a_land(intent: &ClientIntent) -> bool {
    match intent {
        ClientIntent::EditRequest { .. }
        | ClientIntent::Mine { .. }
        | ClientIntent::StopMining { .. }
        | ClientIntent::ChunkAck { .. }
        | ClientIntent::TileAck { .. }
        | ClientIntent::Consume { .. }
        | ClientIntent::LetGo { .. }
        | ClientIntent::UseItem { .. }
        | ClientIntent::UseOn { .. }
        | ClientIntent::Strike { .. }
        | ClientIntent::Command { .. } => true,
        // Of the player and of its client. A screen is known by its session, which ended with the passage.
        ClientIntent::SetViewDistance { .. }
        | ClientIntent::SetFarView { .. }
        | ClientIntent::SetAppearance(_)
        | ClientIntent::Slot(_)
        | ClientIntent::OpenInventory
        | ClientIntent::ScreenAction { .. }
        | ClientIntent::ScreenInput { .. }
        | ClientIntent::ScreenConfirm { .. }
        | ClientIntent::CloseScreen { .. }
        | ClientIntent::Hold { .. }
        | ClientIntent::Emote { .. }
        | ClientIntent::ComeBack
        | ClientIntent::RealmEntered { .. } => false,
    }
}

/// Drops what a link sent past `max_intents_per_frame`: its frame counts as one violation, which
/// refuses the link at `pre_game_violation_limit`. `debug` only: a client could drive a `warn`.
fn drop_excess(
    link: Entity,
    rest: impl Iterator<Item = ClientIntent>,
    violations: Option<Mut<'_, PreGameViolations>>,
) {
    let excess = rest.count();
    if excess == 0 {
        return;
    }
    if let Some(mut violations) = violations {
        violations.add(1);
    }
    debug!(?link, excess, "intents past the frame's limit dropped");
}

/// The intents of a connected link without a player: a view distance request of a link
/// awaiting content ([`LinkPhase`]) or joining is kept for its spawn, a far view request on
/// the link's [`TileStream`] (the client asks once,
/// when connected, before `Ready` and usually before its player is loaded: dropped, the
/// player kept the default radius); anything else is dropped, counted at
/// `debug` only (no chunk is in flight and nothing can be edited yet). Left unread, lightyear
/// would drop them itself with a `warn` per frame: a log flood a client could drive (review of
/// S4c-5c). Constant work per message, as many as `max_intents_per_frame`.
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
            Option<&mut PreGameViolations>,
        ),
        (With<ClientOf>, Without<EditLimiter>),
    >,
    limits: Res<'_, IntentLimits>,
) {
    for (link, mut receiver, mut joining, mut phase, mut tiles, violations) in &mut links {
        if !receiver.has_messages() {
            continue;
        }
        let mut dropped = 0_usize;
        let mut messages = receiver.receive();
        for message in messages.by_ref().take(limits.max_per_frame) {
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
                // A look and a hand come again: the client sends them when its player appears. No tile is
                // in flight before the player exists.
                ClientIntent::Slot(_)
                | ClientIntent::OpenInventory
                | ClientIntent::ScreenAction { .. }
                | ClientIntent::ScreenInput { .. }
                | ClientIntent::ScreenConfirm { .. }
                | ClientIntent::CloseScreen { .. }
                | ClientIntent::EditRequest { .. }
                | ClientIntent::Mine { .. }
                | ClientIntent::StopMining { .. }
                | ClientIntent::Hold { .. }
                | ClientIntent::Emote { .. }
                | ClientIntent::ComeBack
                | ClientIntent::Consume { .. }
                | ClientIntent::UseItem { .. }
                | ClientIntent::UseOn { .. }
                | ClientIntent::Strike { .. }
                | ClientIntent::LetGo { .. }
                | ClientIntent::ChunkAck { .. }
                | ClientIntent::Command { .. }
                | ClientIntent::SetAppearance(_)
                | ClientIntent::TileAck { .. }
                | ClientIntent::RealmEntered { .. } => dropped += 1,
            }
        }
        drop_excess(link, messages, violations);
        if dropped > 0 {
            debug!(?link, dropped, "intents of a link without a player dropped");
        }
    }
}
